import { useCallback, useEffect, useRef, useState } from 'react';
import { requiredLocalized } from '@/components';
import { Button } from '@/components/Button';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { Localized, useLocalization } from '@fluent/react';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useOptionalSettings } from '@/contexts/SettingsContext';
import { useOptionalToast, type ToastContextValue } from '@/components/Toast';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { useStoreTimezone } from '@/hooks/useStoreTimezone';
import { l10nErrorMessage } from '@/utils/app-error';
import { asArray } from '@/utils/ipc-payload';
import { formatMoney, type CartLine, type Money } from '@/types/domain';
import {
  listOpenBillsScoped,
  getHeldCartScoped,
  holdCartScoped,
  deleteHeldCartScoped,
  printSalesReceipt,
  type HeldCartRow,
  type HeldCartFull,
} from '@/api/sales';
import { getSettingScoped, setSettingScoped } from '@/api/settings';
import {
  listTablesScoped,
  listSectionsScoped,
  updateTableStatusScoped,
  releaseTableScoped,
  createTableScoped,
  updateTableScoped,
  deleteTableScoped,
  type Table,
} from '@/api/tables';
import { listen } from '@/api/tauri';
import { useTabLeases, type TabLease } from '@/features/sales/hooks/useTabLeases';
import { matchesTableBill, bareTableNumber, heldCartLabel } from '@/features/sales/utils/tableLabel';
import { buildPreCheckoutBillReceipt } from '@/features/sales/payment/completedSale';
import { mergePriceConflict, MERGE_PRICE_CONFLICT_IDS, readHeldCartPriceSettings } from './heldCartMergePricing';
import { cartChargeAmounts, discountedTotal } from '@/features/sales/cartTotals';
import './TableManagementScreen.css';

export interface TableModalState {
  id?: string;
  name: string;
  capacity: number;
  section: string;
  shape: string;
}

export interface TableReservationModalState {
  table: Table;
  guestName: string;
  phone: string;
  partySize: number;
  time: string;
  notes: string;
}

export interface ReservationDetails {
  guestName: string;
  phone?: string | undefined;
  partySize?: number | undefined;
  time?: string | undefined;
  notes?: string | undefined;
}

/** Vector Grid icon for empty floor plan state */
// skipcq: JS-0067 -- ES module scope, not the global scope
function GridIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" width="32" height="32" aria-hidden="true">
      <rect x="3" y="3" width="7" height="7" rx="1" />
      <rect x="14" y="3" width="7" height="7" rx="1" />
      <rect x="14" y="14" width="7" height="7" rx="1" />
      <rect x="3" y="14" width="7" height="7" rx="1" />
    </svg>
  );
}

/** TBL-07: finite status enum → localized Fluent message id. Unknown values fall back to a safe localized label. */
const STATUS_LABEL_IDS: Record<string, string> = {
  available: 'tables-available',
  occupied: 'tables-occupied',
  reserved: 'tables-reserved',
  cleaning: 'tables-cleaning',
};

/**
 * Parse a held cart's stored record, or `null` when it is not one.
 *
 * `cart_data` is written as a JSON object by every screen that parks a tab.
 * Anything else -- unparseable text, a JSON array, a bare scalar -- is a
 * record this screen cannot read, NOT an empty tab. The move/merge/seat
 * handlers below replace the stored record and then delete the original, so
 * treating an unreadable record as `{}` held an empty cart at the stored
 * total and destroyed the only copy of the lines: money remained, the items
 * it was for did not. Those handlers refuse on `null` before any write,
 * the same contract the seat handler already had for a failed read
 * (RESERVATION-SEAT-READ-FAILS-OPEN-01).
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function parseHeldCartRecord(cartData: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(cartData);
    return value !== null && typeof value === 'object' && !Array.isArray(value)
      ? (value as Record<string, unknown>)
      : null;
  } catch {
    return null;
  }
}

export interface TableManagementScreenProps {
  /** Optional callback when a table is selected for assigning to the active cart / order. */
  onSelectTable?: (tableName: string) => void;
  /** Optional callback to navigate back to POS */
  onBack?: () => void;
  /** Hide the screen's own <h1> when the host (e.g. the Store POS sub-view) already renders the page title in its header bar. */
  hideTitle?: boolean;
}


type L10n = ReturnType<typeof useLocalization>['l10n'];

/** The cart_data fields the floor-plan handlers read off a held cart. */
interface HeldCartData {
  lines?: unknown[];
  customerName?: string;
  tableNumber?: string;
  guestCount?: string;
  includedTaxMinor?: number;
  partySize?: number;
  notes?: string;
  phone?: string;
}

/** Parse a held cart's cart_data; an unparseable record reads as empty. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function parseHeldCartData(raw: string): HeldCartData {
  try {
    return JSON.parse(raw) as HeldCartData;
  } catch {
    return {};
  }
}

/** TBL-01: 'occupied' is refused without an active sale (seating creates an
 *  open bill / held cart, not a completed sale), so fall back to
 *  'available' with the open bill attached. */
// skipcq: JS-0067 -- ES module scope, not the global scope
async function occupyOrAvailable(sessionToken: string, tableId: string): Promise<Table> {
  try {
    return await updateTableStatusScoped(sessionToken, tableId, 'occupied');
  } catch {
    return updateTableStatusScoped(sessionToken, tableId, 'available');
  }
}

/** Geometry for a newly created table of the given shape. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function createdTableSize(shape: string): { width: number; height: number } {
  return {
    width: shape === 'rectangle' || shape === 'booth' ? 18 : 12,
    height: shape === 'booth' ? 14 : 12,
  };
}

/** Geometry when an edit changes shape: widen/tall-en only on the
 *  transition into a wide/tall shape, never shrink an operator's size. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function editedTableSize(shape: string, existing: Table): { width: number; height: number } {
  const wasWide = existing.shape === 'rectangle' || existing.shape === 'booth';
  const isWide = shape === 'rectangle' || shape === 'booth';
  return {
    width: isWide && !wasWide ? Math.max(existing.width ?? 8, 18) : existing.width ?? 8,
    height: shape === 'booth' && existing.shape !== 'booth'
      ? Math.max(existing.height ?? 8, 14)
      : existing.height ?? 8,
  };
}

interface TableModalFields {
  name: string;
  section: string;
  capacity: number;
  shape: string;
}

/** The create payload for the table modal, placed on the floor-plan grid. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function newTableDraft(fields: TableModalFields, count: number): Table {
  return {
    id: '',
    name: fields.name,
    capacity: fields.capacity,
    pos_x: Math.min(80, 10 + (count % 4) * 22),
    pos_y: Math.min(80, 10 + Math.floor(count / 4) * 20),
    shape: fields.shape,
    ...createdTableSize(fields.shape),
    status: 'available',
    active_sale_id: null,
    section: fields.section,
    active: true,
    sort_order: count + 1,
    created_at: '',
    updated_at: '',
  };
}

/** The update payload for the table modal over the existing row. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function editedTableDraft(existing: Table, fields: TableModalFields): Table {
  return {
    ...existing,
    name: fields.name,
    section: fields.section,
    capacity: fields.capacity,
    shape: fields.shape,
    ...editedTableSize(fields.shape, existing),
  };
}

/** The pre-checkout bill for a table's held cart.
 *
 *  THE ROWS THE STORED TOTAL WAS BUILT FROM
 *  (FLOOR-PLAN-BILL-UNEXPLAINED-TOTAL-01). A held cart exposes one money
 *  field — `total_minor` — so this bill used to print SUBTOTAL = TOTAL and
 *  leave a discounted or service-charged tab looking like a statement with
 *  no arithmetic. The record does carry what it needs: the line prices, the
 *  discount and charge PERCENTS, and (since the writers stamp it) the
 *  exclusive tax that was inside the total. Derive them with the SAME
 *  helpers the POS footer uses, then print a breakdown only when it
 *  reconciles to the stored total to the minor unit; a tab parked by an
 *  older build carries no tax stamp, and there a fabricated tax row would
 *  be worse than no rows at all. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function buildTableBillReceipt(
  table: Table,
  full: HeldCartFull,
  storeCurrency: string,
  storeTz: string | null,
  numLocale: string,
) {
  const parsed = parseHeldCartData(full.cart_data);
  const cartLines = (Array.isArray(parsed.lines) ? parsed.lines : []) as CartLine[];
  const currency = full.currency || storeCurrency;
  const storedTotal: Money = { minor_units: full.total_minor, currency };
  const settings = readHeldCartPriceSettings(full.cart_data);
  const linesMinor = cartLines.reduce(
    (sum, line) => sum + (line.unit_price?.minor_units ?? 0) * (line.qty ?? 0),
    0,
  );
  const linesMoney: Money = { minor_units: linesMinor, currency };
  const discounted = discountedTotal(linesMoney, settings.discountPercent);
  const charges = cartChargeAmounts(discounted, settings);
  const discountMinor = linesMinor - discounted.minor_units;
  const derivedMinor =
    discounted.minor_units + charges.serviceChargeMinor + charges.tipMinor + settings.includedTaxMinor;
  const reconciles = linesMinor > 0 && derivedMinor === full.total_minor;
  const chargeRow = (minor: number) => (minor > 0 ? { minor_units: minor, currency } : null);
  return buildPreCheckoutBillReceipt({
    billNumber: `CHECK-${bareTableNumber(table.name) || table.name}-${Date.now().toString().slice(-4)}`,
    cartLines,
    cartCurrency: currency,
    subtotal: reconciles ? linesMoney : storedTotal,
    total: storedTotal,
    ...(reconciles
      ? {
          discount: chargeRow(discountMinor),
          serviceCharge: chargeRow(charges.serviceChargeMinor),
          tip: chargeRow(charges.tipMinor),
          taxAmount: chargeRow(settings.includedTaxMinor),
        }
      : {}),
    tableNumber: table.name,
    customerName: full.customer_name ?? undefined,
    storeTz,
    locale: numLocale,
  });
}

interface PrintTableBillParams {
  table: Table;
  sessionToken: string;
  activeBill: HeldCartRow;
  storeCurrency: string;
  storeTz: string | null;
  numLocale: string;
  l10n: L10n;
  addToast: ToastContextValue['addToast'];
}

/** Fetch the table's held cart, print its pre-checkout bill, and toast the
 *  outcome. Split out of `handlePrintBillForTable` so the handler keeps only
 *  its refusals and re-entry latch. */
// skipcq: JS-0067 -- ES module scope, not the global scope
async function printTableBill({
  table,
  sessionToken,
  activeBill,
  storeCurrency,
  storeTz,
  numLocale,
  l10n,
  addToast,
}: PrintTableBillParams): Promise<void> {
  try {
    const full = await getHeldCartScoped(sessionToken, activeBill.id);
    if (!full) throw new Error('Held cart not found');
    const receipt = buildTableBillReceipt(table, full, storeCurrency, storeTz, numLocale);
    await printSalesReceipt(sessionToken, receipt);
    addToast({
      message: l10n.getString('tables-toast-bill-printed', { table: table.name }),
      type: 'success',
    });
  } catch (err) {
    addToast({
      message: l10nErrorMessage(err, l10n, 'tables-toast-bill-print-failed'),
      type: 'error',
    });
  }
}

/** The hold payload that re-parks a bill under its destination table. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function movedBillHold(full: HeldCartFull, destTable: Table, storeCurrency: string) {
  const parsed = parseHeldCartData(full.cart_data);
  parsed.tableNumber = destTable.name;
  return {
    label: heldCartLabel(destTable.name, parsed.customerName) ?? `Table ${destTable.name}`,
    cart_data: JSON.stringify(parsed),
    item_count: full.item_count,
    total_minor: full.total_minor,
    currency: full.currency || storeCurrency,
    bill_type: 'open_bill',
    customer_name: parsed.customerName || (destTable.name ? `Table ${bareTableNumber(destTable.name)}` : ''),
    ...(full.deduction_location_id ? { deduction_location_id: full.deduction_location_id } : {}),
  };
}

/** Combined guest count for a merge, or undefined when the source tab
 *  carries no readable party size. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function mergedGuestCount(src: HeldCartData, dest: HeldCartData): string | undefined {
  const srcPax = parseInt(src.guestCount || '', 10);
  if (isNaN(srcPax) || srcPax <= 0) return undefined;
  const destPax = parseInt(dest.guestCount || '', 10);
  return String((isNaN(destPax) || destPax <= 0 ? 0 : destPax) + srcPax);
}

/** The hold payload that parks two tabs as one under the destination. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function mergedBillHold(
  srcFull: HeldCartFull,
  destFull: HeldCartFull,
  srcTable: Table,
  destTable: Table,
  storeCurrency: string,
) {
  const srcParsed = parseHeldCartData(srcFull.cart_data);
  const destParsed = parseHeldCartData(destFull.cart_data);
  const combinedLines = [
    ...(Array.isArray(destParsed.lines) ? destParsed.lines : []),
    ...(Array.isArray(srcParsed.lines) ? srcParsed.lines : []),
  ];
  destParsed.tableNumber = destTable.name;
  destParsed.lines = combinedLines;
  // The exclusive tax inside the combined total is the SUM of both tabs'
  // stamps, like the total itself. Keeping only the destination stamp
  // dropped the source tax from the record, so the merged bill's printed
  // breakdown could never reconcile to its stored total. Writers stamp
  // only a positive amount, so a zero sum removes the key rather than
  // recording a tax that was never charged.
  const combinedIncludedTaxMinor =
    Math.max(0, readHeldCartPriceSettings(destFull.cart_data).includedTaxMinor) +
    Math.max(0, readHeldCartPriceSettings(srcFull.cart_data).includedTaxMinor);
  if (combinedIncludedTaxMinor > 0) {
    destParsed.includedTaxMinor = combinedIncludedTaxMinor;
  } else {
    delete destParsed.includedTaxMinor;
  }
  const guestCount = mergedGuestCount(srcParsed, destParsed);
  if (guestCount !== undefined) destParsed.guestCount = guestCount;
  const originalCustomer = destParsed.customerName;
  const joinedTag = `[+T${bareTableNumber(srcTable.name)}]`;
  const baseCustomer = originalCustomer || (destTable.name ? `Table ${bareTableNumber(destTable.name)}` : '');
  const mergedCustomer = baseCustomer.includes(joinedTag) ? baseCustomer : `${baseCustomer} ${joinedTag}`.trim();
  destParsed.customerName = mergedCustomer;
  const deductionLocationId = destFull.deduction_location_id || srcFull.deduction_location_id;
  return {
    label: heldCartLabel(destTable.name, originalCustomer) ?? `Table ${destTable.name}`,
    cart_data: JSON.stringify(destParsed),
    item_count: combinedLines.length,
    total_minor: destFull.total_minor + srcFull.total_minor,
    // Trimmed like mergePriceConflict reads them: a whitespace-only code
    // is blank (store currency), not a code to stamp on the combined tab.
    currency: destFull.currency.trim() || srcFull.currency.trim() || storeCurrency,
    bill_type: 'open_bill',
    customer_name: mergedCustomer,
    ...(deductionLocationId ? { deduction_location_id: deductionLocationId } : {}),
  };
}

/** The party facts a reservation carries into its seated bill, each
 *  present only when the reservation record actually names it. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function reservationPartyFacts(data: HeldCartData) {
  const partySize = typeof data.partySize === 'number' ? data.partySize : undefined;
  const guestCount = typeof data.guestCount === 'string'
    ? data.guestCount
    : partySize
      ? String(partySize)
      : undefined;
  return {
    ...(guestCount ? { guestCount } : {}),
    ...(partySize ? { partySize } : {}),
    ...(typeof data.notes === 'string' && data.notes ? { notes: data.notes } : {}),
    ...(typeof data.phone === 'string' && data.phone ? { phone: data.phone } : {}),
  };
}

/** The hold payload that seats a reservation: its lines and party facts
 *  carried into an open bill under the table. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function seatedBillHold(
  table: Table,
  reservationBill: HeldCartRow,
  resFull: HeldCartFull,
  storeCurrency: string,
) {
  const data = parseHeldCartData(resFull.cart_data);
  const resLines = Array.isArray(data.lines) ? data.lines : [];
  const customerName = reservationBill.customer_name || '';
  const seatedPayload = {
    lines: resLines,
    customerName,
    tableNumber: table.name,
    orderType: 'dine_in',
    ...reservationPartyFacts(data),
  };
  return {
    label: heldCartLabel(table.name, customerName) ?? `Table ${table.name}`,
    cart_data: JSON.stringify(seatedPayload),
    item_count: resFull.item_count ?? resLines.length,
    total_minor: resFull.total_minor ?? 0,
    currency: resFull.currency || storeCurrency,
    bill_type: 'open_bill',
    customer_name: customerName,
    ...(resFull.deduction_location_id ? { deduction_location_id: resFull.deduction_location_id } : {}),
  };
}

interface ReserveTableModalProps {
  l10n: L10n;
  reserveModal: TableReservationModalState;
  setReserveModal: React.Dispatch<React.SetStateAction<TableReservationModalState | null>>;
  reservingTable: boolean;
  handleConfirmReservation: (e: React.FormEvent) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReserveTableModal(props: ReserveTableModalProps) {
  const { l10n, reserveModal, setReserveModal, reservingTable, handleConfirmReservation } = props;
  return (
  <div
    className="tables-modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="tables-reserve-modal-title"
  >
    <div className="tables-modal-dialog">
      <div className="tables-modal-header">
        <h2 id="tables-reserve-modal-title">
          <Localized id="tables-reserve-table-title" vars={{ table: reserveModal.table.name }}>
            <span>Reserve Table {reserveModal.table.name}</span>
          </Localized>
        </h2>
        <button
          type="button"
          className="tables-modal-close-btn"
          onClick={() => setReserveModal(null)}
          aria-label={requiredLocalized(l10n, 'close')}
        >
          ✕
        </button>
      </div>
      <form onSubmit={handleConfirmReservation} className="tables-modal-form">
        <div className="tables-modal-field">
          <label htmlFor="reserve-modal-name">
            {l10n.getString('tables-reserve-name-label')}
            <input
              id="reserve-modal-name"
              type="text"
              required
              value={reserveModal.guestName}
              onChange={(e) => setReserveModal({ ...reserveModal, guestName: e.target.value })}
              placeholder={l10n.getString('tables-reserve-name-placeholder')}
            />
          </label>
        </div>

        <div className="tables-modal-row">
          <div className="tables-modal-field" style={{ flex: 1 }}>
            <label htmlFor="reserve-modal-phone">
              {l10n.getString('tables-reserve-phone-label')}
              <input
                id="reserve-modal-phone"
                type="text"
                value={reserveModal.phone}
                onChange={(e) => setReserveModal({ ...reserveModal, phone: e.target.value })}
                placeholder={l10n.getString('tables-reserve-phone-placeholder')}
              />
            </label>
          </div>

          <div className="tables-modal-field" style={{ flex: 1 }}>
            <label htmlFor="reserve-modal-party">
              {l10n.getString('tables-capacity-input-label')}
              <input
                id="reserve-modal-party"
                type="number"
                min="1"
                max="50"
                value={reserveModal.partySize}
                onChange={(e) => setReserveModal({ ...reserveModal, partySize: Math.max(1, parseInt(e.target.value, 10) || 1) })}
              />
            </label>
          </div>
        </div>

        <div className="tables-modal-row">
          <div className="tables-modal-field" style={{ flex: 1 }}>
            <label htmlFor="reserve-modal-time">
              {l10n.getString('tables-reserve-time-label')}
              <input
                id="reserve-modal-time"
                type="text"
                value={reserveModal.time}
                onChange={(e) => setReserveModal({ ...reserveModal, time: e.target.value })}
                placeholder={l10n.getString('tables-reserve-time-placeholder')}
              />
            </label>
          </div>
        </div>

        <div className="tables-modal-field">
          <label htmlFor="reserve-modal-notes">
            {l10n.getString('tables-reserve-notes-label')}
            <input
              id="reserve-modal-notes"
              type="text"
              value={reserveModal.notes}
              onChange={(e) => setReserveModal({ ...reserveModal, notes: e.target.value })}
              placeholder={l10n.getString('tables-reserve-notes-placeholder')}
            />
          </label>
        </div>

        <div className="tables-modal-footer">
          <Button
            variant="primary"
            type="submit"
            state={reservingTable ? 'processing' : 'ready'}
            disabled={!reserveModal.guestName.trim() || reservingTable}
            data-testid="tables-reserve-confirm-btn"
          >
            <Localized id="tables-reserve-confirm"><span>Confirm Reservation</span></Localized>
          </Button>
          <Button
            variant="ghost"
            type="button"
            onClick={() => setReserveModal(null)}
          >
            <Localized id="cancel"><span>Cancel</span></Localized>
          </Button>
        </div>
      </form>
    </div>
  </div>
  );
}

interface MergeTableModalProps {
  l10n: L10n;
  mergeTableModal: Table;
  setMergeTableModal: React.Dispatch<React.SetStateAction<Table | null>>;
  activeTableList: Table[];
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  selectedMergeDestTableId: string;
  setSelectedMergeDestTableId: React.Dispatch<React.SetStateAction<string>>;
  mergingTable: boolean;
  handleConfirmMergeTable: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function MergeTableModal(props: MergeTableModalProps) {
  const { l10n, mergeTableModal, setMergeTableModal, activeTableList, getTableBill, selectedMergeDestTableId, setSelectedMergeDestTableId, mergingTable, handleConfirmMergeTable } = props;
  return (
  <div
    className="tables-modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="tables-merge-modal-title"
  >
    <div className="tables-modal-dialog">
      <div className="tables-modal-header">
        <h2 id="tables-merge-modal-title">
          <Localized id="tables-merge-table-title" vars={{ from: mergeTableModal.name }}>
            <span>Merge Table {mergeTableModal.name}</span>
          </Localized>
        </h2>
        <button
          type="button"
          className="tables-modal-close-btn"
          onClick={() => setMergeTableModal(null)}
          aria-label={requiredLocalized(l10n, 'close')}
        >
          ✕
        </button>
      </div>
      <div className="tables-modal-form">
        {(() => {
          const candidateTables = activeTableList.filter(
            (t) => t.id !== mergeTableModal.id && Boolean(getTableBill(t.name)),
          );
          if (candidateTables.length === 0) {
            return (
              <>
                <p className="tables-empty-desc">
                  <Localized id="tables-merge-table-no-occupied">
                    <span>No other occupied tables with active tabs to merge with.</span>
                  </Localized>
                </p>
                <div className="tables-modal-footer">
                  <Button
                    variant="ghost"
                    type="button"
                    onClick={() => setMergeTableModal(null)}
                  >
                    <Localized id="close">
                      <span>Close</span>
                    </Localized>
                  </Button>
                </div>
              </>
            );
          }
          return (
            <>
              <div className="tables-modal-field">
                <label htmlFor="tables-merge-dest-select">
                  <Localized id="tables-merge-table-select-prompt">
                    <span>Select an occupied destination table to merge with:</span>
                  </Localized>
                  <select
                    id="tables-merge-dest-select"
                    value={selectedMergeDestTableId}
                    onChange={(e) => setSelectedMergeDestTableId(e.target.value)}
                  >
                    {candidateTables.map((t) => {
                      const b = getTableBill(t.name);
                      return (
                        <option key={t.id} value={t.id}>
                          {t.name} ({t.capacity} seats{b ? ` · ${formatMoney({ minor_units: b.total_minor, currency: b.currency })}` : ''})
                        </option>
                      );
                    })}
                  </select>
                </label>
              </div>
              <div className="tables-modal-footer">
                <Button
                  variant="primary"
                  type="button"
                  state={mergingTable ? 'processing' : 'ready'}
                  disabled={!selectedMergeDestTableId || mergingTable}
                  onClick={() => void handleConfirmMergeTable()}
                  data-testid="tables-merge-confirm-btn"
                >
                  <Localized
                    id="tables-merge-table-confirm"
                    vars={{ to: activeTableList.find((t) => t.id === selectedMergeDestTableId)?.name ?? '' }}
                  >
                    <span>Merge</span>
                  </Localized>
                </Button>
                <Button
                  variant="ghost"
                  type="button"
                  onClick={() => setMergeTableModal(null)}
                >
                  <Localized id="cancel">
                    <span>Cancel</span>
                  </Localized>
                </Button>
              </div>
            </>
          );
        })()}
      </div>
    </div>
  </div>
  );
}

interface MoveTableModalProps {
  l10n: L10n;
  moveTableModal: Table;
  setMoveTableModal: React.Dispatch<React.SetStateAction<Table | null>>;
  activeTableList: Table[];
  selectedDestTableId: string;
  setSelectedDestTableId: React.Dispatch<React.SetStateAction<string>>;
  movingTable: boolean;
  handleConfirmMoveTable: () => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function MoveTableModal(props: MoveTableModalProps) {
  const { l10n, moveTableModal, setMoveTableModal, activeTableList, selectedDestTableId, setSelectedDestTableId, movingTable, handleConfirmMoveTable } = props;
  return (
  <div
    className="tables-modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="tables-move-modal-title"
  >
    <div className="tables-modal-dialog">
      <div className="tables-modal-header">
        <h2 id="tables-move-modal-title">
          <Localized id="tables-move-table-title" vars={{ from: moveTableModal.name }}>
            <span>Move Table {moveTableModal.name}</span>
          </Localized>
        </h2>
        <button
          type="button"
          className="tables-modal-close-btn"
          onClick={() => setMoveTableModal(null)}
          aria-label={requiredLocalized(l10n, 'close')}
        >
          ✕
        </button>
      </div>
      <div className="tables-modal-form">
        {(() => {
          const availableTables = activeTableList.filter(
            (t) => t.id !== moveTableModal.id && t.status === 'available',
          );
          if (availableTables.length === 0) {
            return (
              <>
                <p className="tables-empty-desc">
                  <Localized id="tables-move-table-no-available">
                    <span>No available tables to move to.</span>
                  </Localized>
                </p>
                <div className="tables-modal-footer">
                  <Button
                    variant="ghost"
                    type="button"
                    onClick={() => setMoveTableModal(null)}
                  >
                    <Localized id="close">
                      <span>Close</span>
                    </Localized>
                  </Button>
                </div>
              </>
            );
          }
          return (
            <>
              <div className="tables-modal-field">
                <label htmlFor="tables-move-dest-select">
                  <Localized id="tables-move-table-select-prompt">
                    <span>Select an available destination table:</span>
                  </Localized>
                  <select
                    id="tables-move-dest-select"
                    value={selectedDestTableId}
                    onChange={(e) => setSelectedDestTableId(e.target.value)}
                  >
                    {availableTables.map((t) => (
                      <option key={t.id} value={t.id}>
                        {t.name} ({t.capacity} seats{t.section ? ` · ${t.section}` : ''})
                      </option>
                    ))}
                  </select>
                </label>
              </div>
              <div className="tables-modal-footer">
                <Button
                  variant="primary"
                  type="button"
                  state={movingTable ? 'processing' : 'ready'}
                  disabled={!selectedDestTableId || movingTable}
                  onClick={() => void handleConfirmMoveTable()}
                  data-testid="tables-move-confirm-btn"
                >
                  <Localized
                    id="tables-move-table-confirm"
                    vars={{ to: activeTableList.find((t) => t.id === selectedDestTableId)?.name ?? '' }}
                  >
                    <span>Move</span>
                  </Localized>
                </Button>
                <Button
                  variant="ghost"
                  type="button"
                  onClick={() => setMoveTableModal(null)}
                >
                  <Localized id="cancel">
                    <span>Cancel</span>
                  </Localized>
                </Button>
              </div>
            </>
          );
        })()}
      </div>
    </div>
  </div>
  );
}

interface TableFormModalProps {
  l10n: L10n;
  tableModal: TableModalState;
  setTableModal: React.Dispatch<React.SetStateAction<TableModalState | null>>;
  sections: string[];
  tableModalError: string | null;
  tableModalSaving: boolean;
  handleSaveTableModal: (e: React.FormEvent) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TableFormModal(props: TableFormModalProps) {
  const { l10n, tableModal, setTableModal, sections, tableModalError, tableModalSaving, handleSaveTableModal } = props;
  return (
  <div
    className="tables-modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="tables-modal-title"
  >
    <div className="tables-modal-dialog">
      <div className="tables-modal-header">
        <h2 id="tables-modal-title">
          <Localized id={tableModal.id ? 'tables-edit-table' : 'tables-add-table'}>
            <span>{tableModal.id ? 'Edit Table' : 'Add Table'}</span>
          </Localized>
        </h2>
        <button
          type="button"
          className="tables-modal-close-btn"
          onClick={() => setTableModal(null)}
          aria-label={requiredLocalized(l10n, 'close')}
        >
          ✕
        </button>
      </div>
      <form onSubmit={handleSaveTableModal} className="tables-modal-form">
        <div className="tables-modal-field">
          <label htmlFor="table-modal-name">
            {l10n.getString('tables-name-label')}
            <input
              id="table-modal-name"
              type="text"
              required
              value={tableModal.name}
              onChange={(e) => setTableModal({ ...tableModal, name: e.target.value })}
              placeholder={l10n.getString('tables-name-placeholder')}
            />
          </label>
        </div>

        <div className="tables-modal-field">
          <label htmlFor="table-modal-section">
            {l10n.getString('tables-section-input-label')}
            <input
              id="table-modal-section"
              type="text"
              value={tableModal.section}
              onChange={(e) => setTableModal({ ...tableModal, section: e.target.value })}
              placeholder={l10n.getString('tables-section-placeholder')}
            />
          </label>
          {sections.length > 0 && (
            <div className="tables-modal-section-chips">
              {sections.map((s) => (
                <button
                  key={s}
                  type="button"
                  className={`tables-modal-chip ${tableModal.section === s ? 'active' : ''}`}
                  onClick={() => setTableModal({ ...tableModal, section: s })}
                >
                  {s}
                </button>
              ))}
            </div>
          )}
        </div>

        <div className="tables-modal-row">
          <div className="tables-modal-field" style={{ flex: 1 }}>
            <label htmlFor="table-modal-capacity">
              {l10n.getString('tables-capacity-input-label')}
              <input
                id="table-modal-capacity"
                type="number"
                min="1"
                max="50"
                value={tableModal.capacity}
                onChange={(e) => setTableModal({ ...tableModal, capacity: Math.max(1, parseInt(e.target.value, 10) || 1) })}
              />
            </label>
          </div>

          <div className="tables-modal-field" style={{ flex: 1 }}>
            <label htmlFor="table-modal-shape">
              {l10n.getString('tables-shape-label')}
              <select
                id="table-modal-shape"
                value={tableModal.shape}
                onChange={(e) => setTableModal({ ...tableModal, shape: e.target.value })}
              >
                <option value="circle">{l10n.getString('tables-shape-circle')}</option>
                <option value="square">{l10n.getString('tables-shape-square')}</option>
                <option value="rectangle">{l10n.getString('tables-shape-rectangle')}</option>
                <option value="booth">{l10n.getString('tables-shape-booth')}</option>
              </select>
            </label>
          </div>
        </div>

        {tableModalError && (
          <div className="tables-action-error" role="alert">
            <span className="tables-action-error-detail">{tableModalError}</span>
          </div>
        )}

        <div className="tables-modal-footer">
          <Button
            variant="primary"
            type="submit"
            state={tableModalSaving ? 'processing' : 'ready'}
            // ⚠️ The name is part of the gate because `handleSaveTableModal` RETURNS
            // SILENTLY on a blank one (`if (!tableModal || !tableModal.name.trim()) return;`).
            // Measured 2026-10-14 before this fix: + Add Table opens the modal
            // with `name: ''`, the Save Table button rendered ENABLED, and
            // clicking it produced no request, no error and no state change — the operator
            // taps Save and the till does nothing without saying why. The same shape as
            // `RestaurantMenuEditorScreen`'s item form, found in round 163.
            //
            // Note the contrast with the token guard above, which
            // REPORTS rather than returning silently — consistent with that intent, the
            // blank-name path is closed by disabling the control rather than by adding a
            // second toast, since the field is empty and the reason is self-evident.
            disabled={!tableModal.name.trim()}
          >
            <Localized id="tables-save-table"><span>Save Table</span></Localized>
          </Button>
          <Button
            variant="ghost"
            type="button"
            onClick={() => setTableModal(null)}
          >
            <Localized id="cancel"><span>Cancel</span></Localized>
          </Button>
        </div>
      </form>
    </div>
  </div>
  );
}

interface ManageSectionsModalProps {
  l10n: L10n;
  sections: string[];
  tables: Table[];
  newSectionInput: string;
  setNewSectionInput: React.Dispatch<React.SetStateAction<string>>;
  editingSectionName: string | null;
  setEditingSectionName: React.Dispatch<React.SetStateAction<string | null>>;
  editSectionInput: string;
  setEditSectionInput: React.Dispatch<React.SetStateAction<string>>;
  setShowManageSections: React.Dispatch<React.SetStateAction<boolean>>;
  handleAddSection: (e: React.FormEvent) => Promise<void>;
  handleRenameSection: (secName: string, newName: string) => Promise<void>;
  handleDeleteSection: (secName: string) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ManageSectionsModal(props: ManageSectionsModalProps) {
  const { l10n, sections, tables, newSectionInput, setNewSectionInput, editingSectionName, setEditingSectionName, editSectionInput, setEditSectionInput, setShowManageSections, handleAddSection, handleRenameSection, handleDeleteSection } = props;
  return (
  <div
    className="tables-modal-backdrop"
    role="dialog"
    aria-modal="true"
    aria-labelledby="tables-manage-sections-title"
  >
    <div className="tables-modal-dialog tables-manage-sections-dialog">
      <div className="tables-modal-header">
        <h2 id="tables-manage-sections-title">
          <Localized id="tables-manage-sections-title">
            <span>Manage Sections</span>
          </Localized>
        </h2>
        <button
          type="button"
          className="tables-modal-close-btn"
          onClick={() => setShowManageSections(false)}
          aria-label={requiredLocalized(l10n, 'close')}
        >
          ✕
        </button>
      </div>
      <div className="tables-manage-sections-content">
        <form onSubmit={handleAddSection} className="tables-add-section-form">
          <input
            type="text"
            value={newSectionInput}
            onChange={(e) => setNewSectionInput(e.target.value)}
            placeholder={l10n.getString('tables-new-section-placeholder')}
            className="tables-section-input"
            data-testid="tables-new-section-input"
          />
          <Button
            variant="primary"
            type="submit"
            size="sm"
            disabled={!newSectionInput.trim()}
            data-testid="tables-add-section-btn"
          >
            <Localized id="tables-add-section-btn">
              <span>Add Section</span>
            </Localized>
          </Button>
        </form>
        <div className="tables-manage-sections-list">
          {sections.map((s) => {
            const tableCount = tables.filter((t) => (t.section || 'Main') === s).length;
            const isEditing = editingSectionName === s;
            return (
              <div key={s} className="tables-manage-section-item" data-testid={`tables-manage-section-${s}`}>
                {isEditing ? (
                  <div className="tables-manage-section-edit-row">
                    <input
                      type="text"
                      value={editSectionInput}
                      onChange={(e) => setEditSectionInput(e.target.value)}
                      className="tables-section-input"
                    />
                    <Button
                      variant="primary"
                      size="sm"
                      disabled={!editSectionInput.trim() || sections.includes(editSectionInput.trim())}
                      onClick={() => void handleRenameSection(s, editSectionInput)}
                    >
                      <Localized id="save">Save</Localized>
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setEditingSectionName(null)}
                    >
                      <Localized id="cancel">Cancel</Localized>
                    </Button>
                  </div>
                ) : (
                  <>
                    <div className="tables-manage-section-info">
                      <span className="tables-manage-section-name">{s}</span>
                      <span className="tables-manage-section-count">
                        {tableCount > 0 ? (
                          <Localized id="tables-section-table-count" vars={{ count: tableCount }}>
                            <span>{tableCount} tables</span>
                          </Localized>
                        ) : (
                          <Localized id="tables-section-no-tables">
                            <span>0 tables</span>
                          </Localized>
                        )}
                      </span>
                    </div>
                    <div className="tables-manage-section-actions">
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => {
                          setEditingSectionName(s);
                          setEditSectionInput(s);
                        }}
                        data-testid={`tables-rename-section-${s}`}
                      >
                        <Localized id="tables-rename-section">
                          <span>Rename</span>
                        </Localized>
                      </Button>
                      {s !== 'Main' && (
                        <Button
                          variant="danger"
                          size="sm"
                          onClick={() => void handleDeleteSection(s)}
                          data-testid={`tables-delete-section-${s}`}
                        >
                          <Localized id="tables-delete-section">
                            <span>Delete</span>
                          </Localized>
                        </Button>
                      )}
                    </div>
                  </>
                )}
              </div>
            );
          })}
        </div>
      </div>
      <div className="tables-modal-footer">
        <Button
          variant="ghost"
          type="button"
          onClick={() => setShowManageSections(false)}
        >
          <Localized id="close">
            <span>Close</span>
          </Localized>
        </Button>
      </div>
    </div>
  </div>
  );
}

interface TableDetailPanelProps {
  l10n: L10n;
  selected: Table;
  detailRef: React.RefObject<HTMLDivElement | null>;
  statusLabel: (status: string) => string;
  reservation: ReservationDetails | null;
  activeBill: HeldCartRow | undefined;
  getConflict: (tabId?: string | null) => TabLease | null;
  forceTakeover: (tabId: string, tableNumber?: string) => Promise<void>;
  addToast: ToastContextValue['addToast'];
  actionError: string | null;
  showReleaseConfirm: boolean;
  setShowReleaseConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  showDeleteConfirm: boolean;
  setShowDeleteConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  pendingId: string | null;
  statusAction: (table: Table) => Promise<void>;
  handleDeleteTable: (tableId: string) => Promise<void>;
  onSelectTable: ((tableName: string) => void) | undefined;
  closeDetail: () => void;
  handleSeatReservedGuests: (table: Table) => Promise<void>;
  setReserveModal: React.Dispatch<React.SetStateAction<TableReservationModalState | null>>;
  handleQuickMarkCleaned: (table: Table) => Promise<void>;
  handleQuickSeatWalkin: (table: Table, partySize: number) => Promise<void>;
  printBillEnabled: boolean | null;
  printingBill: boolean;
  handlePrintBillForTable: (t: Table) => Promise<void>;
  tableTransferEnabled: boolean | null;
  handleOpenMoveTable: (t: Table) => void;
  handleOpenMergeTable: (t: Table) => void;
  openEditTableModal: (t: Table) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TableDetailPanel(props: TableDetailPanelProps) {
  const { l10n, selected, detailRef, statusLabel, reservation, activeBill, getConflict, forceTakeover, addToast, actionError, showReleaseConfirm, setShowReleaseConfirm, showDeleteConfirm, setShowDeleteConfirm, pendingId, statusAction, handleDeleteTable, onSelectTable, closeDetail, handleSeatReservedGuests, setReserveModal, handleQuickMarkCleaned, handleQuickSeatWalkin, printBillEnabled, printingBill, handlePrintBillForTable, tableTransferEnabled, handleOpenMoveTable, handleOpenMergeTable, openEditTableModal } = props;
  return (
    <div className="tables-detail" ref={detailRef} role="dialog" aria-modal="true" aria-label={l10n.getString('tables-detail-label')}>
      <h2>{selected.name}</h2>
      <p><Localized id="tables-capacity-label" vars={{ capacity: selected.capacity }}><span>Capacity: {selected.capacity}</span></Localized></p>
      <p><Localized id="tables-status-label" vars={{ status: statusLabel(selected.status) }}><span>Status: {statusLabel(selected.status)}</span></Localized></p>
      <p><Localized id="tables-section-label" vars={{ section: selected.section || '—' }}><span>Section: {selected.section || '—'}</span></Localized></p>

      {reservation && <ReservationCard l10n={l10n} reservation={reservation} />}

      {activeBill && !reservation && <ActiveBillInfo l10n={l10n} activeBill={activeBill} />}

      {activeBill && getConflict(activeBill.id) && (
        <TabConflictBanner l10n={l10n} selected={selected} activeBill={activeBill} conflictLease={getConflict(activeBill.id)!} forceTakeover={forceTakeover} addToast={addToast} />
      )}

      {actionError && (
        <p className="tables-action-error" role="alert">
          <Localized id="tables-action-error">Could not update this table.</Localized>
          <span className="tables-action-error-detail">{actionError}</span>
        </p>
      )}

      {showReleaseConfirm && activeBill && (
        <ReleaseConfirmBanner selected={selected} activeBill={activeBill} pendingId={pendingId} setShowReleaseConfirm={setShowReleaseConfirm} statusAction={statusAction} />
      )}

      {showDeleteConfirm && (
        <DeleteConfirmBanner selected={selected} pendingId={pendingId} setShowDeleteConfirm={setShowDeleteConfirm} handleDeleteTable={handleDeleteTable} />
      )}

      <DetailActions selected={selected} activeBill={activeBill} pendingId={pendingId} showReleaseConfirm={showReleaseConfirm} showDeleteConfirm={showDeleteConfirm} setShowReleaseConfirm={setShowReleaseConfirm} setShowDeleteConfirm={setShowDeleteConfirm} onSelectTable={onSelectTable} closeDetail={closeDetail} statusAction={statusAction} handleSeatReservedGuests={handleSeatReservedGuests} setReserveModal={setReserveModal} handleQuickMarkCleaned={handleQuickMarkCleaned} handleQuickSeatWalkin={handleQuickSeatWalkin} printBillEnabled={printBillEnabled} printingBill={printingBill} handlePrintBillForTable={handlePrintBillForTable} tableTransferEnabled={tableTransferEnabled} handleOpenMoveTable={handleOpenMoveTable} handleOpenMergeTable={handleOpenMergeTable} openEditTableModal={openEditTableModal} />
    </div>
  );
}

interface ReservationCardProps {
  l10n: L10n;
  reservation: ReservationDetails;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReservationCard(props: ReservationCardProps) {
  const { l10n, reservation } = props;
  return (
  <div className="tables-reservation-card" data-testid="tables-reservation-card">
    <div className="tables-reservation-header">
      <span className="tables-reservation-icon" aria-hidden="true">📅</span>
      <div>
        <h3 className="tables-reservation-guest">{reservation.guestName}</h3>
        {reservation.time && (
          <span className="tables-reservation-time">
            {reservation.time} {reservation.partySize ? `(${reservation.partySize}p)` : ''}
          </span>
        )}
      </div>
    </div>
    {reservation.phone && (
      <div className="tables-reservation-row">
        <span className="tables-reservation-label">{l10n.getString('tables-reserve-phone-label')}:</span>
        <span>{reservation.phone}</span>
      </div>
    )}
    {reservation.notes && (
      <div className="tables-reservation-row">
        <span className="tables-reservation-label">{l10n.getString('tables-reserve-notes-label')}:</span>
        <span>{reservation.notes}</span>
      </div>
    )}
  </div>
  );
}

interface ActiveBillInfoProps {
  l10n: L10n;
  activeBill: HeldCartRow;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ActiveBillInfo(props: ActiveBillInfoProps) {
  const { l10n, activeBill } = props;
  return (
  <div className="tables-active-bill-info">
    <div className="tables-active-bill-title">
      <Localized id="tables-active-tab-label" vars={{ label: activeBill.label }}>
        <span>Active Tab: {activeBill.label}</span>
      </Localized>
    </div>
    <div className="tables-active-bill-meta">
      {l10n.getString('retail-cart-items', { count: activeBill.item_count }, `${activeBill.item_count} items`)} · {formatMoney({ minor_units: activeBill.total_minor, currency: activeBill.currency })}
      {activeBill.created_at && (
        <> · ⏱️ {Math.max(0, Math.floor((Date.now() - new Date(activeBill.created_at).getTime()) / 60000))}m</>
      )}
    </div>
  </div>
  );
}

interface TabConflictBannerProps {
  l10n: L10n;
  selected: Table;
  activeBill: HeldCartRow;
  conflictLease: TabLease;
  forceTakeover: (tabId: string, tableNumber?: string) => Promise<void>;
  addToast: ToastContextValue['addToast'];
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TabConflictBanner(props: TabConflictBannerProps) {
  const { l10n, selected, activeBill, conflictLease, forceTakeover, addToast } = props;
  return (
    <div className="tables-warning-banner" role="alert" data-testid="tables-tab-conflict-banner">
      <div className="tables-warning-title">
        <Localized id="tables-tab-conflict-warning" vars={{ terminal: conflictLease.terminalName }}>
          <span>{conflictLease.terminalName} is currently editing this tab</span>
        </Localized>
      </div>
      <div className="tables-warning-actions">
        <Button
          variant="primary"
          size="sm"
          data-testid="tables-tab-takeover-btn"
          onClick={async () => {
            await forceTakeover(activeBill.id, selected.name);
            addToast({
              message: l10n.getString('tables-toast-takeover-success', { terminal: conflictLease.terminalName }),
              type: 'success',
            });
          }}
        >
          <Localized id="tables-tab-takeover">
            <span>Take Over Tab</span>
          </Localized>
        </Button>
      </div>
    </div>
  );
}

interface ReleaseConfirmBannerProps {
  selected: Table;
  activeBill: HeldCartRow;
  pendingId: string | null;
  setShowReleaseConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  statusAction: (table: Table) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ReleaseConfirmBanner(props: ReleaseConfirmBannerProps) {
  const { selected, activeBill, pendingId, setShowReleaseConfirm, statusAction } = props;
  return (
  <div className="tables-warning-banner">
    <div className="tables-warning-title">
      <Localized id="tables-release-confirm-title" vars={{ amount: formatMoney({ minor_units: activeBill.total_minor, currency: activeBill.currency }) }}>
        <span>Table has an active tab ({formatMoney({ minor_units: activeBill.total_minor, currency: activeBill.currency })})</span>
      </Localized>
    </div>
    <div className="tables-warning-desc">
      <Localized id="tables-release-confirm-desc">
        <span>Releasing will mark the table as available without closing or settling this unpaid bill. Are you sure?</span>
      </Localized>
    </div>
    <div className="tables-warning-actions">
      <Button
        variant="danger"
        size="sm"
        state={pendingId === selected.id ? 'processing' : 'ready'}
        onClick={() => {
          setShowReleaseConfirm(false);
          void statusAction(selected);
        }}
      >
        <Localized id="tables-confirm-release">
          <span>Confirm Release</span>
        </Localized>
      </Button>
      <Button variant="ghost" size="sm" onClick={() => setShowReleaseConfirm(false)}>
        <Localized id="cancel">
          <span>Cancel</span>
        </Localized>
      </Button>
    </div>
  </div>
  );
}

interface DeleteConfirmBannerProps {
  selected: Table;
  pendingId: string | null;
  setShowDeleteConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  handleDeleteTable: (tableId: string) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DeleteConfirmBanner(props: DeleteConfirmBannerProps) {
  const { selected, pendingId, setShowDeleteConfirm, handleDeleteTable } = props;
  return (
  <div className="tables-warning-banner">
    <div className="tables-warning-title">
      <Localized id="tables-delete-confirm" vars={{ name: selected.name }}>
        <span>Are you sure you want to delete table {selected.name}?</span>
      </Localized>
    </div>
    <div className="tables-warning-actions">
      <Button
        variant="danger"
        size="sm"
        state={pendingId === selected.id ? 'processing' : 'ready'}
        onClick={() => void handleDeleteTable(selected.id)}
      >
        <Localized id="delete"><span>Delete</span></Localized>
      </Button>
      <Button variant="ghost" size="sm" onClick={() => setShowDeleteConfirm(false)}>
        <Localized id="cancel"><span>Cancel</span></Localized>
      </Button>
    </div>
  </div>
  );
}

interface DetailActionsProps {
  selected: Table;
  activeBill: HeldCartRow | undefined;
  pendingId: string | null;
  showReleaseConfirm: boolean;
  showDeleteConfirm: boolean;
  setShowReleaseConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  setShowDeleteConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  onSelectTable: ((tableName: string) => void) | undefined;
  closeDetail: () => void;
  statusAction: (table: Table) => Promise<void>;
  handleSeatReservedGuests: (table: Table) => Promise<void>;
  setReserveModal: React.Dispatch<React.SetStateAction<TableReservationModalState | null>>;
  handleQuickMarkCleaned: (table: Table) => Promise<void>;
  handleQuickSeatWalkin: (table: Table, partySize: number) => Promise<void>;
  printBillEnabled: boolean | null;
  printingBill: boolean;
  handlePrintBillForTable: (t: Table) => Promise<void>;
  tableTransferEnabled: boolean | null;
  handleOpenMoveTable: (t: Table) => void;
  handleOpenMergeTable: (t: Table) => void;
  openEditTableModal: (t: Table) => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DetailActions(props: DetailActionsProps) {
  const { selected, activeBill, pendingId, showReleaseConfirm, showDeleteConfirm, setShowReleaseConfirm, setShowDeleteConfirm, onSelectTable, closeDetail, statusAction, handleSeatReservedGuests, setReserveModal, handleQuickMarkCleaned, handleQuickSeatWalkin, printBillEnabled, printingBill, handlePrintBillForTable, tableTransferEnabled, handleOpenMoveTable, handleOpenMergeTable, openEditTableModal } = props;
  return (
  <div className="tables-detail-actions">
    {onSelectTable && (
      <Button
        variant="primary"
        size="sm"
        className="tables-primary-action-btn"
        data-testid="tables-assign-to-order-btn"
        onClick={() => {
          onSelectTable(selected.name);
          closeDetail();
        }}
      >
        <Localized id={activeBill ? 'tables-resume-tab' : 'tables-assign-to-order'}>
          <span>{activeBill ? 'Resume Tab / Order' : 'Select for Order'}</span>
        </Localized>
      </Button>
    )}
    {!showReleaseConfirm && !showDeleteConfirm && (
      <>
        <DetailStatusActions selected={selected} activeBill={activeBill} pendingId={pendingId} setShowReleaseConfirm={setShowReleaseConfirm} statusAction={statusAction} handleSeatReservedGuests={handleSeatReservedGuests} setReserveModal={setReserveModal} handleQuickMarkCleaned={handleQuickMarkCleaned} handleQuickSeatWalkin={handleQuickSeatWalkin} />
        <DetailBillActions selected={selected} activeBill={activeBill} printBillEnabled={printBillEnabled} printingBill={printingBill} handlePrintBillForTable={handlePrintBillForTable} tableTransferEnabled={tableTransferEnabled} handleOpenMoveTable={handleOpenMoveTable} handleOpenMergeTable={handleOpenMergeTable} openEditTableModal={openEditTableModal} setShowDeleteConfirm={setShowDeleteConfirm} />
      </>
    )}
    <Button variant="ghost" size="sm" className="tables-close-btn" onClick={closeDetail}>
      <Localized id="close">Close</Localized>
    </Button>
  </div>
  );
}

interface DetailStatusActionsProps {
  selected: Table;
  activeBill: HeldCartRow | undefined;
  pendingId: string | null;
  setShowReleaseConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  statusAction: (table: Table) => Promise<void>;
  handleSeatReservedGuests: (table: Table) => Promise<void>;
  setReserveModal: React.Dispatch<React.SetStateAction<TableReservationModalState | null>>;
  handleQuickMarkCleaned: (table: Table) => Promise<void>;
  handleQuickSeatWalkin: (table: Table, partySize: number) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DetailStatusActions(props: DetailStatusActionsProps) {
  const { selected, activeBill, pendingId, setShowReleaseConfirm, statusAction, handleSeatReservedGuests, setReserveModal, handleQuickMarkCleaned, handleQuickSeatWalkin } = props;
  return (
    <>
  {selected.status === 'reserved' && (
    <Button
      variant="primary"
      size="sm"
      className="tables-primary-action-btn"
      data-testid="tables-seat-guests-btn"
      state={pendingId === selected.id ? 'processing' : 'ready'}
      onClick={() => void handleSeatReservedGuests(selected)}
    >
      <Localized id="tables-seat-guests">
        <span>Seat Guests</span>
      </Localized>
    </Button>
  )}
  <Button
    variant={selected.status === 'occupied' ? 'danger' : selected.status === 'reserved' ? 'ghost' : 'primary'}
    size="sm"
    state={pendingId === selected.id ? 'processing' : 'ready'}
    onClick={() => {
      if (selected.status === 'occupied' && activeBill) {
        setShowReleaseConfirm(true);
      } else {
        void statusAction(selected);
      }
    }}
  >
    <Localized id={selected.status === 'occupied' ? 'tables-release' : selected.status === 'available' ? 'tables-mark-reserved' : 'tables-mark-available'}>
      {selected.status === 'occupied' ? 'Release' : selected.status === 'available' ? 'Mark Reserved' : 'Mark Available'}
    </Localized>
  </Button>
  {selected.status === 'available' && (
    <Button
      variant="ghost"
      size="sm"
      data-testid="tables-open-reserve-btn"
      onClick={() => {
        setReserveModal({
          table: selected,
          guestName: '',
          phone: '',
          partySize: selected.capacity || 4,
          time: '',
          notes: '',
        });
      }}
    >
      <Localized id="tables-reserve-table">
        <span>Reserve Table</span>
      </Localized>
    </Button>
  )}
  {selected.status === 'cleaning' && (
    <Button
      variant="primary"
      size="sm"
      className="tables-mark-cleaned-btn"
      data-testid="tables-mark-cleaned-btn"
      state={pendingId === selected.id ? 'processing' : 'ready'}
      onClick={() => void handleQuickMarkCleaned(selected)}
    >
      <Localized id="tables-mark-cleaned-quick">
        <span>Mark Cleaned (Available)</span>
      </Localized>
    </Button>
  )}
  {selected.status === 'available' && (
    <div className="tables-quick-seat-row" data-testid="tables-quick-seat-row">
      <span className="tables-quick-seat-label">
        <Localized id="tables-quick-seat-walkin"><span>Quick Seat:</span></Localized>
      </span>
      <div className="tables-quick-seat-chips">
        {[1, 2, 3, 4, 5, 6].map((size) => (
          <Button
            key={size}
            variant="ghost"
            size="sm"
            className="tables-quick-seat-chip"
            data-testid={`tables-quick-seat-${size}`}
            state={pendingId === selected.id ? 'processing' : 'ready'}
            onClick={() => void handleQuickSeatWalkin(selected, size)}
          >
            {size}p
          </Button>
        ))}
      </div>
    </div>
  )}
    </>
  );
}

interface DetailBillActionsProps {
  selected: Table;
  activeBill: HeldCartRow | undefined;
  printBillEnabled: boolean | null;
  printingBill: boolean;
  handlePrintBillForTable: (t: Table) => Promise<void>;
  tableTransferEnabled: boolean | null;
  handleOpenMoveTable: (t: Table) => void;
  handleOpenMergeTable: (t: Table) => void;
  openEditTableModal: (t: Table) => void;
  setShowDeleteConfirm: React.Dispatch<React.SetStateAction<boolean>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DetailBillActions(props: DetailBillActionsProps) {
  const { selected, activeBill, printBillEnabled, printingBill, handlePrintBillForTable, tableTransferEnabled, handleOpenMoveTable, handleOpenMergeTable, openEditTableModal, setShowDeleteConfirm } = props;
  return (
    <>
  {activeBill && printBillEnabled !== false && (
    <Button
      variant="ghost"
      size="sm"
      data-testid="tables-print-bill-btn"
      disabled={printingBill}
      state={printingBill ? 'processing' : 'ready'}
      onClick={() => void handlePrintBillForTable(selected)}
    >
      <Localized id="tables-print-bill">
        <span>Print Bill</span>
      </Localized>
    </Button>
  )}
  {activeBill && tableTransferEnabled !== false && (
    <>
      <Button
        variant="ghost"
        size="sm"
        data-testid="tables-move-table-btn"
        onClick={() => handleOpenMoveTable(selected)}
      >
        <Localized id="tables-move-table">
          <span>Move Table</span>
        </Localized>
      </Button>
      <Button
        variant="ghost"
        size="sm"
        data-testid="tables-merge-table-btn"
        onClick={() => handleOpenMergeTable(selected)}
      >
        <Localized id="tables-merge-table">
          <span>Merge Table</span>
        </Localized>
      </Button>
    </>
  )}
  <Button
    variant="ghost"
    size="sm"
    data-testid="tables-edit-table-btn"
    onClick={() => {
      openEditTableModal(selected);
    }}
  >
    <Localized id="tables-edit-table">
      <span>Edit Table</span>
    </Localized>
  </Button>
  <Button
    variant="ghost"
    size="sm"
    data-testid="tables-delete-table-btn"
    disabled={Boolean(activeBill || selected.status === 'occupied')}
    onClick={() => setShowDeleteConfirm(true)}
  >
    <Localized id="tables-delete-table">
      <span>Delete Table</span>
    </Localized>
  </Button>
    </>
  );
}

/** Reservation details from the held cart's record, falling back field by
 *  field to what the bill label already named. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function mergeReservationDetails(
  data: { customerName?: string; phone?: string; partySize?: number; reservationTime?: string; notes?: string },
  initial: ReservationDetails | null,
): ReservationDetails {
  return {
    guestName: data.customerName || initial?.guestName || 'Guest',
    phone: data.phone || initial?.phone,
    partySize: typeof data.partySize === 'number' ? data.partySize : initial?.partySize,
    time: data.reservationTime || initial?.time,
    notes: data.notes || initial?.notes,
  };
}

interface TableStatusTagProps {
  t: Table;
  bill: HeldCartRow | undefined;
  reservation: ReservationDetails | null;
  elapsedMinutes: number | null;
  isSlaWarn: boolean;
  isSlaCritical: boolean;
  l10n: L10n;
  statusLabel: (status: string) => string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TableStatusTag(props: TableStatusTagProps) {
  const { t, bill, reservation, elapsedMinutes, isSlaWarn, isSlaCritical, l10n, statusLabel } = props;
  return (
  <span className="tables-table-status">
    {reservation ? (
      <span className="tables-table-reservation-tag" data-testid={`tables-reservation-tag-${t.name}`}>
        📅 {reservation.guestName}{reservation.time ? ` · ${reservation.time}` : ''}
      </span>
    ) : bill ? (
      <span className="tables-table-bill-tag">
        <span className="tables-table-bill-items">
          {l10n.getString('retail-cart-items', { count: bill.item_count }, `${bill.item_count} items`)}
        </span>
        {bill.total_minor > 0 && (
          <span className="tables-table-bill-amount">
            {formatMoney({ minor_units: bill.total_minor, currency: bill.currency })}
          </span>
        )}
        {elapsedMinutes !== null && (
          <span className={`tables-table-timer${isSlaCritical ? ' tables-table-timer--critical' : isSlaWarn ? ' tables-table-timer--warn' : ''}`}>
            ⏱️ {elapsedMinutes}m
          </span>
        )}
      </span>
    ) : (
      statusLabel(t.status)
    )}
  </span>
  );
}

interface FloorTableButtonProps {
  t: Table;
  bill: HeldCartRow | undefined;
  reservation: ReservationDetails | null;
  joinedTable: string | null;
  arrangeMode: boolean;
  draggingTableId: string | null;
  arrangeSelectedTableId: string | null;
  pendingId: string | null;
  l10n: L10n;
  statusLabel: (status: string) => string;
  setArrangeSelectedTableId: React.Dispatch<React.SetStateAction<string | null>>;
  openDetail: (t: Table) => void;
  handlePointerDownTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => void;
  handlePointerMoveTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => void;
  handlePointerUpTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => Promise<void>;
  handlePointerDownResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerMoveResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerUpResize: (e: React.PointerEvent, t: Table) => Promise<void>;
}


/**
 * Accessible name for a floor table. Capacity is folded in: the visible
 * badge is abbreviated ("12p") and aria-hidden, so without this
 * assistive tech never hears the seat count.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function floorTableAriaLabel(
  t: Table,
  l10n: L10n,
  statusLabel: (status: string) => string,
): string {
  const base = l10n.getString('tables-table-label', { name: t.name, status: statusLabel(t.status) });
  return t.capacity > 0 ? `${base}, ${t.capacity} seats` : base;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function FloorTableButton(props: FloorTableButtonProps) {
  const { t, bill, reservation, joinedTable, arrangeMode, draggingTableId, arrangeSelectedTableId, pendingId, l10n, statusLabel, setArrangeSelectedTableId, openDetail, handlePointerDownTable, handlePointerMoveTable, handlePointerUpTable, handlePointerDownResize, handlePointerMoveResize, handlePointerUpResize } = props;
  const shape = t.shape || 'circle';
  // TBL-08 front-end clamp: old persisted geometry could predate the
  // backend bounds check, so never render a sub-2% interactive control.
  const w = Math.max(t.width ?? 8, 2);
  const h = Math.max(t.height ?? 8, 2);
  const elapsedMinutes = bill?.created_at
    ? Math.max(0, Math.floor((Date.now() - new Date(bill.created_at).getTime()) / 60000))
    : null;
  const isSlaWarn = elapsedMinutes !== null && elapsedMinutes >= 60;
  const isSlaCritical = elapsedMinutes !== null && elapsedMinutes >= 90;
  const isArrangeSelected = arrangeMode && arrangeSelectedTableId === t.id;
  return (
  // The floor plan is a role="list" (aria-label above), so each table
  // must be wrapped in a list item. It cannot be put ON the button:
  // role="listitem" is not permitted on <button> (axe
  // aria-allowed-role), so the wrapper carries it instead. Without the
  // wrapper the container advertised a list whose only children were
  // buttons, and a screen reader announced an empty list.
  <div key={t.id} role="listitem">
  <Button
    variant="ghost"
    size="sm"
    className={`tables-table tables-table--${t.status} tables-table--${shape}${bill ? ' tables-table--has-bill' : ''}${isSlaCritical ? ' tables-table--sla-critical' : isSlaWarn ? ' tables-table--sla-warn' : ''}${arrangeMode ? ' tables-table--arranging' : ''}${draggingTableId === t.id ? ' tables-table--dragging' : ''}${isArrangeSelected ? ' tables-table--selected-arrange' : ''}`}
    onClick={() => {
      if (arrangeMode) {
        setArrangeSelectedTableId(t.id);
        return;
      }
      openDetail(t);
    }}
    // TBL-05: the context-menu shortcut opens the accessible detail
    // panel (the visible, keyboard-operable actions menu) instead of
    // mutating directly, so every operator path goes through the same
    // confirmed, error-aware action.
    onContextMenu={(e) => {
      e.preventDefault();
      if (arrangeMode) return;
      openDetail(t);
    }}
    onPointerDown={(e) => handlePointerDownTable(e, t)}
    onPointerMove={(e) => handlePointerMoveTable(e, t)}
    onPointerUp={(e) => void handlePointerUpTable(e, t)}
    onPointerCancel={(e) => void handlePointerUpTable(e, t)}
    disabled={!arrangeMode && pendingId === t.id}
    style={{
      left: `${t.pos_x}%`, top: `${t.pos_y}%`,
      width: `${w}%`, height: `${h}%`,
    }}
    aria-label={floorTableAriaLabel(t, l10n, statusLabel)}
  >
    <FloorTableButtonContent t={t} bill={bill} reservation={reservation} joinedTable={joinedTable} elapsedMinutes={elapsedMinutes} isSlaWarn={isSlaWarn} isSlaCritical={isSlaCritical} isArrangeSelected={isArrangeSelected} l10n={l10n} statusLabel={statusLabel} handlePointerDownResize={handlePointerDownResize} handlePointerMoveResize={handlePointerMoveResize} handlePointerUpResize={handlePointerUpResize} />
  </Button>
  </div>
  );
}

interface FloorTableButtonContentProps {
  t: Table;
  bill: HeldCartRow | undefined;
  reservation: ReservationDetails | null;
  joinedTable: string | null;
  elapsedMinutes: number | null;
  isSlaWarn: boolean;
  isSlaCritical: boolean;
  isArrangeSelected: boolean;
  l10n: L10n;
  statusLabel: (status: string) => string;
  handlePointerDownResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerMoveResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerUpResize: (e: React.PointerEvent, t: Table) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function FloorTableButtonContent(props: FloorTableButtonContentProps) {
  const { t, bill, reservation, joinedTable, elapsedMinutes, isSlaWarn, isSlaCritical, isArrangeSelected, l10n, statusLabel, handlePointerDownResize, handlePointerMoveResize, handlePointerUpResize } = props;
  return (
    <>
    {t.capacity > 0 && (
      <span className="tables-table-capacity" aria-hidden="true">
        {t.capacity}p
      </span>
    )}
    <span className="tables-table-name">{t.name}</span>
    <TableStatusTag t={t} bill={bill} reservation={reservation} elapsedMinutes={elapsedMinutes} isSlaWarn={isSlaWarn} isSlaCritical={isSlaCritical} l10n={l10n} statusLabel={statusLabel} />
    {joinedTable && (
      <span className="tables-table-joined-tag" data-testid={`tables-joined-tag-${t.name}`}>
        <Localized id="tables-table-joined-badge" vars={{ joined: joinedTable }}>
          <span>🔗 +T{joinedTable}</span>
        </Localized>
      </span>
    )}
    {isArrangeSelected && (
      <span
        className="tables-table-resize-handle"
        data-testid={`tables-resize-handle-${t.name}`}
        onPointerDown={(e) => handlePointerDownResize(e, t)}
        onPointerMove={(e) => handlePointerMoveResize(e, t)}
        onPointerUp={(e) => void handlePointerUpResize(e, t)}
        onPointerCancel={(e) => void handlePointerUpResize(e, t)}
        aria-hidden="true"
      >
        ↘
      </span>
    )}
    </>
  );
}

interface ArrangeInspectorProps {
  l10n: L10n;
  arrangeTable: Table;
  handleUpdateArrangeShape: (newShape: string) => Promise<void>;
  handleAdjustArrangeSize: (deltaW: number, deltaH: number) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function ArrangeInspector(props: ArrangeInspectorProps) {
  const { l10n, arrangeTable, handleUpdateArrangeShape, handleAdjustArrangeSize } = props;
  return (
  <div className="tables-arrange-inspector" data-testid="tables-arrange-inspector">
    <div className="tables-arrange-inspector-lead">
      <span className="tables-arrange-inspector-title">
        <Localized id="tables-arrange-selected" vars={{ table: arrangeTable.name }}>
          <span>Editing: Table {arrangeTable.name}</span>
        </Localized>
      </span>
    </div>
    <div className="tables-arrange-inspector-group">
      <span className="tables-arrange-inspector-label">
        <Localized id="tables-arrange-shape"><span>Shape:</span></Localized>
      </span>
      {(['circle', 'square', 'rectangle', 'booth'] as const).map((s) => (
        <Button
          key={s}
          variant="ghost"
          size="sm"
          className={`tables-arrange-shape-btn ${arrangeTable.shape === s ? 'active' : ''}`}
          data-testid={`tables-arrange-shape-${s}`}
          onClick={() => void handleUpdateArrangeShape(s)}
        >
          {s === 'circle' ? '⚪' : s === 'square' ? '⬛' : s === 'rectangle' ? '▬' : '🛋️'}{' '}
          <Localized id={`tables-shape-${s}`}><span>{s}</span></Localized>
        </Button>
      ))}
    </div>
    <div className="tables-arrange-inspector-group">
      <span className="tables-arrange-inspector-label">
        <Localized id="tables-arrange-size"><span>Size:</span></Localized>
      </span>
      <Button
        variant="ghost"
        size="sm"
        className="tables-arrange-step-btn"
        data-testid="tables-arrange-width-dec"
        onClick={() => void handleAdjustArrangeSize(-2, 0)}
        title={l10n.getString('tables-arrange-decrease-width')}
      >
        <Localized id="tables-arrange-width-short"><span>W -</span></Localized>
      </Button>
      <span className="tables-arrange-dim">{arrangeTable.width}%</span>
      <Button
        variant="ghost"
        size="sm"
        className="tables-arrange-step-btn"
        data-testid="tables-arrange-width-inc"
        onClick={() => void handleAdjustArrangeSize(2, 0)}
        title={l10n.getString('tables-arrange-increase-width')}
      >
        <Localized id="tables-arrange-width-short"><span>W +</span></Localized>
      </Button>
      <Button
        variant="ghost"
        size="sm"
        className="tables-arrange-step-btn"
        data-testid="tables-arrange-height-dec"
        onClick={() => void handleAdjustArrangeSize(0, -2)}
        title={l10n.getString('tables-arrange-decrease-height')}
      >
        <Localized id="tables-arrange-height-short"><span>H -</span></Localized>
      </Button>
      <span className="tables-arrange-dim">{arrangeTable.height}%</span>
      <Button
        variant="ghost"
        size="sm"
        className="tables-arrange-step-btn"
        data-testid="tables-arrange-height-inc"
        onClick={() => void handleAdjustArrangeSize(0, 2)}
        title={l10n.getString('tables-arrange-increase-height')}
      >
        <Localized id="tables-arrange-height-short"><span>H +</span></Localized>
      </Button>
    </div>
  </div>
  );
}

interface TablesHeaderProps {
  l10n: L10n;
  onBack: (() => void) | undefined;
  hideTitle: boolean | undefined;
  showLegend: boolean;
  setShowLegend: React.Dispatch<React.SetStateAction<boolean>>;
  arrangeMode: boolean;
  setArrangeMode: React.Dispatch<React.SetStateAction<boolean>>;
  openAddTableModal: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TablesHeader(props: TablesHeaderProps) {
  const { l10n, onBack, hideTitle, showLegend, setShowLegend, arrangeMode, setArrangeMode, openAddTableModal } = props;
  return (
  <div className="tables-header">
    <div className="tables-header-lead">
      {onBack && (
        <button
          type="button"
          className="tables-back-btn"
          onClick={onBack}
          aria-label={requiredLocalized(l10n, 'back')}
          data-testid="tables-back-btn"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
            <line x1="19" y1="12" x2="5" y2="12" />
            <polyline points="12 19 5 12 12 5" />
          </svg>
        </button>
      )}
      {!hideTitle && (
        <h1 className="tables-title"><Localized id="tables-title">Table Management</Localized></h1>
      )}
    </div>
    <div className="tables-header-actions">
      <Button
        variant="ghost"
        size="sm"
        className={`tables-legend-toggle ${showLegend ? 'active' : ''}`}
        data-testid="tables-legend-toggle-btn"
        onClick={() => setShowLegend((v) => !v)}
      >
        <span>{l10n.getString('tables-legend')}</span>
      </Button>
      <Button
        variant={arrangeMode ? 'primary' : 'ghost'}
        size="sm"
        className={`tables-arrange-toggle ${arrangeMode ? 'active' : ''}`}
        data-testid="tables-arrange-mode-btn"
        onClick={() => setArrangeMode((v) => !v)}
      >
        <Localized id={arrangeMode ? 'tables-done-arranging' : 'tables-arrange-mode'}>
          <span>{arrangeMode ? 'Done Arranging' : 'Arrange Tables'}</span>
        </Localized>
      </Button>
      <Button
        variant="primary"
        size="sm"
        data-testid="tables-add-table-btn"
        onClick={openAddTableModal}
      >
        <Localized id="tables-add-table">
          <span>+ Add Table</span>
        </Localized>
      </Button>
    </div>
  </div>
  );
}

interface SectionBarProps {
  l10n: L10n;
  sections: string[];
  section: string | null;
  setSection: React.Dispatch<React.SetStateAction<string | null>>;
  allTotal: number;
  allOccupied: number;
  getSectionCounts: (secName: string) => { total: number; occupied: number };
  setShowManageSections: React.Dispatch<React.SetStateAction<boolean>>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SectionBar(props: SectionBarProps) {
  const { l10n, sections, section, setSection, allTotal, allOccupied, getSectionCounts, setShowManageSections } = props;
  return (
  <div className="tables-sections">
    <Button
      variant="ghost"
      size="sm"
      className={`tables-section-btn ${section === null ? 'active' : ''}`}
      onClick={() => setSection(null)}
    >
      <span className="tables-section-label">
        <Localized id="tables-all">All</Localized>
      </span>
      {allTotal > 0 && (
        <span
          className={`tables-section-badge${allOccupied > 0 ? ' tables-section-badge--occupied' : ''}`}
          data-testid="tables-section-badge-all"
        >
          {allOccupied > 0 ? `${allOccupied}/${allTotal}` : allTotal}
        </span>
      )}
    </Button>
    {sections.map((s) => {
      const counts = getSectionCounts(s);
      return (
        <Button
          variant="ghost"
          size="sm"
          key={s}
          className={`tables-section-btn ${section === s ? 'active' : ''}`}
          onClick={() => setSection(s)}
        >
          <span className="tables-section-label">{s}</span>
          {counts.total > 0 && (
            <span
              className={`tables-section-badge${counts.occupied > 0 ? ' tables-section-badge--occupied' : ''}`}
              data-testid={`tables-section-badge-${s}`}
            >
              {counts.occupied > 0 ? `${counts.occupied}/${counts.total}` : counts.total}
            </span>
          )}
        </Button>
      );
    })}
    <Button
      variant="ghost"
      size="sm"
      className="tables-manage-sections-btn"
      data-testid="tables-manage-sections-btn"
      onClick={() => setShowManageSections(true)}
      title={l10n.getString('tables-manage-sections')}
    >
      <span>⚙️ <Localized id="tables-manage-sections"><span>Manage Sections</span></Localized></span>
    </Button>
  </div>
  );
}

interface TablesLegendProps {
  statusLabel: (status: string) => string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TablesLegend(props: TablesLegendProps) {
  const { statusLabel } = props;
  return (
  <div className="tables-legend" aria-hidden="true" data-testid="tables-legend-bar">
    <div className="tables-legend-item">
      <span className="tables-legend-dot tables-legend-dot--available" />
      <span className="tables-legend-text">{statusLabel('available')}</span>
    </div>
    <div className="tables-legend-item">
      <span className="tables-legend-dot tables-legend-dot--occupied" />
      <span className="tables-legend-text">{statusLabel('occupied')}</span>
    </div>
    <div className="tables-legend-item">
      <span className="tables-legend-dot tables-legend-dot--has-bill" />
      <span className="tables-legend-text"><Localized id="tables-active-tab-short">Open Tab</Localized></span>
    </div>
    <div className="tables-legend-item">
      <span className="tables-legend-dot tables-legend-dot--reserved" />
      <span className="tables-legend-text">{statusLabel('reserved')}</span>
    </div>
    <div className="tables-legend-item">
      <span className="tables-legend-dot tables-legend-dot--cleaning" />
      <span className="tables-legend-text">{statusLabel('cleaning')}</span>
    </div>
  </div>
  );
}

interface TablesLoadErrorsProps {
  error: string | null;
  billsUnknown: boolean;
  retry: () => void;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TablesLoadErrors(props: TablesLoadErrorsProps) {
  const { error, billsUnknown, retry } = props;
  return (
    <>
  {error && (
    <div className="tables-error" role="alert">
      <span className="tables-error-text">
        <Localized id="tables-load-error">Could not load the floor plan.</Localized>
        {error && <span className="tables-error-detail">{error}</span>}
      </span>
      <Button variant="primary" size="sm" onClick={retry}>
        <Localized id="retry">Retry</Localized>
      </Button>
    </div>
  )}

  {/* A bills-only failure: the floor plan loaded, so this must NOT claim the
      plan failed — but it must stop the empty tab list from reading as
      "every table is free". Non-blocking: the cashier can still see the
      plan while choosing to retry. */}
  {billsUnknown && !error && (
    <div className="tables-error" role="alert">
      <span className="tables-error-text">
        <Localized id="tables-bills-unknown">
          Could not check which tables have an open tab.
        </Localized>
      </span>
      <Button variant="primary" size="sm" onClick={retry}>
        <Localized id="retry">Retry</Localized>
      </Button>
    </div>
  )}
    </>
  );
}

interface TablesFloorplanProps {
  l10n: L10n;
  floorplanRef: React.RefObject<HTMLDivElement | null>;
  arrangeMode: boolean;
  loading: boolean;
  tables: Table[];
  showEmpty: boolean;
  section: string | null;
  setSection: React.Dispatch<React.SetStateAction<string | null>>;
  openAddTableModal: () => void;
  visibleTables: Table[];
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  getTableReservation: (tableName: string) => ReservationDetails | null;
  getTableJoined: (tableName: string) => string | null;
  draggingTableId: string | null;
  arrangeSelectedTableId: string | null;
  pendingId: string | null;
  statusLabel: (status: string) => string;
  setArrangeSelectedTableId: React.Dispatch<React.SetStateAction<string | null>>;
  openDetail: (t: Table) => void;
  handlePointerDownTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => void;
  handlePointerMoveTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => void;
  handlePointerUpTable: (e: React.PointerEvent<HTMLButtonElement>, t: Table) => Promise<void>;
  handlePointerDownResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerMoveResize: (e: React.PointerEvent, t: Table) => void;
  handlePointerUpResize: (e: React.PointerEvent, t: Table) => Promise<void>;
  handleUpdateArrangeShape: (newShape: string) => Promise<void>;
  handleAdjustArrangeSize: (deltaW: number, deltaH: number) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TablesFloorplan(props: TablesFloorplanProps) {
  const { l10n, floorplanRef, arrangeMode, loading, tables, showEmpty, section, setSection, openAddTableModal, visibleTables, getTableBill, getTableReservation, getTableJoined, draggingTableId, arrangeSelectedTableId, pendingId, statusLabel, setArrangeSelectedTableId, openDetail, handlePointerDownTable, handlePointerMoveTable, handlePointerUpTable, handlePointerDownResize, handlePointerMoveResize, handlePointerUpResize, handleUpdateArrangeShape, handleAdjustArrangeSize } = props;
  return (
  <div
    ref={floorplanRef}
    className={`tables-floorplan${arrangeMode ? ' tables-floorplan--arranging' : ''}`}
    role="list"
    aria-label={l10n.getString('tables-floorplan-label')}
  >
    {loading && tables.length === 0 && (
      <div className="tables-loading" role="status">
        <span className="tables-loading-spinner" aria-hidden="true" />
        <Localized id="loading">Loading…</Localized>
      </div>
    )}

    {showEmpty && section === null && (
      <div className="tables-empty">
        <span className="tables-empty-icon" aria-hidden="true"><GridIcon /></span>
        <p className="tables-empty-title"><Localized id="tables-empty">No tables configured yet.</Localized></p>
        <p className="tables-empty-desc"><Localized id="tables-empty-desc">Add tables to build your floor plan.</Localized></p>
        <Button
          variant="primary"
          size="sm"
          style={{ marginTop: '12px' }}
          data-testid="tables-empty-add-table-btn"
          onClick={openAddTableModal}
        >
          <Localized id="tables-add-table">
            <span>+ Add Table</span>
          </Localized>
        </Button>
      </div>
    )}

    {showEmpty && section !== null && (
      <div className="tables-empty">
        <span className="tables-empty-icon" aria-hidden="true"><GridIcon /></span>
        <p className="tables-empty-title"><Localized id="tables-empty-filtered">No tables in this section.</Localized></p>
        <Button variant="ghost" size="sm" onClick={() => setSection(null)}>
          <Localized id="tables-all">All</Localized>
        </Button>
      </div>
    )}

    {!showEmpty && visibleTables.map((t) => (
      <FloorTableButton key={t.id} t={t} bill={getTableBill(t.name)} reservation={t.status === 'reserved' ? getTableReservation(t.name) : null} joinedTable={getTableJoined(t.name)} arrangeMode={arrangeMode} draggingTableId={draggingTableId} arrangeSelectedTableId={arrangeSelectedTableId} pendingId={pendingId} l10n={l10n} statusLabel={statusLabel} setArrangeSelectedTableId={setArrangeSelectedTableId} openDetail={openDetail} handlePointerDownTable={handlePointerDownTable} handlePointerMoveTable={handlePointerMoveTable} handlePointerUpTable={handlePointerUpTable} handlePointerDownResize={handlePointerDownResize} handlePointerMoveResize={handlePointerMoveResize} handlePointerUpResize={handlePointerUpResize} />
    ))}

    {arrangeMode && arrangeSelectedTableId && tables.find((t) => t.id === arrangeSelectedTableId) && (
      <ArrangeInspector l10n={l10n} arrangeTable={tables.find((t) => t.id === arrangeSelectedTableId)!} handleUpdateArrangeShape={handleUpdateArrangeShape} handleAdjustArrangeSize={handleAdjustArrangeSize} />
    )}
  </div>
  );
}

interface TablesOverlaysProps {
  l10n: L10n;
  selected: Table | null;
  detailRef: React.RefObject<HTMLDivElement | null>;
  statusLabel: (status: string) => string;
  getTableBill: (tableName: string) => HeldCartRow | undefined;
  getTableReservation: (tableName: string) => ReservationDetails | null;
  selectedReservation: ReservationDetails | null;
  getConflict: (tabId?: string | null) => TabLease | null;
  forceTakeover: (tabId: string, tableNumber?: string) => Promise<void>;
  addToast: ToastContextValue['addToast'];
  actionError: string | null;
  showReleaseConfirm: boolean;
  setShowReleaseConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  showDeleteConfirm: boolean;
  setShowDeleteConfirm: React.Dispatch<React.SetStateAction<boolean>>;
  pendingId: string | null;
  statusAction: (table: Table) => Promise<void>;
  handleDeleteTable: (tableId: string) => Promise<void>;
  onSelectTable: ((tableName: string) => void) | undefined;
  closeDetail: () => void;
  handleSeatReservedGuests: (table: Table) => Promise<void>;
  setReserveModal: React.Dispatch<React.SetStateAction<TableReservationModalState | null>>;
  handleQuickMarkCleaned: (table: Table) => Promise<void>;
  handleQuickSeatWalkin: (table: Table, partySize: number) => Promise<void>;
  printBillEnabled: boolean | null;
  printingBill: boolean;
  handlePrintBillForTable: (t: Table) => Promise<void>;
  tableTransferEnabled: boolean | null;
  handleOpenMoveTable: (t: Table) => void;
  handleOpenMergeTable: (t: Table) => void;
  openEditTableModal: (t: Table) => void;
  showManageSections: boolean;
  sections: string[];
  tables: Table[];
  newSectionInput: string;
  setNewSectionInput: React.Dispatch<React.SetStateAction<string>>;
  editingSectionName: string | null;
  setEditingSectionName: React.Dispatch<React.SetStateAction<string | null>>;
  editSectionInput: string;
  setEditSectionInput: React.Dispatch<React.SetStateAction<string>>;
  setShowManageSections: React.Dispatch<React.SetStateAction<boolean>>;
  handleAddSection: (e: React.FormEvent) => Promise<void>;
  handleRenameSection: (secName: string, newName: string) => Promise<void>;
  handleDeleteSection: (secName: string) => void;
  tableModal: TableModalState | null;
  setTableModal: React.Dispatch<React.SetStateAction<TableModalState | null>>;
  tableModalError: string | null;
  tableModalSaving: boolean;
  handleSaveTableModal: (e: React.FormEvent) => Promise<void>;
  moveTableModal: Table | null;
  setMoveTableModal: React.Dispatch<React.SetStateAction<Table | null>>;
  activeTableList: Table[];
  selectedDestTableId: string;
  setSelectedDestTableId: React.Dispatch<React.SetStateAction<string>>;
  movingTable: boolean;
  handleConfirmMoveTable: () => Promise<void>;
  mergeTableModal: Table | null;
  setMergeTableModal: React.Dispatch<React.SetStateAction<Table | null>>;
  selectedMergeDestTableId: string;
  setSelectedMergeDestTableId: React.Dispatch<React.SetStateAction<string>>;
  mergingTable: boolean;
  handleConfirmMergeTable: () => Promise<void>;
  reserveModal: TableReservationModalState | null;
  reservingTable: boolean;
  handleConfirmReservation: (e: React.FormEvent) => Promise<void>;
  pendingSectionDelete: string | null;
  setPendingSectionDelete: React.Dispatch<React.SetStateAction<string | null>>;
  deletingSection: boolean;
  setDeletingSection: React.Dispatch<React.SetStateAction<boolean>>;
  confirmDeleteSection: (secName: string) => Promise<void>;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function TablesOverlays(props: TablesOverlaysProps) {
  const { l10n, selected, detailRef, statusLabel, getTableBill, getTableReservation, selectedReservation, getConflict, forceTakeover, addToast, actionError, showReleaseConfirm, setShowReleaseConfirm, showDeleteConfirm, setShowDeleteConfirm, pendingId, statusAction, handleDeleteTable, onSelectTable, closeDetail, handleSeatReservedGuests, setReserveModal, handleQuickMarkCleaned, handleQuickSeatWalkin, printBillEnabled, printingBill, handlePrintBillForTable, tableTransferEnabled, handleOpenMoveTable, handleOpenMergeTable, openEditTableModal, showManageSections, sections, tables, newSectionInput, setNewSectionInput, editingSectionName, setEditingSectionName, editSectionInput, setEditSectionInput, setShowManageSections, handleAddSection, handleRenameSection, handleDeleteSection, tableModal, setTableModal, tableModalError, tableModalSaving, handleSaveTableModal, moveTableModal, setMoveTableModal, activeTableList, selectedDestTableId, setSelectedDestTableId, movingTable, handleConfirmMoveTable, mergeTableModal, setMergeTableModal, selectedMergeDestTableId, setSelectedMergeDestTableId, mergingTable, handleConfirmMergeTable, reserveModal, reservingTable, handleConfirmReservation, pendingSectionDelete, setPendingSectionDelete, deletingSection, setDeletingSection, confirmDeleteSection } = props;
  return (
    <>
  {selected && (
    <TableDetailPanel l10n={l10n} selected={selected} detailRef={detailRef} statusLabel={statusLabel} getConflict={getConflict} forceTakeover={forceTakeover} addToast={addToast} actionError={actionError} showReleaseConfirm={showReleaseConfirm} setShowReleaseConfirm={setShowReleaseConfirm} showDeleteConfirm={showDeleteConfirm} setShowDeleteConfirm={setShowDeleteConfirm} pendingId={pendingId} statusAction={statusAction} handleDeleteTable={handleDeleteTable} onSelectTable={onSelectTable} closeDetail={closeDetail} handleSeatReservedGuests={handleSeatReservedGuests} setReserveModal={setReserveModal} handleQuickMarkCleaned={handleQuickMarkCleaned} handleQuickSeatWalkin={handleQuickSeatWalkin} printBillEnabled={printBillEnabled} printingBill={printingBill} handlePrintBillForTable={handlePrintBillForTable} tableTransferEnabled={tableTransferEnabled} handleOpenMoveTable={handleOpenMoveTable} handleOpenMergeTable={handleOpenMergeTable} openEditTableModal={openEditTableModal} activeBill={getTableBill(selected.name)} reservation={selected.status === 'reserved' ? (selectedReservation ?? getTableReservation(selected.name)) : null} />
  )}

  {showManageSections && (
    <ManageSectionsModal l10n={l10n} sections={sections} tables={tables} newSectionInput={newSectionInput} setNewSectionInput={setNewSectionInput} editingSectionName={editingSectionName} setEditingSectionName={setEditingSectionName} editSectionInput={editSectionInput} setEditSectionInput={setEditSectionInput} setShowManageSections={setShowManageSections} handleAddSection={handleAddSection} handleRenameSection={handleRenameSection} handleDeleteSection={handleDeleteSection} />
  )}

  {tableModal && (
    <TableFormModal l10n={l10n} tableModal={tableModal} setTableModal={setTableModal} sections={sections} tableModalError={tableModalError} tableModalSaving={tableModalSaving} handleSaveTableModal={handleSaveTableModal} />
  )}

  {moveTableModal && (
    <MoveTableModal l10n={l10n} moveTableModal={moveTableModal} setMoveTableModal={setMoveTableModal} activeTableList={activeTableList} selectedDestTableId={selectedDestTableId} setSelectedDestTableId={setSelectedDestTableId} movingTable={movingTable} handleConfirmMoveTable={handleConfirmMoveTable} />
  )}

  {mergeTableModal && (
    <MergeTableModal l10n={l10n} mergeTableModal={mergeTableModal} setMergeTableModal={setMergeTableModal} activeTableList={activeTableList} getTableBill={getTableBill} selectedMergeDestTableId={selectedMergeDestTableId} setSelectedMergeDestTableId={setSelectedMergeDestTableId} mergingTable={mergingTable} handleConfirmMergeTable={handleConfirmMergeTable} />
  )}

  {reserveModal && (
    <ReserveTableModal l10n={l10n} reserveModal={reserveModal} setReserveModal={setReserveModal} reservingTable={reservingTable} handleConfirmReservation={handleConfirmReservation} />
  )}

  {/* Consent for the destructive section delete. Replaces the `window.confirm()`
      this handler used to raise: themed, localized through the app's own bundles,
      and NON-BLOCKING, so the till stays responsive while the operator decides.
      `tables-delete-section-confirm` is the message the OS dialog used to carry,
      reused verbatim so the wording the operator already knows is unchanged. */}
  <ConfirmDialog
    open={pendingSectionDelete !== null}
    onCancel={() => setPendingSectionDelete(null)}
    onConfirm={async () => {
      const target = pendingSectionDelete;
      setPendingSectionDelete(null);
      if (target !== null) {
        setDeletingSection(true);
        try {
          await confirmDeleteSection(target);
        } finally {
          setDeletingSection(false);
        }
      }
    }}
    title={requiredLocalized(l10n, 'tables-delete-section')}
    message={requiredLocalized(l10n, 'tables-delete-section-confirm', {
      section: pendingSectionDelete ?? '',
    })}
    variant="danger"
    loading={deletingSection}
  />
    </>
  );
}

/** The store currency from settings, defaulting to IDR. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function storeCurrencyOf(
  optionalSettings: ReturnType<typeof useOptionalSettings>,
): string {
  return optionalSettings?.settings?.store?.currency || 'IDR';
}

/** The operator locale for printed bills, from the first Fluent bundle. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function numLocaleOf(l10n: L10n): string {
  return Array.from((l10n.bundles ?? []) as Iterable<{ locales?: string[] }>)[0]?.locales?.[0] ?? 'en-US';
}

/** Tables in the selected section (all of them when none is selected). */
// skipcq: JS-0067 -- ES module scope, not the global scope
function visibleTablesOf(tables: Table[], section: string | null): Table[] {
  return section === null
    ? tables
    : tables.filter((t) => (t.section || 'Main') === section);
}

/**
 * Why a section rename is refused before any write, or `null` to proceed.
 *
 * `close-edit`: nothing to rename to, the same name, or no session -- the
 * edit closes, as it always has. `keep-edit`: another section already
 * carries the name -- the edit stays open so the operator can pick a
 * different name (see the duplicate-name reasoning at the call site).
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function renameSectionRefusal(
  trimmed: string,
  oldName: string,
  sessionToken: string,
  sections: string[],
): 'close-edit' | 'keep-edit' | null {
  if (!trimmed || trimmed === oldName || !sessionToken) return 'close-edit';
  if (sections.includes(trimmed)) return 'keep-edit';
  return null;
}

/** The section list with `oldName` renamed in place, order preserved. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function renamedSectionList(sections: string[], oldName: string, trimmed: string): string[] {
  return sections.map((s) => (s === oldName ? trimmed : s));
}

/**
 * Move every table in the renamed section onto the new section name,
 * recording each row that DID move in `movedTables` so the caller can move
 * them back if a sibling row (or the section-list write after this) is
 * refused. allSettled, not all: `all` rejects on the first refusal while
 * sibling writes are still landing, so which rows moved would be
 * unknowable in the caller's catch and the rollback could miss one.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
async function moveTablesToRenamedSection(
  sessionToken: string,
  tablesInSection: Table[],
  trimmed: string,
  movedTables: Table[],
): Promise<void> {
  if (tablesInSection.length === 0) return;
  const results = await Promise.allSettled(
    tablesInSection.map((t) =>
      updateTableScoped(sessionToken, { ...t, section: trimmed }),
    ),
  );
  for (const result of results) {
    if (result.status === 'fulfilled') movedTables.push(result.value);
  }
  const refused = results.find(
    (r): r is PromiseRejectedResult => r.status === 'rejected',
  );
  if (refused) throw refused.reason;
}

/** Table management screen — interactive floor-plan view for managing restaurant table status (available, occupied, reserved, cleaning). */
// skipcq: JS-0067 -- ES module scope, not the global scope
export default function TableManagementScreen({ onSelectTable, onBack, hideTitle }: TableManagementScreenProps = {}) {
  const { l10n } = useLocalization();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const optionalSettings = useOptionalSettings();
  const storeCurrency = storeCurrencyOf(optionalSettings);
  // PAPER-DATE-NOT-STORE-DAY-01: the held-cart bill's date line is the STORE's trading
  // day in the operator locale (completedSale.ts paperDateLine).
  const storeTz = useStoreTimezone(sessionToken);
  const numLocale = numLocaleOf(l10n);
  const [tables, setTables] = useState<Table[]>([]);
  const [tablePool, setTablePool] = useState<Table[]>([]);
  const [sections, setSections] = useState<string[]>([]);
  /** Mirror of `sections` for the two handlers that must COMPUTE the next array
   *  and then await a write carrying it.
   *
   *  A functional `setSections(prev => …)` reads like the safe way to get the
   *  live list, but its result is not available on the same pass: React runs the
   *  updater eagerly only when the fiber has no pending lanes, and both callers
   *  queue state first — `confirmDeleteSection` runs from the consent dialog,
   *  which sets `pendingSectionDelete` and `deletingSection` immediately before
   *  it. MEASURED 2026-12-26: deleting a section wrote `[]` to
   *  `restaurant.table_sections`, dropping every section from the setting (the
   *  plan still looked right only because the delete re-reads the table list
   *  afterwards). The ref is assigned during render, so it always names the
   *  array the operator is looking at.
   */
  const sectionsRef = useRef<string[]>([]);
  sectionsRef.current = sections;
  const [openBills, setOpenBills] = useState<HeldCartRow[]>([]);
  /** The open-bill/tab read failed, so `openBills` is NOT authoritative.
   *
   *  `listOpenBillsScoped` was `.catch(() => [])` inside the floor-plan load,
   *  which reports "no open bills" for a read that merely failed — and
   *  `openBills` is what marks a table as occupied and what `handleReserveConfirm`
   *  reads when converting a reservation to a tab. A cashier would therefore see
   *  a table with a RUNNING TAB rendered as free and could seat a walk-in over
   *  it. TBL-02 deliberately keeps known-good tables visible on a refresh
   *  failure; the bills list has no such known-good fallback, so it must say so
   *  instead of asserting empty. */
  const [billsUnknown, setBillsUnknown] = useState(false);
  const [selected, setSelected] = useState<Table | null>(null);
  const [section, setSection] = useState<string | null>(null);
  const toastCtx = useOptionalToast();
  const toastRef = useRef(toastCtx);
  toastRef.current = toastCtx;
  const addToast = useCallback<ToastContextValue['addToast']>(
    (toast) => toastRef.current?.addToast(toast) ?? '',
    [],
  );
  const { getConflict, forceTakeover } = useTabLeases();
  const [printBillEnabled, setPrintBillEnabled] = useState<boolean | null>(null);
  const [tableTransferEnabled, setTableTransferEnabled] = useState<boolean | null>(null);
  const [moveTableModal, setMoveTableModal] = useState<Table | null>(null);
  const [selectedDestTableId, setSelectedDestTableId] = useState<string>('');
  const [movingTable, setMovingTable] = useState(false);
  /** Synchronous mirrors of the modal busy flags — see the re-entry guards on move/merge. */
  const movingTableRef = useRef(false);
  const [mergeTableModal, setMergeTableModal] = useState<Table | null>(null);
  const [selectedMergeDestTableId, setSelectedMergeDestTableId] = useState<string>('');
  const [mergingTable, setMergingTable] = useState(false);
  const mergingTableRef = useRef(false);
  const [reserveModal, setReserveModal] = useState<TableReservationModalState | null>(null);
  const [reservingTable, setReservingTable] = useState(false);
  const reservingTableRef = useRef(false);
  /** In-flight section renames, keyed by the section's current name. The
   *  rename Save button has no busy/disabled state and the edit stays open
   *  until the writes settle, so a double tap re-ran the rename: every table
   *  in the section was written a second time from the pre-rename row spread
   *  (a whole-row update, so the replay can revert a status/position change
   *  that landed between the taps) and the section list persisted twice.
   *  Keyed so a deliberate rename of another section mid-flight is not
   *  swallowed; released in `finally` so a refused rename can be retried. */
  const renamingSectionRef = useRef<Set<string>>(new Set());
  /** In-flight section adds, keyed by the trimmed name. The add form has
   *  no busy/disabled state and the input clears only after the settings
   *  write resolves, so a double tap re-ran the add: before a re-render
   *  both submits persisted (and toasted) the same list, and after the
   *  optimistic re-render the second tap hit the duplicate-name branch and
   *  cleared the input -- so a then-refused write rolled the section back
   *  with the retry text already gone. Keyed so adding a different
   *  section mid-flight is not swallowed; released in `finally` so a
   *  refused add can be retried. */
  const addingSectionRef = useRef<Set<string>>(new Set());
  /** Serialises the whole-array `restaurant.table_sections` writes.
   *
   *  Add/rename/delete each persist the ENTIRE section list, computed from
   *  the live mirror at mutation time, and nothing stopped two mutations
   *  being in flight at once (the keyed guards above deliberately allow a
   *  different section mid-flight). Unserialised, whichever write landed
   *  LAST at the backend won regardless of order: add Patio (slow), then
   *  Teras (fast), and Patio's earlier snapshot overwrote Teras's — Teras
   *  stayed on screen, toasted as added, and vanished on reload. The same
   *  shape resurrects a deleted section when a rename's earlier snapshot
   *  lands after the delete's. Chaining the writes makes them land in
   *  mutation order, and every snapshot already includes every earlier
   *  mutation (each is computed from the live mirror), so the last write
   *  to land is the newest list. The token and snapshot are captured at
   *  enqueue time, so a queued write still belongs to the session that
   *  made the mutation even if the operator switches store meanwhile.
   *  A refused write does not poison the chain: the stored tail swallows
   *  the rejection (the awaiting handler still sees it), so later writes
   *  proceed. When a later snapshot was queued behind a refused write it
   *  still names the rolled-back section, so the add/rename/delete
   *  rollbacks enqueue a corrective write in that case — and only that
   *  case, which
   *  `sectionListWriteSeqRef` lets them tell: a handler captures
   *  `seq + 1` before persisting, and a higher seq at refusal time means
   *  a later write is queued behind it. With nothing queued behind, the
   *  refused write changed nothing in the setting and no corrective
   *  write is owed. An idle chain issues immediately, as the handlers
   *  did before serialisation. */
  const sectionListWriteChainRef = useRef<Promise<void> | null>(null);
  const sectionListWriteSeqRef = useRef(0);
  const persistSectionList = useCallback(
    (token: string, updated: string[]): Promise<void> => {
      sectionListWriteSeqRef.current += 1;
      const write = () =>
        setSettingScoped(token, 'restaurant.table_sections', JSON.stringify(updated));
      const chain = sectionListWriteChainRef.current;
      const run = chain ? chain.then(write) : write();
      const tail = run.catch(() => undefined);
      sectionListWriteChainRef.current = tail;
      void tail.then(() => {
        if (sectionListWriteChainRef.current === tail) {
          sectionListWriteChainRef.current = null;
        }
      });
      return run;
    },
    [],
  );
  const [arrangeMode, setArrangeMode] = useState(false);
  const [draggingTableId, setDraggingTableId] = useState<string | null>(null);
  const [showManageSections, setShowManageSections] = useState(false);
  const [newSectionInput, setNewSectionInput] = useState('');
  const [editingSectionName, setEditingSectionName] = useState<string | null>(null);
  const [editSectionInput, setEditSectionInput] = useState('');
  const [arrangeSelectedTableId, setArrangeSelectedTableId] = useState<string | null>(null);
  const [resizingTableId, setResizingTableId] = useState<string | null>(null);
  const resizeStartPos = useRef<{
    pointerX: number;
    pointerY: number;
    startW: number;
    startH: number;
  } | null>(null);
  const resizeOriginDim = useRef<{ width: number; height: number } | null>(null);
  const floorplanRef = useRef<HTMLDivElement | null>(null);
  const dragStartPos = useRef<{
    pointerX: number;
    pointerY: number;
    tableX: number;
    tableY: number;
  } | null>(null);
  /**
   * The dragged table's position BEFORE the drag began.
   *
   * The drag writes optimistically (inside `handlePointerMoveTable`) and persists only at
   * pointer-up. If that write is refused the toast fires in the handler's `catch` — the
   * `addToast` with a `type: 'error'`, not the success toast beside it — but the table stayed
   * VISUALLY at the dropped position, because nothing put it back — and `tablesRef`
   * (declared beside `dragOriginPos`, read in the drag-apply handler) still holds the
   * refused coordinates, so a retry re-sent the
   * payload that was just rejected. The floor plan then disagrees with the server.
   */
  const dragOriginPos = useRef<{ pos_x: number; pos_y: number } | null>(null);
  const tablesRef = useRef<Table[]>([]);
  tablesRef.current = tables;
  const [printingBill, setPrintingBill] = useState(false);
  /** Synchronous mirror of `printingBill` -- see the re-entry guard on
   *  Print Bill. State only disables the button once React re-renders, so a
   *  double tap dispatched before that render queues a duplicate check. */
  const printingBillRef = useRef(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [refreshKey, setRefreshKey] = useState(0);
  // TBL-03: the table currently persisting a mutation; guards duplicate clicks.
  const [pendingId, setPendingId] = useState<string | null>(null);
  // Ref mirror of pendingId so the guard is immune to stale closures: two
  // rapid clicks in the same tick must not both pass the check.
  const pendingRef = useRef<string | null>(null);
  // TBL-03: localized error surfaced inside the open detail panel.
  const [actionError, setActionError] = useState<string | null>(null);
  const [showReleaseConfirm, setShowReleaseConfirm] = useState(false);
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
  const [tableModal, setTableModal] = useState<TableModalState | null>(null);
  const [tableModalSaving, setTableModalSaving] = useState(false);
  const [tableModalError, setTableModalError] = useState<string | null>(null);
  // Request-generation guard (TBL-02): a stale response from an earlier
  // section/token/refresh can never overwrite a fresher result.
  const loadSeqRef = useRef(0);
  // TBL-06: dialog panel + the trigger that opened it (for focus restoration).
  const detailRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLElement | null>(null);

  // Match table with active open bill/tab
  const getTableBill = useCallback(
    (tableName: string): HeldCartRow | undefined => {
      return openBills.find((b) => matchesTableBill(b, tableName));
    },
    [openBills],
  );

  // Match table with active reservation details
  const getTableReservation = useCallback(
    (tableName: string): ReservationDetails | null => {
      const bill = getTableBill(tableName);
      if (!bill) return null;
      if (bill.label.includes('Res:') || bill.label.toLowerCase().includes('reservation')) {
        const guest = bill.customer_name || bill.label.split('Res:')[1]?.trim() || 'Guest';
        const timeMatch = bill.label.match(/\((\d{1,2}:\d{2})\)/);
        const partyMatch = bill.label.match(/\[(\d+)p\]/);
        return {
          guestName: guest.split('(')[0]?.split('[')[0]?.trim() || guest,
          phone: undefined,
          partySize: partyMatch ? parseInt(partyMatch[1]!, 10) : undefined,
          time: timeMatch ? timeMatch[1] : undefined,
          notes: undefined,
        };
      }
      return null;
    },
    [getTableBill],
  );

  const [selectedReservation, setSelectedReservation] = useState<ReservationDetails | null>(null);

  useEffect(() => {
    if (!selected || selected.status !== 'reserved' || !sessionToken) {
      setSelectedReservation(null);
      return;
    }
    const bill = getTableBill(selected.name);
    if (!bill) {
      setSelectedReservation(null);
      return;
    }
    const initial = getTableReservation(selected.name);
    setSelectedReservation(initial);
    let cancelled = false;
    const resPromise = getHeldCartScoped(sessionToken, bill.id);
    if (resPromise && typeof resPromise.then === 'function') {
      resPromise
        .then((full) => {
          if (cancelled || !full || !full.cart_data) return;
          try {
            setSelectedReservation(mergeReservationDetails(JSON.parse(full.cart_data), initial));
          } catch {
            // keep initial
          }
        })
        .catch(() => {
          // keep initial
        });
    }
    return () => {
      cancelled = true;
    };
  }, [selected, sessionToken, getTableBill, getTableReservation]);

  // Match table with active joined table(s) if merged
  const getTableJoined = useCallback(
    (tableName: string): string | null => {
      const bill = getTableBill(tableName);
      if (!bill) return null;
      const str = (bill.customer_name || '') + ' ' + (bill.label || '');
      const match = str.match(/\[\+T([^\]]+)\]/);
      return match ? match[1] ?? null : null;
    },
    [getTableBill],
  );

  // TBL-07: localized label for a raw status value, with unknown fallback.
  const statusLabel = useCallback(
    (status: string) => l10n.getString(STATUS_LABEL_IDS[status] ?? 'tables-status-unknown'),
    [l10n],
  );

  // Sequence guard for the sections load, same shape as loadSeqRef (TBL-02):
  // loadSections re-runs on every session-token change, so a store/cashier
  // switch starts a second load while the first is in flight, and a slower
  // earlier answer landing last would resurrect the previous session
  // sections -- whose chips filter the new session tables, and which
  // handleAddSection would then persist into the new session
  // restaurant.table_sections setting. The catch arm is guarded too: a
  // superseded failure must not collapse a good list to [Main].
  const sectionsSeqRef = useRef(0);

  // TBL-09: sections are stable metadata loaded independently of the table
  // page, so selecting a section never makes the other filters disappear and
  // empty sections stay representable. Non-fatal — the floor plan still works
  // if section loading fails.
  const loadSections = useCallback(async () => {
    if (!sessionToken) return;
    const seq = ++sectionsSeqRef.current;
    try {
      const [data, customRaw] = await Promise.all([
        listSectionsScoped(sessionToken).catch(() => []),
        getSettingScoped(sessionToken, 'restaurant.table_sections').catch(() => null),
      ]);
      const dbSections = asArray<string>(data);
      let customSections: string[] = [];
      if (customRaw) {
        try {
          const parsed = JSON.parse(customRaw);
          if (Array.isArray(parsed)) {
            // Trim, do not just judge blankness: every writer stores the
            // trimmed name, so a padded entry kept verbatim is a duplicate
            // chip matching no table row, and the add-section duplicate
            // guard (comparing trimmed input) would let it be added again.
            customSections = parsed
              .filter((s): s is string => typeof s === 'string')
              .map((s) => s.trim())
              .filter((s) => s.length > 0);
          }
        } catch {
          // ignore invalid json in custom sections
        }
      }
      if (seq !== sectionsSeqRef.current) return;
      const combined = Array.from(new Set(['Main', ...customSections, ...dbSections]));
      setSections(combined);
    } catch {
      if (seq === sectionsSeqRef.current) setSections(['Main']);
    }
  }, [sessionToken]);

  useEffect(() => {
    void loadSections();
  }, [loadSections]);

  useEffect(() => {
    if (!sessionToken) return;
    let cancelled = false;
    void getSettingScoped(sessionToken, 'restaurant.print_bill_action')
      .then((raw) => { if (!cancelled) setPrintBillEnabled(raw === null ? null : raw === 'true'); })
      .catch(() => { if (!cancelled) setPrintBillEnabled(null); });
    void getSettingScoped(sessionToken, 'restaurant.table_transfer')
      .then((raw) => { if (!cancelled) setTableTransferEnabled(raw === null ? null : raw === 'true'); })
      .catch(() => { if (!cancelled) setTableTransferEnabled(null); });
    return () => { cancelled = true; };
  }, [sessionToken]);

  // TBL-02: durable loading/error/retry with a seq guard. Known-good tables
  // are preserved during a refresh (the floor plan stays visible); failures
  // surface a localized error and a retry path.
  const loadTables = useCallback(async () => {
    const seq = ++loadSeqRef.current;
    setLoading(true);
    setError(null);
    try {
      // The bills read reports its own failure rather than resolving to `[]`:
      // an empty list is a CLAIM (every table is free), and a failed read is
      // not entitled to make it. `null` keeps the load itself succeeding so the
      // floor plan still renders — see `billsUnknown` above.
      let billsFailed = false;
      const [tableData, billData] = await Promise.all([
        listTablesScoped(sessionToken, section ?? undefined),
        listOpenBillsScoped(sessionToken).catch(() => {
          billsFailed = true;
          return [] as HeldCartRow[];
        }),
      ]);
      if (seq !== loadSeqRef.current) return;
      setBillsUnknown(billsFailed);
      // asArray: see utils/ipc-payload — the render maps/finds these.
      const loadedTables = asArray<typeof tableData[number]>(tableData);
      setTables(loadedTables);
      if (section === null) {
        setTablePool(loadedTables);
      }
      setOpenBills(asArray<typeof billData[number]>(billData));
    } catch (err) {
      if (seq !== loadSeqRef.current) return;
      setError(l10nErrorMessage(err, l10n, 'app-error-generic'));
    } finally {
      if (seq === loadSeqRef.current) setLoading(false);
    }
  }, [sessionToken, section, l10n]);

  useEffect(() => {
    if (!sessionToken) return;
    void loadTables();
  }, [loadTables, sessionToken, refreshKey]);

  // Real-time floor plan synchronization via Tauri events (emitted locally or received via LAN forwarder)
  useEffect(() => {
    let unlistenStatus: (() => void) | undefined;
    let unlistenDeleted: (() => void) | undefined;
    let unlistenTabs: (() => void) | undefined;
    let cancelled = false;

    listen('tabs:changed', () => {
      void loadTables();
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenTabs = fn;
      })
      .catch(() => {});

    listen<Table>('tables:status-changed', (event) => {
      const updated = event.payload;
      if (updated && updated.id) {
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected((curr) => (curr && curr.id === updated.id ? updated : curr));
      }
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenStatus = fn;
      })
      .catch(() => {});

    listen<{ id: string }>('tables:deleted', (event) => {
      const { id } = event.payload;
      if (id) {
        setTables((prev) => prev.filter((t) => t.id !== id));
        setTablePool((prev) => prev.filter((t) => t.id !== id));
        setSelected((curr) => (curr && curr.id === id ? null : curr));
      }
    })
      .then((fn) => {
        if (cancelled) fn();
        else unlistenDeleted = fn;
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      unlistenStatus?.();
      unlistenDeleted?.();
      unlistenTabs?.();
    };
    // ⚠️ MUST depend on loadTables. This array was `[]`, so the tabs:changed
    // handler below kept the mount-time `loadTables` — and with it that render's
    // `sessionToken` and `section`. A cashier who switched store and then had any
    // other terminal save a tab got the PREVIOUS store's floor plan written over
    // the one on screen, silently, on the screen they seat people from. The sibling
    // section effect below already lists its loader for exactly this reason; this
    // one was the outlier. Same for `section`: the reload used the section it
    // mounted with.
    //
    // Re-subscribing is the point, not a cost: the listeners are cheap, and the
    // cleanup above unregisters the previous generation before the next registers.
  }, [loadTables]);

  const retry = useCallback(() => setRefreshKey((k) => k + 1), []);

  // TBL-06: opening the dialog remembers the trigger so focus can be restored
  // on close. The shared useFocusTrap provides initial focus, Tab trapping,
  // Escape-to-close, and body scroll lock.
  const openDetail = useCallback((t: Table) => {
    triggerRef.current = document.activeElement as HTMLElement | null;
    setActionError(null);
    setShowReleaseConfirm(false);
    setShowDeleteConfirm(false);
    setSelected(t);
  }, []);

  const closeDetail = useCallback(() => {
    setSelected(null);
    setActionError(null);
    setShowReleaseConfirm(false);
    setShowDeleteConfirm(false);
    triggerRef.current?.focus();
  }, []);

  // Escape closes the panel, not the floor plan.
  //
  // It did NOT, until 2026-10-18: the key closed the panel AND the whole table view
  // behind it, losing the floor plan (measured 12 tiles -> 0). The cause was NOT this
  // trap — it was `PosScreen`'s Escape cascade running first and closing the sub-screen
  // the panel lives in. `PosScreen` now stands down when a modal is open
  // (`isAnyAriaModalOpen()`), which is the fix; pinned by
  // `e2e/restaurant-tables-toolbar.spec.ts` ('Escape closes the detail panel WITHOUT
  // taking the floor plan with it').
  //
  // Do NOT try to fix this from here by calling `stopPropagation()`: both listeners sit
  // on `document`, and propagation control does not reach a sibling listener on the SAME
  // node. That mistake was made and measured in round 189.
  useFocusTrap(detailRef, selected !== null, closeDetail);

  const openAddTableModal = useCallback(() => {
    setTableModal({
      name: '',
      capacity: 4,
      section: section || (sections[0] ?? 'Main'),
      shape: 'circle',
    });
    setTableModalError(null);
  }, [section, sections]);

  const openEditTableModal = useCallback((t: Table) => {
    setTableModal({
      id: t.id,
      name: t.name,
      capacity: t.capacity,
      section: t.section || 'Main',
      shape: t.shape || 'circle',
    });
    setTableModalError(null);
  }, []);

  // Re-entry guard that actually works. The handler below already carried
  // `if (tableModalSaving) return`, but `tableModalSaving` is React STATE: it holds the
  // value from the render that created this closure, so on the second dispatch of one
  // double tap it is still `false` and the guard passes. MEASURED in round 173 — the old
  // check let both submits through in a single act() batch.
  //
  // The cost is a real duplicate: `create_table` (kasirmu-core/src/db/tables.rs:130) is a
  // plain INSERT minting a fresh UUID, and `tables.name` carries no UNIQUE
  // (`20260813_init.sql:863`), so two tables with the same name both survive and both get
  // a floor-plan slot. The button being disabled does not cover it either: this handler is
  // the form's `onSubmit`, so Enter in the name field submits without consulting the button.
  const savePendingRef = useRef(false);

  const handleSaveTableModal = useCallback(async (e: React.FormEvent) => {
    e.preventDefault();
    if (savePendingRef.current) return;
    if (!sessionToken) {
      // Reported, not dropped: the operator presses Save and nothing happens.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!tableModal || !tableModal.name.trim()) return;
    // Taken AFTER the validation returns above, which never reach the `finally` that
    // clears it — the ordering trap recorded in docs/operations/agent-gates.md.
    savePendingRef.current = true;
    setTableModalSaving(true);
    setTableModalError(null);
    try {
      const fields: TableModalFields = {
        name: tableModal.name.trim(),
        section: tableModal.section.trim() || 'Main',
        capacity: Number(tableModal.capacity) || 4,
        shape: tableModal.shape || 'circle',
      };
      const trimmedSection = fields.section;

      if (tableModal.id) {
        const existing = tables.find((t) => t.id === tableModal.id);
        if (!existing) {
          // Deleted on another terminal while this form was open: the plan
          // has already dropped the table, so there is nothing to update.
          // Report it inside the form (keeping the typed values) instead of
          // returning silently, which left Save looking broken on retry.
          setTableModalError(l10n.getString('tables-action-error'));
          return;
        }
        const updated = await updateTableScoped(sessionToken, editedTableDraft(existing, fields));
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected((curr) => (curr && curr.id === updated.id ? updated : curr));
      } else {
        const created = await createTableScoped(sessionToken, newTableDraft(fields, tables.length));
        setTables((prev) => [...prev, created]);
        setTablePool((prev) => [...prev, created]);
      }

      if (trimmedSection && !sections.includes(trimmedSection)) {
        setSections((prev) => [...prev, trimmedSection]);
      }
      setTableModal(null);
    } catch (err) {
      setTableModalError(l10nErrorMessage(err, l10n, 'tables-action-error'));
    } finally {
      savePendingRef.current = false;
      setTableModalSaving(false);
    }
  }, [tableModal, sessionToken, tables, sections, l10n, addToast]);

  const handleDeleteTable = useCallback(async (tableId: string) => {
    if (!sessionToken) {
      // Reported, not dropped. See handleSaveTableModal above.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (pendingRef.current) return;
    pendingRef.current = tableId;
    setPendingId(tableId);
    try {
      await deleteTableScoped(sessionToken, tableId);
      setTables((prev) => prev.filter((t) => t.id !== tableId));
      setTablePool((prev) => prev.filter((t) => t.id !== tableId));
      setSelected(null);
      setShowDeleteConfirm(false);
    } catch (err) {
      setActionError(l10nErrorMessage(err, l10n, 'tables-action-error'));
    } finally {
      pendingRef.current = null;
      setPendingId(null);
    }
  }, [sessionToken, l10n, addToast]);

  // TBL-03: async, pending-guarded, error-aware status mutation. The affected
  // table is disabled while persisting; the panel stays open with a localized
  // error on failure instead of silently closing. TBL-01: `available` uses the
  // reservation hold model (occupancy requires an order assignment, which this
  // floor-plan view does not perform — a bare "occupy" is rejected server-side).
  const statusAction = useCallback(
    async (table: Table) => {
      if (pendingRef.current) return; // duplicate-click guard (ref, not state)
      pendingRef.current = table.id;
      setPendingId(table.id);
      setActionError(null);
      try {
        let updated: Table;
        if (table.status === 'available') {
          updated = await updateTableStatusScoped(sessionToken, table.id, 'reserved');
        } else if (table.status === 'occupied') {
          updated = await releaseTableScoped(sessionToken, table.id);
        } else {
          updated = await updateTableStatusScoped(sessionToken, table.id, 'available');
        }
        setSelected(updated);
        // Patch the floor plan in place so the new status shows immediately.
        // Deliberately NOT a full reload: a reload would close over this
        // render's `section`, so a section change that lands while the
        // mutation is in flight could be clobbered by the stale reload (the
        // exact TBL-02 stale-data class). Patching is also cheaper — the
        // mutation never changes `section`, so the table stays in the right
        // filtered list.
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
      } catch (err) {
        setActionError(l10nErrorMessage(err, l10n, 'app-error-generic'));
      } finally {
        pendingRef.current = null;
        setPendingId(null);
      }
    },
    [sessionToken, l10n],
  );

  // ⚠️ THE FLOOR PLAN HONOURS THE SECTION FILTER HERE, and until round 244 it did not.
  //
  // The chips computed their counts from `activeTableList`, while the grid rendered the
  // UNFILTERED `tables` (that render site has since moved; it was line 1045 when this fix
  // landed). Measured 2026-10-15: the seeded plan showed `Indoor 5/6` and the grid still
  // drew all 12 tiles.
  // ⚠️ The count/render pair is named here, not numbered: `activeTableList` for the chips,
  // `visibleTables` for the grid. Naming the two arrays states the invariant (they must
  // agree) in a form an insertion cannot break.
  // (The previous wording cited four line numbers; every one of them now points at
  // something else — the seated payload literal, a blank line, and two prose lines. They
  // are deliberately NOT reprinted here: a number written in this comment becomes a live
  // claim the moment it lands, which is the defect this paragraph replaces.)
  //
  // Two further consequences the raw list hid: `showEmpty` keyed on `tables.length`, so the
  // "no tables in this section" branch was unreachable while any table existed, and a section
  // whose every table was deleted would have shown the wrong empty message.
  const visibleTables = visibleTablesOf(tables, section);
  const showEmpty = !loading && !error && visibleTables.length === 0;
  const activeTableList = tablePool.length > 0 ? tablePool : tables;
  const allTotal = activeTableList.length;
  const allOccupied = activeTableList.filter((t) => t.status === 'occupied').length;

  const getSectionCounts = useCallback(
    (secName: string) => {
      const inSection = activeTableList.filter((t) => (t.section || 'Main') === secName);
      return {
        total: inSection.length,
        occupied: inSection.filter((t) => t.status === 'occupied').length,
      };
    },
    [activeTableList],
  );

  const handlePrintBillForTable = useCallback(async (t: Table) => {
    const activeBill = getTableBill(t.name);
    if (!activeBill || !sessionToken) return;
    // Re-entry latch, taken AFTER the refusal above so an ordinary tap
    // still reaches it, and released in `finally` so a failed print can be
    // retried deliberately. The disabled button is not the guard: it only
    // takes effect on the re-render `setPrintingBill(true)` schedules, and
    // a second dispatch before that render still runs this handler.
    if (printingBillRef.current) return;
    printingBillRef.current = true;
    setPrintingBill(true);
    try {
      await printTableBill({
        table: t,
        sessionToken,
        activeBill,
        storeCurrency,
        storeTz,
        numLocale,
        l10n,
        addToast,
      });
    } finally {
      printingBillRef.current = false;
      setPrintingBill(false);
    }
    // The printed date line reads the store offset and the operator locale.
  }, [getTableBill, sessionToken, addToast, l10n, storeCurrency, storeTz, numLocale]);

  const handleOpenMoveTable = useCallback((t: Table) => {
    const available = activeTableList.filter(
      (tbl) => tbl.id !== t.id && tbl.status === 'available',
    );
    setSelectedDestTableId(available[0]?.id ?? '');
    setMoveTableModal(t);
  }, [activeTableList]);

  const handleConfirmMoveTable = useCallback(async () => {
    if (!sessionToken) {
      // Reported, not dropped: the Move dialog would otherwise sit there mute.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!moveTableModal || !selectedDestTableId) return;
    const destTable = activeTableList.find((t) => t.id === selectedDestTableId);
    if (!destTable) return;
    const activeBill = getTableBill(moveTableModal.name);
    if (!activeBill) return;

    // Re-entry guard, taken AFTER every refusal above so an ordinary tap still reaches it.
    // THIS IS THE MOST EXPENSIVE REPLAY ON THE SCREEN: the move is create-first,
    // delete-second, so a second run holds a SECOND copy of the bill under the
    // destination name and then deletes the original -- leaving duplicate open bills on
    // the floor plan, which is exactly the trade the create-first order documents.
    if (movingTableRef.current) return;
    movingTableRef.current = true;
    setMovingTable(true);
    try {
      const full = await getHeldCartScoped(sessionToken, activeBill.id);
      if (!full) throw new Error('Held cart not found');
      if (!parseHeldCartRecord(full.cart_data)) {
        // Refuse before any write: holding a replacement built from an
        // unreadable record and deleting the original loses the lines.
        addToast({ message: l10n.getString('tables-toast-tab-unreadable'), type: 'error' });
        return;
      }

      // CREATE FIRST, DELETE SECOND — the order is the whole fix.
      //
      // This read DELETE-then-HOLD, and the delete is what loses the bill: if the
      // hold then rejected (locked DB, dropped connection, lapsed session), the catch
      // below toasted "move failed" while the merchant's only copy of that open bill
      // was already gone. There is no undo for a held cart, so this is unrecoverable.
      //
      // `usePosHeldCarts` already resolved the same two-write problem in the safe
      // direction for the same data (see its "does NOT report a tab as updated when
      // deleting the previous record FAILS" case), so this matches the established
      // shape rather than inventing one. A duplicate open bill on a failed move is a
      // recoverable mess the operator can resolve by hand; a deleted one is not.
      await holdCartScoped(sessionToken, movedBillHold(full, destTable, storeCurrency));

      // Only now is it safe to remove the old record: the bill exists under the new
      // table, so a failure here leaves two rows rather than none.
      await deleteHeldCartScoped(sessionToken, activeBill.id);

      await releaseTableScoped(sessionToken, moveTableModal.id);
      await occupyOrAvailable(sessionToken, destTable.id);
      await loadTables();

      addToast({
        message: l10n.getString('tables-toast-moved', { from: moveTableModal.name, to: destTable.name }),
        type: 'success',
      });
      setMoveTableModal(null);
      closeDetail();
    } catch (err) {
      // A partial failure is the WORST state to leave the dialog open in.
      //
      // The writes are sequential (hold → delete → release → status), so this catch
      // can fire AFTER the destination bill already exists: the hold succeeded and
      // only the delete/release/status step failed. `loadTables()` sat on the success
      // path only, so the floor plan kept rendering the PRE-move state — the
      // operator was told "move failed" while looking at a plan that no longer
      // described the data, with the dialog still open over it. Retrying against that
      // stale plan is what turns one duplicate bill into two.
      //
      // Refreshing makes the plan tell the truth even here, and closing the dialog
      // stops a second attempt being issued from a view the backend has moved on from.
      // The duplicate itself is the documented, hand-resolvable trade of the
      // create-first order — this is about not hiding it.
      try {
        await loadTables();
      } catch {
        // The refresh is best-effort; the toast below already reports the failure.
      }
      setMoveTableModal(null);
      closeDetail();
      addToast({
        message: l10nErrorMessage(err, l10n, 'tables-toast-move-failed'),
        type: 'error',
      });
    } finally {
      movingTableRef.current = false;
      setMovingTable(false);
    }
  }, [moveTableModal, selectedDestTableId, sessionToken, activeTableList, getTableBill, loadTables, addToast, l10n, closeDetail, storeCurrency]);

  const handleOpenMergeTable = useCallback((t: Table) => {
    const candidates = activeTableList.filter(
      (tbl) => tbl.id !== t.id && Boolean(getTableBill(tbl.name)),
    );
    setSelectedMergeDestTableId(candidates[0]?.id ?? '');
    setMergeTableModal(t);
  }, [activeTableList, getTableBill]);

  const handleConfirmMergeTable = useCallback(async () => {
    if (!sessionToken) {
      // Reported, not dropped. See handleConfirmMoveTable above.
      addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
      return;
    }
    if (!mergeTableModal || !selectedMergeDestTableId) return;
    const destTable = activeTableList.find((t) => t.id === selectedMergeDestTableId);
    if (!destTable) return;
    const srcBill = getTableBill(mergeTableModal.name);
    const destBill = getTableBill(destTable.name);
    if (!srcBill || !destBill) return;

    // Re-entry guard, AFTER every refusal. Two runs read the same source bill, build the
    // merged cart twice and hold it twice; the delete of the source is then issued against
    // an id the first run already removed, so the second reports a failure over a merge
    // that landed.
    if (mergingTableRef.current) return;
    mergingTableRef.current = true;
    setMergingTable(true);
    try {
      const [srcFull, destFull] = await Promise.all([
        getHeldCartScoped(sessionToken, srcBill.id),
        getHeldCartScoped(sessionToken, destBill.id),
      ]);
      if (!srcFull || !destFull) throw new Error('Held carts not found');
      if (!parseHeldCartRecord(srcFull.cart_data) || !parseHeldCartRecord(destFull.cart_data)) {
        // Refuse before any write: merging from an unreadable record
        // drops that tab's lines and deletes both originals.
        addToast({ message: l10n.getString('tables-toast-tab-unreadable'), type: 'error' });
        return;
      }

      // PRICE FIRST, BEFORE ANY WRITE. A merge keeps only the DESTINATION tab's
      // percentage configuration (destParsed below), so two tabs that price
      // differently cannot become one honestly: the source's 10 % discount would
      // vanish, or a service charge it never ran would appear on its lines. There is
      // no field for two configurations, so refuse and name the setting — the source
      // tab stays untouched and the cashier can settle one side first. Placed before
      // the parse/write block so a refusal cannot leave a half-built payload behind.
      const priceConflict = mergePriceConflict(
        { currency: destFull.currency, cartData: destFull.cart_data },
        { currency: srcFull.currency, cartData: srcFull.cart_data },
        storeCurrency,
      );
      if (priceConflict) {
        addToast({
          message: l10n.getString(MERGE_PRICE_CONFLICT_IDS[priceConflict], {
            from: mergeTableModal.name,
            to: destTable.name,
          }),
          type: 'warning',
        });
        return;
      }

      // CREATE FIRST, DELETE SECOND — same fix as handleMoveTable above.
      //
      // Here it mattered MORE: the old order deleted BOTH bills before creating the
      // combined one, so a rejected hold lost two tables' open bills at once instead of
      // one. The combined cart has to exist before either source is removed.
      await holdCartScoped(
        sessionToken,
        mergedBillHold(srcFull, destFull, mergeTableModal, destTable, storeCurrency),
      );

      // The combined bill now exists, so removing the two sources is safe: a failure
      // here leaves duplicate rows an operator can resolve, not lost data.
      await Promise.all([
        deleteHeldCartScoped(sessionToken, srcBill.id),
        deleteHeldCartScoped(sessionToken, destBill.id),
      ]);

      await releaseTableScoped(sessionToken, mergeTableModal.id);
      await loadTables();

      addToast({
        message: l10n.getString('tables-toast-merged', { from: mergeTableModal.name, to: destTable.name }),
        type: 'success',
      });
      setMergeTableModal(null);
      closeDetail();
    } catch (err) {
      // Same partial-failure reasoning as handleConfirmMoveTable above: the combined
      // bill can already exist when this fires, so the plan must be re-read and the
      // dialog closed rather than left showing the pre-merge floor over changed data.
      try {
        await loadTables();
      } catch {
        // Best-effort; the toast below already reports the failure.
      }
      setMergeTableModal(null);
      closeDetail();
      addToast({
        message: l10nErrorMessage(err, l10n, 'tables-toast-merge-failed'),
        type: 'error',
      });
    } finally {
      mergingTableRef.current = false;
      setMergingTable(false);
    }
  }, [mergeTableModal, selectedMergeDestTableId, sessionToken, activeTableList, getTableBill, loadTables, addToast, l10n, closeDetail, storeCurrency]);


  const handleConfirmReservation = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      // RE-ENTRY GUARD. The Reserving button is `disabled` while `reservingTable`, but this
      // handler is also the reserve form's `onSubmit` — pressing Enter in the guest-name
      // field submits it directly and never consults the button. Without this, a double
      // submit ran `holdCartScoped` TWICE, leaving two open bills against one table.
      // (All three numbers this note carried had drifted onto unrelated statements:
      // a closing `</div>`, the modal backdrop, and a `parseInt` in another handler.)
      // Same shape and same reason as `handleSaveTableModal` above. The
      // guard is the ref, not the `reservingTable` state: state commits on
      // the next render, so a second submit in the same batch still reads
      // it false and both runs would write a reservation bill.
      if (reservingTableRef.current) return;
      if (!sessionToken) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      if (!reserveModal || !reserveModal.guestName.trim()) return;
      reservingTableRef.current = true;
      setReservingTable(true);
      try {
        const table = reserveModal.table;
        const guestName = reserveModal.guestName.trim();
        const phone = reserveModal.phone.trim();
        const partySize = reserveModal.partySize || table.capacity;
        const time = reserveModal.time.trim();
        const notes = reserveModal.notes.trim();

        const reservationPayload = {
          lines: [],
          customerName: guestName,
          phone,
          partySize,
          reservationTime: time,
          notes,
          isReservation: true,
          tableNumber: table.name,
        };

        const label = `${table.name} · Res: ${guestName}${time ? ` (${time})` : ''}${partySize ? ` [${partySize}p]` : ''}`;

        await holdCartScoped(sessionToken, {
          label,
          cart_data: JSON.stringify(reservationPayload),
          item_count: 0,
          total_minor: 0,
          currency: storeCurrency,
          bill_type: 'open_bill',
          customer_name: guestName,
        });

        const updated = await updateTableStatusScoped(sessionToken, table.id, 'reserved');
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected((curr) => (curr && curr.id === updated.id ? updated : curr));

        addToast({
          message: l10n.getString('tables-toast-reserved', { table: table.name, guest: guestName }),
          type: 'success',
        });
        setReserveModal(null);
        await loadTables();
      } catch (err) {
        // PARTIAL FAILURE — the reservation bill may already exist.
        //
        // `holdCartScoped` runs before `updateTableStatusScoped`, so this catch can fire
        // with the bill written and only the STATUS write failed. Everything that makes
        // the success visible sits below it: the table never enters the pool, the plan is
        // never re-read, and `setReserveModal(null)` never runs — so the form stays open
        // with the guest's name still in it. The operator reads that as "it did not save"
        // and presses Reserve again, and THAT is how the duplicate reservation bill the
        // re-entry guard above exists to prevent actually happens — through the failure
        // branch rather than a double submit.
        //
        // Re-reading and closing makes the screen describe what the backend holds, so a
        // retry is a deliberate act against a truthful plan rather than a blind repeat.
        try {
          await loadTables();
        } catch {
          // Best-effort; the toast below already reports the failure.
        }
        setReserveModal(null);
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        reservingTableRef.current = false;
        setReservingTable(false);
      }
    },
    [reserveModal, sessionToken, l10n, addToast, loadTables, storeCurrency],
  );

  const handleSeatReservedGuests = useCallback(
    async (table: Table) => {
      if (!sessionToken) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      // Re-entry guard (ref, not state — see handleSaveTableModal). This was
      // one of the three detail quick actions with no guard and no disabled
      // state: the panel closes only after the writes resolve, so a double
      // tap dispatched it again — a SECOND open bill for the seating actions.
      // Taken after the auth refusal above, which never reaches the finally.
      if (pendingRef.current) return;
      pendingRef.current = table.id;
      setPendingId(table.id);
      const reservationBill = openBills.find((b) => matchesTableBill(b, table.name));
      try {
        if (reservationBill) {
          const resPromise = getHeldCartScoped(sessionToken, reservationBill.id);
          // A FAILED read is not an empty reservation (RESERVATION-SEAT-READ-FAILS-OPEN-01).
          // This used to swallow the rejection into null, and null then meant "no
          // pre-order": the handler parked an EMPTY tab at total 0 and deleted the
          // reservation, so a party booked for 75.000 of pre-ordered food was seated
          // against nothing while the toast said they were seated. The move and merge
          // handlers above refuse on an unreadable record; this one must too, and it
          // must refuse BEFORE the first write. A RESOLVED null is the same refusal:
          // the contract is Promise<HeldCartFull | null> (bridge Result<Option<_>>),
          // so a reservation deleted/expired between the open-bills list and this
          // read resolves null rather than rejecting — and null used to fall through
          // to the empty-tab-at-total-0 seating below just like the swallowed
          // rejection did. The move/merge/print handlers already throw on !full.
          let reservationUnreadable = false;
          const resFull =
            resPromise && typeof resPromise.then === 'function'
              ? await resPromise.catch(() => {
                  reservationUnreadable = true;
                  return null;
                })
              : null;
          if (reservationUnreadable || !resFull) {
            addToast({
              message: l10n.getString('tables-toast-reservation-unreadable'),
              type: 'error',
            });
            // Refresh the plan for the same reason the catch below does: the operator
            // has just been told the screen could not read the reservation, and the
            // plan they are looking at may be stale in the same way.
            await loadTables();
            return;
          }
          if (!parseHeldCartRecord(resFull.cart_data)) {
            // The row read fine but its record is not readable -- the same
            // refusal as a failed read above, for the same reason: seating
            // blind parks an empty tab at the stored total and deletes the
            // reservation that carried the pre-order.
            addToast({
              message: l10n.getString('tables-toast-reservation-unreadable'),
              type: 'error',
            });
            await loadTables();
            return;
          }
          // CREATE FIRST, DELETE SECOND — the same fix as handleConfirmMoveTable and
          // handleConfirmMergeTable above, on the third handler in this file that
          // replaces a held cart.
          //
          // This ran DELETE first, so a rejected hold destroyed the reservation with
          // nothing to recreate it, while the catch toasted only "seat failed" — the
          // party ends up neither booked nor seated, and the operator has no signal.
          // Round 292 fixed the other two handlers and left this one; it was found by
          // reading every held-cart write in the file rather than trusting that list.
          await holdCartScoped(
            sessionToken,
            seatedBillHold(table, reservationBill, resFull, storeCurrency),
          );
          // The seated bill exists now, so removing the reservation cannot lose data.
          await deleteHeldCartScoped(sessionToken, reservationBill.id);
        }

        const updated = await occupyOrAvailable(sessionToken, table.id);
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected(null);

        addToast({
          message: l10n.getString('tables-toast-guests-seated', { table: table.name }),
          type: 'success',
        });

        if (onSelectTable) {
          onSelectTable(table.name);
        }
        await loadTables();
      } catch (err) {
        // PARTIAL FAILURE — see handleConfirmReservation above for the full reasoning.
        // Here the stakes are the same and the window is wider: the hold and the DELETE
        // of the reservation both precede `updateTableStatusScoped`, so this catch can fire
        // with the reservation already gone and the seated bill in its place while the
        // table still reads `reserved` on an unrefreshed plan. The party is then neither
        // booked nor visibly seated, and the operator has no way to see which.
        try {
          await loadTables();
        } catch {
          // Best-effort; the toast below already reports the failure.
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        pendingRef.current = null;
        setPendingId(null);
      }
    },
    [sessionToken, openBills, onSelectTable, l10n, addToast, loadTables, storeCurrency],
  );

  const handlePointerDownTable = useCallback((e: React.PointerEvent<HTMLButtonElement>, t: Table) => {
    if (!arrangeMode) return;
    e.preventDefault();
    e.stopPropagation();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    setArrangeSelectedTableId(t.id);
    setDraggingTableId(t.id);
    dragOriginPos.current = { pos_x: t.pos_x ?? 0, pos_y: t.pos_y ?? 0 };
    dragStartPos.current = {
      pointerX: e.clientX,
      pointerY: e.clientY,
      tableX: t.pos_x ?? 0,
      tableY: t.pos_y ?? 0,
    };
  }, [arrangeMode]);

  const handlePointerMoveTable = useCallback((e: React.PointerEvent<HTMLButtonElement>, t: Table) => {
    if (!arrangeMode || draggingTableId !== t.id || !dragStartPos.current || !floorplanRef.current) return;
    e.preventDefault();
    const rect = floorplanRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const deltaXPercent = ((e.clientX - dragStartPos.current.pointerX) / rect.width) * 100;
    const deltaYPercent = ((e.clientY - dragStartPos.current.pointerY) / rect.height) * 100;

    const rawX = dragStartPos.current.tableX + deltaXPercent;
    const rawY = dragStartPos.current.tableY + deltaYPercent;

    const w = Math.max(t.width ?? 8, 2);
    const h = Math.max(t.height ?? 8, 2);

    const snappedX = Math.max(0, Math.min(100 - w, Math.round(rawX / 5) * 5));
    const snappedY = Math.max(0, Math.min(100 - h, Math.round(rawY / 5) * 5));

    setTables((prev) =>
      prev.map((item) => (item.id === t.id ? { ...item, pos_x: snappedX, pos_y: snappedY } : item)),
    );
    setTablePool((prev) =>
      prev.map((item) => (item.id === t.id ? { ...item, pos_x: snappedX, pos_y: snappedY } : item)),
    );
  }, [arrangeMode, draggingTableId]);

  const handlePointerUpTable = useCallback(async (e: React.PointerEvent<HTMLButtonElement>, t: Table) => {
    if (!arrangeMode || draggingTableId !== t.id) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    setDraggingTableId(null);
    dragStartPos.current = null;

    const currentTable = tablesRef.current.find((item) => item.id === t.id);
    if (currentTable && sessionToken) {
      try {
        await updateTableScoped(sessionToken, currentTable);
      } catch (err) {
        // PUT THE TABLE BACK. The move was written optimistically on every pointermove
        // (`handlePointerMoveTable`) and only persisted here, so a refused write left the
        // table VISUALLY at the dropped position with the server holding the old one —
        // and `tablesRef` still carrying the refused coordinates, so a retry re-sent the payload
        // that was just rejected. Restoring both lists and the ref makes the floor plan
        // describe reality again and makes a retry send the ORIGINAL position.
        const origin = dragOriginPos.current;
        if (origin) {
          // Restore the position ONLY while the row still carries this
          // drag's geometry. A newer arrange edit that landed while the
          // drag write was in flight wrote the WHOLE row (dropped position
          // included) and the backend accepted it, so rolling back over it
          // would resurrect the pre-drag row over a landed edit and make
          // the plan disagree with the server -- the same guard
          // rollbackArrangeGeometry applies to inspector edits. Spreading
          // the CURRENT item also keeps any status/name change that
          // arrived meanwhile.
          const restore = (item: Table): Table =>
            item.id === currentTable.id &&
            item.pos_x === currentTable.pos_x &&
            item.pos_y === currentTable.pos_y &&
            item.shape === currentTable.shape &&
            item.width === currentTable.width &&
            item.height === currentTable.height
              ? { ...item, pos_x: origin.pos_x, pos_y: origin.pos_y }
              : item;
          setTables((prev) => prev.map(restore));
          setTablePool((prev) => prev.map(restore));
          tablesRef.current = tablesRef.current.map(restore);
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      }
    }
    dragOriginPos.current = null;
  }, [arrangeMode, draggingTableId, sessionToken, addToast, l10n]);

  const handlePointerDownResize = useCallback((e: React.PointerEvent, t: Table) => {
    e.preventDefault();
    e.stopPropagation();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    setResizingTableId(t.id);
    resizeOriginDim.current = { width: t.width ?? 8, height: t.height ?? 8 };
    resizeStartPos.current = {
      pointerX: e.clientX,
      pointerY: e.clientY,
      startW: t.width ?? 8,
      startH: t.height ?? 8,
    };
  }, []);

  const handlePointerMoveResize = useCallback((e: React.PointerEvent, t: Table) => {
    if (resizingTableId !== t.id || !resizeStartPos.current || !floorplanRef.current) return;
    e.preventDefault();
    const rect = floorplanRef.current.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return;

    const deltaXPercent = ((e.clientX - resizeStartPos.current.pointerX) / rect.width) * 100;
    const deltaYPercent = ((e.clientY - resizeStartPos.current.pointerY) / rect.height) * 100;

    let newW = Math.max(6, Math.min(40, Math.round((resizeStartPos.current.startW + deltaXPercent) / 2) * 2));
    let newH = Math.max(6, Math.min(40, Math.round((resizeStartPos.current.startH + deltaYPercent) / 2) * 2));

    if (t.shape === 'circle' || t.shape === 'square') {
      const maxDim = Math.max(newW, newH);
      newW = maxDim;
      newH = maxDim;
    }

    setTables((prev) =>
      prev.map((item) => (item.id === t.id ? { ...item, width: newW, height: newH } : item)),
    );
    setTablePool((prev) =>
      prev.map((item) => (item.id === t.id ? { ...item, width: newW, height: newH } : item)),
    );
  }, [resizingTableId]);

  const handlePointerUpResize = useCallback(async (e: React.PointerEvent, t: Table) => {
    if (resizingTableId !== t.id) return;
    try {
      e.currentTarget.releasePointerCapture(e.pointerId);
    } catch {
      // ignore
    }
    setResizingTableId(null);
    resizeStartPos.current = null;

    const currentTable = tablesRef.current.find((item) => item.id === t.id);
    if (currentTable && sessionToken) {
      try {
        await updateTableScoped(sessionToken, currentTable);
      } catch (err) {
        const origin = resizeOriginDim.current;
        if (origin) {
          // Same guard as the drag rollback above: restore the size only
          // while the row still carries this resize's geometry, so a
          // newer landed edit is never rolled back over.
          const restore = (item: Table): Table =>
            item.id === currentTable.id &&
            item.pos_x === currentTable.pos_x &&
            item.pos_y === currentTable.pos_y &&
            item.shape === currentTable.shape &&
            item.width === currentTable.width &&
            item.height === currentTable.height
              ? { ...item, width: origin.width, height: origin.height }
              : item;
          setTables((prev) => prev.map(restore));
          setTablePool((prev) => prev.map(restore));
          tablesRef.current = tablesRef.current.map(restore);
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      }
    }
    resizeOriginDim.current = null;
  }, [resizingTableId, sessionToken, addToast, l10n]);

  // TAKE A REFUSED INSPECTOR EDIT BACK. The shape/size steppers below write
  // optimistically, like the drag and resize gestures — but unlike those
  // (handlePointerUpTable / handlePointerUpResize) their catch only toasted,
  // so a refused write left the floor plan showing geometry the server never
  // accepted, and the next step built on the phantom (a refused 10->12 made
  // the retry send 14). Restore only the geometry fields, and only while the
  // row still carries THIS edit's values, so a newer edit that landed while
  // the refused write was in flight is not clobbered by the rollback.
  const rollbackArrangeGeometry = useCallback((before: Table, optimistic: Table) => {
    const restore = (item: Table): Table =>
      item.id === optimistic.id &&
      item.shape === optimistic.shape &&
      item.width === optimistic.width &&
      item.height === optimistic.height
        ? { ...item, shape: before.shape, width: before.width, height: before.height }
        : item;
    setTables((prev) => prev.map(restore));
    setTablePool((prev) => prev.map(restore));
    tablesRef.current = tablesRef.current.map(restore);
  }, []);

  const handleUpdateArrangeShape = useCallback(async (newShape: string) => {
    if (!sessionToken || !arrangeSelectedTableId) return;
    const currentTable = tablesRef.current.find((item) => item.id === arrangeSelectedTableId);
    if (!currentTable) return;
    let w = currentTable.width ?? 8;
    let h = currentTable.height ?? 8;
    if (newShape === 'rectangle') {
      w = Math.max(16, w);
      h = Math.min(12, h);
    } else if (newShape === 'booth') {
      w = Math.max(18, w);
      h = Math.max(14, h);
    } else if (newShape === 'circle' || newShape === 'square') {
      const size = Math.max(10, Math.min(18, Math.round((w + h) / 2)));
      w = size;
      h = size;
    }
    const updated: Table = { ...currentTable, shape: newShape, width: w, height: h };
    setTables((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    setTablePool((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    // Mirror synchronously (see handleAdjustArrangeSize): a second inspector
    // tap dispatched before the re-render reads tablesRef, not state.
    tablesRef.current = tablesRef.current.map((item) => (item.id === updated.id ? updated : item));
    try {
      await updateTableScoped(sessionToken, updated);
    } catch (err) {
      rollbackArrangeGeometry(currentTable, updated);
      addToast({ message: l10nErrorMessage(err, l10n, 'tables-action-error'), type: 'error' });
    }
  }, [sessionToken, arrangeSelectedTableId, addToast, l10n, rollbackArrangeGeometry]);

  const handleAdjustArrangeSize = useCallback(async (deltaW: number, deltaH: number) => {
    if (!sessionToken || !arrangeSelectedTableId) return;
    const currentTable = tablesRef.current.find((item) => item.id === arrangeSelectedTableId);
    if (!currentTable) return;
    let newW = Math.max(6, Math.min(40, (currentTable.width ?? 8) + deltaW));
    let newH = Math.max(6, Math.min(40, (currentTable.height ?? 8) + deltaH));
    if (currentTable.shape === 'circle' || currentTable.shape === 'square') {
      const s = Math.max(6, Math.min(40, (currentTable.width ?? 8) + (deltaW !== 0 ? deltaW : deltaH)));
      newW = s;
      newH = s;
    }
    const updated: Table = { ...currentTable, width: newW, height: newH };
    setTables((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    setTablePool((prev) => prev.map((item) => (item.id === updated.id ? updated : item)));
    // Mirror the optimistic step into tablesRef NOW, not on the re-render
    // that assigns it from state: the next tap reads its base width from
    // tablesRef, so two taps dispatched before that render both stepped
    // from the same stale row, sent the identical width twice, and one
    // step was silently lost. rollbackArrangeGeometry already restores
    // the ref the same way when a write is refused.
    tablesRef.current = tablesRef.current.map((item) => (item.id === updated.id ? updated : item));
    try {
      await updateTableScoped(sessionToken, updated);
    } catch (err) {
      rollbackArrangeGeometry(currentTable, updated);
      addToast({ message: l10nErrorMessage(err, l10n, 'tables-action-error'), type: 'error' });
    }
  }, [sessionToken, arrangeSelectedTableId, addToast, l10n, rollbackArrangeGeometry]);

  const handleQuickMarkCleaned = useCallback(
    async (table: Table) => {
      if (!sessionToken) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      // Re-entry guard (ref, not state — see handleSaveTableModal). This was
      // one of the three detail quick actions with no guard and no disabled
      // state: the panel closes only after the writes resolve, so a double
      // tap dispatched it again — a SECOND open bill for the seating actions.
      // Taken after the auth refusal above, which never reaches the finally.
      if (pendingRef.current) return;
      pendingRef.current = table.id;
      setPendingId(table.id);
      try {
        const updated = await updateTableStatusScoped(sessionToken, table.id, 'available');
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected(null);
        addToast({
          message: l10n.getString('tables-toast-cleaned', { table: table.name }),
          type: 'success',
        });
        await loadTables();
      } catch (err) {
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        pendingRef.current = null;
        setPendingId(null);
      }
    },
    [sessionToken, addToast, l10n, loadTables],
  );

  const handleQuickSeatWalkin = useCallback(
    async (table: Table, partySize: number) => {
      if (!sessionToken) {
        addToast({ message: requiredLocalized(l10n, 'pos-toast-auth-required'), type: 'warning' });
        return;
      }
      // Re-entry guard (ref, not state — see handleSaveTableModal). This was
      // one of the three detail quick actions with no guard and no disabled
      // state: the panel closes only after the writes resolve, so a double
      // tap dispatched it again — a SECOND open bill for the seating actions.
      // Taken after the auth refusal above, which never reaches the finally.
      if (pendingRef.current) return;
      pendingRef.current = table.id;
      setPendingId(table.id);
      try {
        const customerName = `Walk-in [${partySize}p]`;
        await holdCartScoped(sessionToken, {
          label: heldCartLabel(table.name, customerName) ?? `Table ${table.name}`,
          cart_data: JSON.stringify({ lines: [], customerName, tableNumber: table.name, partySize }),
          item_count: 0,
          total_minor: 0,
          currency: storeCurrency,
          bill_type: 'open_bill',
          customer_name: customerName,
        });

        let updated: Table = table;
        try {
          updated = await updateTableStatusScoped(sessionToken, table.id, 'occupied');
        } catch {
          // TBL-01 fallback: table remains 'available' with the open bill attached
          updated = table;
        }
        setTables((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setTablePool((prev) => prev.map((t) => (t.id === updated.id ? updated : t)));
        setSelected(null);

        addToast({
          message: l10n.getString('tables-toast-guests-seated', { table: table.name }),
          type: 'success',
        });

        if (onSelectTable) {
          onSelectTable(table.name);
        }
        await loadTables();
      } catch (err) {
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        pendingRef.current = null;
        setPendingId(null);
      }
    },
    [sessionToken, addToast, l10n, onSelectTable, loadTables, storeCurrency],
  );

  const handleAddSection = useCallback(
    async (e: React.FormEvent) => {
      e.preventDefault();
      const trimmed = newSectionInput.trim();
      if (!trimmed || !sessionToken) return;
      // Re-entry guard BEFORE the duplicate check: the optimistic entry
      // below makes an in-flight add look like a duplicate, and that
      // branch clears the input the operator retries with on a refusal.
      // See addingSectionRef.
      if (addingSectionRef.current.has(trimmed)) return;
      if (sectionsRef.current.includes(trimmed)) {
        setSection(trimmed);
        setNewSectionInput('');
        return;
      }
      addingSectionRef.current.add(trimmed);
      // From the live mirror, not the render closure, like rename/delete:
      // a section list change that landed after this render must not be
      // dropped from the persisted array.
      const updated = Array.from(new Set([...sectionsRef.current, trimmed]));
      setSections(updated);
      const writeSeq = sectionListWriteSeqRef.current + 1;
      try {
        await persistSectionList(sessionToken, updated);
        addToast({
          message: l10n.getString('tables-toast-section-added', { section: trimmed }),
          type: 'success',
        });
        setSection(trimmed);
        setNewSectionInput('');
      } catch (err) {
        // TAKE THE SECTION BACK OUT. It was added optimistically above, so a
        // refused write left a phantom section in local state — and the
        // retry the kept input text invites then hit the duplicate-name
        // branch, selecting the section WITHOUT ever persisting it. Filter
        // functionally rather than restoring the pre-await array, so a
        // section added while this write was in flight survives the rollback.
        setSections((prev) => prev.filter((s) => s !== trimmed));
        // A later mutation may already have queued a snapshot naming this
        // section; without a corrective write that snapshot lands after
        // the rollback and the refused section survives in the setting
        // while absent from the screen. Computed from the live mirror
        // minus the refused name (the functional rollback above may not
        // have rendered yet), queued behind everything already in flight.
        // Best-effort: the original refusal is the error reported below.
        if (sectionListWriteSeqRef.current > writeSeq) {
          await persistSectionList(
            sessionToken,
            sectionsRef.current.filter((s) => s !== trimmed),
          ).catch(() => undefined);
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        addingSectionRef.current.delete(trimmed);
      }
    },
    [newSectionInput, sessionToken, addToast, l10n, persistSectionList],
  );

  const handleRenameSection = useCallback(
    async (oldName: string, newName: string) => {
      const trimmed = newName.trim();
      // A name another section already carries is refused BEFORE any write,
      // and the edit stays open so the operator can pick a different name.
      // Without this, renaming Terrace to Main moved its tables into Main and
      // persisted ["Main", "Main"] -- a silent, irreversible section merge
      // from a dialog that only offered a rename. `handleAddSection` already
      // treats a duplicate as "that section exists"; rename must not be the
      // one path that creates the duplicate. Read the live mirror, not the
      // closure, for the same reason the replacement array below does.
      // `renameSectionRefusal` keeps that refusal distinct from the
      // nothing-to-rename refusal, which closes the edit instead.
      const refusal = renameSectionRefusal(trimmed, oldName, sessionToken, sectionsRef.current);
      if (refusal === 'close-edit') {
        setEditingSectionName(null);
        return;
      }
      if (refusal === 'keep-edit') return;
      // Re-entry guard, taken AFTER every refusal above so an ordinary tap
      // still reaches it; see renamingSectionRef.
      if (renamingSectionRef.current.has(oldName)) return;
      renamingSectionRef.current.add(oldName);
      // Only a refusal BEFORE the setting write lands earns the rollback in
      // the catch below: once it lands the rename is persisted, and a later
      // `loadTables` failure must not resurrect the old name locally.
      // `writeSeq` stays null until the optimistic list replacement, so a
      // refused table-row update rolls back no list (it was never touched,
      // edit still open) — but the rows that DID move before the refusal
      // are tracked in `movedTables` and moved back, whichever write was
      // refused. Without that, a refused rename split the section: rows in
      // the new name, persisted list still naming the old one, so on reload
      // the old section came back empty and its tables sat under no chip
      // unless the operator happened to retry the same rename.
      let persisted = false;
      let writeSeq: number | null = null;
      const movedTables: Table[] = [];
      try {
        await moveTablesToRenamedSection(
          sessionToken,
          visibleTablesOf(tables, oldName),
          trimmed,
          movedTables,
        );
        // ⚠️ READ FROM THE LIVE MIRROR, not from the render closure. The awaits
        // above (`updateTableScoped` per table) keep the screen live, and
        // `handleAddSection` can run inside that window — a separate control on
        // the same modal that nothing disables while a rename is in flight. `sections`
        // is the closure captured BEFORE those awaits, and `setSections(updated)`
        // REPLACES the array, so a section added during the rename was absent from it
        // and was DROPPED with no message. MEASURED: add 'Teras' mid-rename, release,
        // and 'Teras' is gone.
        //
        // Same shape as the round-201 `handleSendToKitchen` defect that
        // scripts/checks/check-state-closure-after-await.py exists to flag, and this line is
        // one of the two it reports.
        //
        // The setting write needs the resulting array, so the next list is computed
        // from `sectionsRef` and then stored: one value, no dependence on WHEN React
        // happens to run an updater. A functional updater is the wrong tool here —
        // its result is not readable on the same pass once the fiber has pending
        // lanes, and this handler queues state of its own (`setEditingSectionName`).
        const updated = renamedSectionList(sectionsRef.current, oldName, trimmed);
        setSections(updated);
        writeSeq = sectionListWriteSeqRef.current + 1;
        await persistSectionList(sessionToken, updated);
        persisted = true;
        if (section === oldName) setSection(trimmed);
        setEditingSectionName(null);
        await loadTables();
        addToast({
          message: l10n.getString('tables-toast-section-renamed', { section: trimmed }),
          type: 'success',
        });
      } catch (err) {
        if (!persisted && movedTables.length > 0) {
          // MOVE THE ROWS BACK. They were written to the new name before
          // whichever write was refused (a sibling row, or the section
          // list), so rolling back only the list would strand them in a
          // section the persisted list does not name. Best-effort behind
          // the reported refusal, like the corrective list write below:
          // a row whose move-back is also refused stays in the new name,
          // and the still-open edit's retry re-moves it either way.
          await Promise.allSettled(
            movedTables.map((t) =>
              updateTableScoped(sessionToken, { ...t, section: oldName }),
            ),
          );
        }
        if (writeSeq !== null && !persisted) {
          // PUT THE OLD NAME BACK. The list was replaced optimistically
          // above, so a refused write left the new name on screen with
          // nothing persisted — and no way to retry: the edit row is keyed
          // by the old name, so it vanished with it, and re-saving the
          // phantom name would hit the duplicate guard against the
          // optimistic entry itself. Rolling back restores the edit row
          // (still carrying the attempted name) and frees the retry.
          // Functional, like the add/delete rollbacks: a section added
          // while the write was in flight survives, and if the old name
          // was re-added meanwhile the refused name is dropped instead of
          // duplicating the old one. The selected-section filter needs no
          // rollback: it only moves to the new name after the write lands.
          setSections((prev) => {
            if (!prev.includes(trimmed)) return prev;
            if (prev.includes(oldName)) return prev.filter((s) => s !== trimmed);
            return prev.map((s) => (s === trimmed ? oldName : s));
          });
          // Same corrective write as handleAddSection/confirmDeleteSection:
          // a later snapshot queued before this refusal still names the
          // refused name, and landing last it would persist the rename the
          // backend just refused while the screen shows the old name.
          // Mirror the rollback above on the live list; best-effort behind
          // the reported refusal.
          if (sectionListWriteSeqRef.current > writeSeq) {
            const live = sectionsRef.current;
            const corrected = !live.includes(trimmed)
              ? live
              : live.includes(oldName)
                ? live.filter((s) => s !== trimmed)
                : live.map((s) => (s === trimmed ? oldName : s));
            await persistSectionList(sessionToken, corrected).catch(() => undefined);
          }
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      } finally {
        renamingSectionRef.current.delete(oldName);
      }
    },
    // `sections` is deliberately ABSENT: both handlers now read the live array
    // through the updater, never the render closure, so depending on it would only
    // re-create the callbacks (and re-arm the very staleness this guards against).
    [sessionToken, tables, section, loadTables, addToast, l10n, persistSectionList],
  );

  // CONSENT IS THE DESIGNED DIALOG, NOT AN OS ONE.
  //
  // This used to be `window.confirm()`, which the native-dialog guard flags for the
  // reason it states: an OS modal is off-design, unlocalized by the app's own bundles,
  // and BLOCKS the event loop. On a tablet mid-service that last property is the
  // operational one -- the whole till freezes behind the dialog.
  //
  // Split into a request and the work: `handleDeleteSection` records WHAT to delete and
  // opens the dialog; `confirmDeleteSection` runs the same body it always did once the
  // operator agrees. The work is unchanged, including the ref-carried result and the
  // state-closure reasoning it documents -- only the way consent is asked has moved.
  const [pendingSectionDelete, setPendingSectionDelete] = useState<string | null>(null);
  const [deletingSection, setDeletingSection] = useState(false);

  const confirmDeleteSection = useCallback(
    async (secName: string) => {
      if (!sessionToken || secName === 'Main') return;
      const tablesInSection = tables.filter((t) => (t.section || 'Main') === secName);
      // Rows that DID move before a refusal are tracked and moved back,
      // whichever write was refused — the same rollback
      // `handleRenameSection` performs. Without it a refused delete
      // restored the section chip while its tables stayed in Main: the
      // operator was told the delete failed, yet the section came back
      // empty on reload and abandoning the retry left the tables
      // permanently re-homed by a delete that never persisted.
      const movedTables: Table[] = [];
      const moveRowsBack = async () => {
        if (movedTables.length === 0) return;
        // Best-effort behind the reported refusal, like rename's: a row
        // whose move-back is also refused stays in Main, and the retry
        // the restored section offers re-moves it either way.
        await Promise.allSettled(
          movedTables.map((t) =>
            updateTableScoped(sessionToken, { ...t, section: secName }),
          ),
        );
      };
      if (tablesInSection.length > 0) {
        // allSettled, not all: `all` rejects on the first refusal while
        // sibling writes are still landing, so which rows moved would be
        // unknowable and the move-back could miss one.
        const results = await Promise.allSettled(
          tablesInSection.map((t) =>
            updateTableScoped(sessionToken, { ...t, section: 'Main' }),
          ),
        );
        for (const result of results) {
          if (result.status === 'fulfilled') movedTables.push(result.value);
        }
        const refused = results.find(
          (r): r is PromiseRejectedResult => r.status === 'rejected',
        );
        if (refused) {
          await moveRowsBack();
          addToast({
            message: l10nErrorMessage(refused.reason, l10n, 'tables-action-error'),
            type: 'error',
          });
          return;
        }
      }
      // ⚠️ COMPUTED FROM THE LIVE MIRROR — same rule and same reason as
      // `handleRenameSection` above. The `updateTableScoped` awaits above leave the
      // screen interactive, so a section added during them must survive this
      // replacement; `check-state-closure-after-await.py` reports this line as its
      // second candidate. And the deferral is CERTAIN here rather than hypothetical:
      // the consent dialog sets `pendingSectionDelete` and `deletingSection`
      // immediately before calling this handler, so the fiber has pending lanes and
      // a functional updater's result would still be unreadable. MEASURED
      // 2026-12-26: the functional form wrote `[]` and wiped every section.
      const removedIndex = sectionsRef.current.indexOf(secName);
      const updated = sectionsRef.current.filter((s) => s !== secName);
      setSections(updated);
      // Only a refused SETTING write earns the rollback below: once it
      // lands the deletion is persisted, and a later `loadTables` failure
      // must not resurrect the section locally.
      let persisted = false;
      const writeSeq = sectionListWriteSeqRef.current + 1;
      try {
        await persistSectionList(sessionToken, updated);
        persisted = true;
        if (section === secName) setSection(null);
        await loadTables();
        addToast({
          message: l10n.getString('tables-toast-section-deleted', { section: secName }),
          type: 'success',
        });
      } catch (err) {
        // PUT THE SECTION BACK. It was removed optimistically above, so a
        // refused write left it deleted only on this screen while this
        // handler never persisted the deletion: absent an intervening
        // section-list write it resurrects on reload, and with the row
        // gone there was no retry the toast could invite to make the
        // deletion converge. Its rows move back first (moveRowsBack
        // above), or the restored section returns empty with its tables
        // stranded in Main. Restore functionally at its old position
        // — and only if it is still absent — so a section added (or this
        // name re-added) while the write was in flight is not clobbered or
        // duplicated by the rollback. Same guard shape as the arrange
        // geometry rollback and `handleAddSection` above.
        if (!persisted) {
          await moveRowsBack();
          setSections((prev) => {
            if (prev.includes(secName)) return prev;
            const at = Math.min(Math.max(removedIndex, 0), prev.length);
            return [...prev.slice(0, at), secName, ...prev.slice(at)];
          });
          // Same corrective write as handleAddSection: a later snapshot
          // queued before this refusal omits the restored section, and
          // landing last it would delete the section from the setting
          // while it sits back on screen. Mirror the rollback above on
          // the live list; best-effort behind the reported refusal.
          if (sectionListWriteSeqRef.current > writeSeq) {
            const live = sectionsRef.current;
            const corrected = live.includes(secName)
              ? live
              : [
                  ...live.slice(0, Math.min(Math.max(removedIndex, 0), live.length)),
                  secName,
                  ...live.slice(Math.min(Math.max(removedIndex, 0), live.length)),
                ];
            await persistSectionList(sessionToken, corrected).catch(() => undefined);
          }
        }
        addToast({
          message: l10nErrorMessage(err, l10n, 'tables-action-error'),
          type: 'error',
        });
      }
    },
    // `sections` is deliberately ABSENT: both handlers now read the live array
    // through the updater, never the render closure, so depending on it would only
    // re-create the callbacks (and re-arm the very staleness this guards against).
    [sessionToken, tables, section, loadTables, addToast, l10n, persistSectionList],
  );

  // The REQUEST half. It asks; it does not delete. Kept as its own callback so every
  // existing caller (`onClick={() => void handleDeleteSection(name)}` at the section
  // chips) keeps working unchanged while the consent step is inserted ahead of the work.
  const handleDeleteSection = useCallback((secName: string) => {
    if (secName === 'Main') return;
    setPendingSectionDelete(secName);
  }, []);

  const [showLegend, setShowLegend] = useState(false);

  return (
    <div className="tables" role="region" aria-label={l10n.getString('tables-management-label')}>
      <TablesHeader l10n={l10n} onBack={onBack} hideTitle={hideTitle} showLegend={showLegend} setShowLegend={setShowLegend} arrangeMode={arrangeMode} setArrangeMode={setArrangeMode} openAddTableModal={openAddTableModal} />
      <SectionBar l10n={l10n} sections={sections} section={section} setSection={setSection} allTotal={allTotal} allOccupied={allOccupied} getSectionCounts={getSectionCounts} setShowManageSections={setShowManageSections} />
      {showLegend && <TablesLegend statusLabel={statusLabel} />}

      <TablesLoadErrors error={error} billsUnknown={billsUnknown} retry={retry} />

      <TablesFloorplan l10n={l10n} floorplanRef={floorplanRef} arrangeMode={arrangeMode} loading={loading} tables={tables} showEmpty={showEmpty} section={section} setSection={setSection} openAddTableModal={openAddTableModal} visibleTables={visibleTables} getTableBill={getTableBill} getTableReservation={getTableReservation} getTableJoined={getTableJoined} draggingTableId={draggingTableId} arrangeSelectedTableId={arrangeSelectedTableId} pendingId={pendingId} statusLabel={statusLabel} setArrangeSelectedTableId={setArrangeSelectedTableId} openDetail={openDetail} handlePointerDownTable={handlePointerDownTable} handlePointerMoveTable={handlePointerMoveTable} handlePointerUpTable={handlePointerUpTable} handlePointerDownResize={handlePointerDownResize} handlePointerMoveResize={handlePointerMoveResize} handlePointerUpResize={handlePointerUpResize} handleUpdateArrangeShape={handleUpdateArrangeShape} handleAdjustArrangeSize={handleAdjustArrangeSize} />

      <TablesOverlays l10n={l10n} selected={selected} detailRef={detailRef} statusLabel={statusLabel} getTableBill={getTableBill} getTableReservation={getTableReservation} selectedReservation={selectedReservation} getConflict={getConflict} forceTakeover={forceTakeover} addToast={addToast} actionError={actionError} showReleaseConfirm={showReleaseConfirm} setShowReleaseConfirm={setShowReleaseConfirm} showDeleteConfirm={showDeleteConfirm} setShowDeleteConfirm={setShowDeleteConfirm} pendingId={pendingId} statusAction={statusAction} handleDeleteTable={handleDeleteTable} onSelectTable={onSelectTable} closeDetail={closeDetail} handleSeatReservedGuests={handleSeatReservedGuests} setReserveModal={setReserveModal} handleQuickMarkCleaned={handleQuickMarkCleaned} handleQuickSeatWalkin={handleQuickSeatWalkin} printBillEnabled={printBillEnabled} printingBill={printingBill} handlePrintBillForTable={handlePrintBillForTable} tableTransferEnabled={tableTransferEnabled} handleOpenMoveTable={handleOpenMoveTable} handleOpenMergeTable={handleOpenMergeTable} openEditTableModal={openEditTableModal} showManageSections={showManageSections} sections={sections} tables={tables} newSectionInput={newSectionInput} setNewSectionInput={setNewSectionInput} editingSectionName={editingSectionName} setEditingSectionName={setEditingSectionName} editSectionInput={editSectionInput} setEditSectionInput={setEditSectionInput} setShowManageSections={setShowManageSections} handleAddSection={handleAddSection} handleRenameSection={handleRenameSection} handleDeleteSection={handleDeleteSection} tableModal={tableModal} setTableModal={setTableModal} tableModalError={tableModalError} tableModalSaving={tableModalSaving} handleSaveTableModal={handleSaveTableModal} moveTableModal={moveTableModal} setMoveTableModal={setMoveTableModal} activeTableList={activeTableList} selectedDestTableId={selectedDestTableId} setSelectedDestTableId={setSelectedDestTableId} movingTable={movingTable} handleConfirmMoveTable={handleConfirmMoveTable} mergeTableModal={mergeTableModal} setMergeTableModal={setMergeTableModal} selectedMergeDestTableId={selectedMergeDestTableId} setSelectedMergeDestTableId={setSelectedMergeDestTableId} mergingTable={mergingTable} handleConfirmMergeTable={handleConfirmMergeTable} reserveModal={reserveModal} reservingTable={reservingTable} handleConfirmReservation={handleConfirmReservation} pendingSectionDelete={pendingSectionDelete} setPendingSectionDelete={setPendingSectionDelete} deletingSection={deletingSection} setDeletingSection={setDeletingSection} confirmDeleteSection={confirmDeleteSection} />
    </div>
  );
}
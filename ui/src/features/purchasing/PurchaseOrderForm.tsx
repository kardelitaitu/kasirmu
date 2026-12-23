import { useState, useCallback, useEffect, useRef } from 'react';
import { listLocationsScoped, type LocationProfile } from '@/api/locations';
import { Localized, useLocalization } from '@fluent/react';
import {
  createPurchaseOrder,
  listSuppliers,
  type SupplierDto,
  type CreatePurchaseOrderArgs,
} from '@/api/purchasing';
import { Button } from '@/components/Button';
import { useToast } from '@/components/Toast';
import { requiredLocalized } from '@/components';
import { useFocusTrap } from '@/hooks/useFocusTrap';
import { l10nErrorMessage } from '@/utils/app-error';
import { useCurrency } from '@/contexts/CurrencyContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { minorUnitExponent, parseMoneyInput, formatMoneyInput } from '@/types/domain';
import './PurchaseOrderForm.css';

interface LineItem {
  sku: string;
  product_name: string;
  qty: number;
  /** Canonical cost in integer minor units — what the API takes. */
  unit_cost_minor: number;
  /**
   * What the operator actually typed, kept verbatim so the field round-trips.
   *
   * The input used to bind straight to `unit_cost_minor`, which forced the operator to
   * type raw minor units and made the label explain an exponent ("in cents", later
   * "minor units"). Both are wrong for a currency the store may not bill in, and the
   * second is developer jargon the UX must never show
   * (noMinorUnitsInUxCompliance.test.ts). Binding to the typed string and converting at
   * the boundary with `parseMoneyInput` is the contract that suite already documents.
   *
   * Optional so an edit-loaded line without it falls back to formatting the minor value.
   */
  unit_cost_input?: string;
}

interface Props {
  editingId: string | null;
  onClose: () => void;
  onSaved: () => void;
}

/** Purchase order creation / editing form — supplier selection, line items with SKU, quantity, unit cost, and expected delivery date. */
export default function PurchaseOrderForm({ editingId, onClose, onSaved }: Props) {
  const { l10n } = useLocalization();
  const { sessionToken: rawToken } = useWorkspace();
  const sessionToken = rawToken || '';
  const l10nRef = useRef(l10n);
  l10nRef.current = l10n;
  const { currency } = useCurrency();
  const poExp = minorUnitExponent(currency);
  const [suppliers, setSuppliers] = useState<SupplierDto[]>([]);
  const [poNumber, setPoNumber] = useState('');
  const [supplierId, setSupplierId] = useState('');
  const [expectedDate, setExpectedDate] = useState('');
  const [notes, setNotes] = useState('');
  // Receiving location (PO-RECEIVE-IGNORES-LOCATION-01). Empty means the canonical
  // default location, which is what every store used before this field existed.
  const [locationId, setLocationId] = useState('');
  const [locations, setLocations] = useState<LocationProfile[]>([]);
  const [lines, setLines] = useState<LineItem[]>([
    { sku: '', product_name: '', qty: 1, unit_cost_minor: 0 },
  ]);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const { addToast } = useToast();
  const panelRef = useRef<HTMLDivElement>(null);

  useFocusTrap(panelRef, !saving, onClose);

  // Measured and left UNGUARDED, like StoreSwitcher.load. Deps name sessionToken
  // so a store switch CAN overlap two of these reads. The consequence is what
  // decided it:
  //
  //   suppliers feeds ONLY the dropdown. A stale read fills it with the PREVIOUS
  //   store suppliers and submits supplierId. The write is still scoped, and the FK IS
  //   THE LAYER THAT DOES IT: purchase_orders.supplier_id is
  //   `TEXT NOT NULL REFERENCES suppliers(id)` (migrations/20260813_init.sql:509), and
  //   create_purchase_order_scoped opens a SEPARATE database per store
  //   (purchasing.rs:711, :717; platform/core/src/database/manager.rs:73). A supplier id
  //   from another store does not exist in this store's suppliers, so the INSERT is
  //   rejected. The failure is a confusing reject, not a cross-tenant write.
  //
  //   VERIFIED 2026-10-05 the way round 123 should have been done the first time: by
  //   reading the SCHEMA, not only the Rust call. The scoping function establishes WHICH
  //   database; the foreign key is what makes a foreign id impossible. Where a claim of
  //   this kind rests on the function alone, check the constraint too.
  //
  // So no guard here: it would buy a correct dropdown at the cost of another
  // token. If the supplier list ever gates submission rather than feeding it,
  // this becomes money and needs the guard with it.
  useEffect(() => {
    listSuppliers(sessionToken).then(setSuppliers)    .catch(() => {
      addToast({ message: requiredLocalized(l10nRef.current, 'po-form-error-suppliers-failed'), type: 'error' });
    });
  }, [addToast, sessionToken]); // l10n via ref — stable dep chain

  // Feeds the receiving-location dropdown only. A stale read costs a wrong DEFAULT
  // choice, and the write is scoped plus FK-checked (`create_purchase_order_at`
  // validates the id against `inventory_locations`), so it fails closed.
  useEffect(() => {
    listLocationsScoped(sessionToken)
      .then(setLocations)
      .catch(() => setLocations([]));
  }, [sessionToken]);

  const addLine = useCallback(() => {
    setLines((prev) => [...prev, { sku: '', product_name: '', qty: 1, unit_cost_minor: 0 }]);
  }, []);

  const removeLine = useCallback((idx: number) => {
    setLines((prev) => prev.filter((_, i) => i !== idx));
  }, []);

  const updateLine = useCallback((idx: number, field: keyof LineItem, value: string | number) => {
    setLines((prev) => prev.map((line, i) => (i === idx ? { ...line, [field]: value } : line)));
  }, []);

  const subtotal = lines.reduce((sum, l) => sum + l.qty * l.unit_cost_minor, 0);

  /**
   * Format a line's cost for its input field.
   *
   * Prefers the operator's own text while they are typing, so a half-typed "45." is not
   * rewritten under the cursor; falls back to `formatMoneyInput` for a line that arrived
   * with only a minor value (an edit, or a fresh row). `formatMoneyInput` is the inverse
   * of `parseMoneyInput` and is currency-aware, which is why the displayed example no
   * longer has to claim an exponent.
   */
  const costInputValue = useCallback(
    (line: LineItem) => line.unit_cost_input ?? formatMoneyInput(line.unit_cost_minor, currency),
    [currency],
  );

  /**
   * Accept free-form money as the operator types it.
   *
   * The RAW text is always kept (so spacing and grouping survive the keystroke), and the
   * canonical minor value advances only when the text parses — so an in-progress "45." or
   * "1.2" leaves the last good total standing instead of zeroing it, the same
   * only-commit-valid-input rule the qty field already follows. An empty field is 0.
   */
  const updateLineCost = useCallback(
    (idx: number, raw: string) => {
      const parsed = parseMoneyInput(raw, currency);
      setLines((prev) =>
        prev.map((line, i) =>
          i === idx
            ? { ...line, unit_cost_input: raw, unit_cost_minor: parsed ?? line.unit_cost_minor }
            : line,
        ),
      );
    },
    [currency],
  );

  // Re-entry guard for the create/update write. The handler awaits an IPC round trip and
  // the only thing stopping a second tap is the `saving` state, which React commits on its
  // NEXT render -- after the second dispatch of a real double tap. MEASURED: two clicks in
  // one act() batch both reach this handler (PurchaseOrderForm.test.tsx 'sends the create
  // once for a double tap'), and both are SENT.
  //
  // core refuses the replay on the unique po_number
  // (idx_purchase_orders_po_number, migrations/20260813_init.sql), so a duplicate PO is not
  // stored -- but its rejection lands in the catch that reports genuine failures, so the
  // double tap reads as a failed create of a PO that WAS created. A ref, not the state,
  // because only the ref is authoritative at the moment the second submit runs.
  const submitPendingRef = useRef(false);
  const handleSave = useCallback(async () => {
    if (!poNumber.trim()) { setError(l10nRef.current.getString('po-form-error-po-required')); return; }
    if (!supplierId) { setError(l10nRef.current.getString('po-form-error-supplier-required')); return; }
    if (lines.length === 0 || lines.some((l) => !l.sku.trim())) {
      setError(l10nRef.current.getString('po-form-error-sku-required'));
      return;
    }

    if (submitPendingRef.current) return;
    submitPendingRef.current = true;
    setSaving(true);
    setError(null);
    try {
      const args: CreatePurchaseOrderArgs = {
        po_number: poNumber.trim(),
        supplier_id: supplierId,
        lines: lines.map((l) => ({
          sku: l.sku.trim(),
          product_name: l.product_name.trim(),
          qty: l.qty,
          unit_cost_minor: l.unit_cost_minor,
        })),
      };
      if (expectedDate) args.expected_date = expectedDate;
      if (notes) args.notes = notes;
      if (locationId) args.location_id = locationId;
      await createPurchaseOrder(sessionToken, args);
      onSaved();
    } catch (err) {
      setError(l10nErrorMessage(err, l10nRef.current, 'po-form-error-generic'));
    } finally {
      submitPendingRef.current = false;
      setSaving(false);
    }
  }, [poNumber, supplierId, expectedDate, notes, locationId, lines, onSaved, sessionToken]); // l10n via ref — stable dep chain

  return (
    <div className="po-form-overlay" role="dialog" aria-modal="true" aria-label={l10n.getString('po-form-aria-label')}>
      <div className="po-form-modal" ref={panelRef}>
        <div className="po-form-header">
          <h2>
            <Localized id={editingId ? 'po-form-edit-title' : 'po-form-new-title'}>
              <span>{editingId ? 'Edit Purchase Order' : 'New Purchase Order'}</span>
            </Localized>
          </h2>
          <button type="button" className="po-form-close" onClick={onClose} aria-label={l10n.getString('po-form-close-aria')}>&times;</button>
        </div>

        <div className="po-form-body">
          <div className="po-form-row">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- input is nested inside label */}
            <label className="po-form-field">
              <Localized id="po-form-po-number-label">
                <span className="po-form-label">PO Number *</span>
              </Localized>
              <Localized id="po-form-po-number-placeholder" attrs={{ placeholder: true }}>
                <input className="po-form-input" type="text" value={poNumber} onChange={(e) => setPoNumber(e.target.value)} placeholder="PO-001" />
              </Localized>
            </label>
            <label className="po-form-field">
              <Localized id="po-form-supplier-label">
                <span className="po-form-label">Supplier *</span>
              </Localized>
              <select className="po-form-input po-form-select" value={supplierId} onChange={(e) => setSupplierId(e.target.value)}>
                <option value="">{l10n.getString('po-form-supplier-select')}</option>
                {suppliers.map((s) => (
                  <option key={s.id} value={s.id}>{s.name} ({s.code})</option>
                ))}
              </select>
            </label>
            <label className="po-form-field">
              <Localized id="po-form-location-label">
                <span className="po-form-label">Receiving location</span>
              </Localized>
              <select
                className="po-form-input po-form-select"
                value={locationId}
                onChange={(e) => setLocationId(e.target.value)}
                data-testid="po-form-location"
              >
                <option value="">{l10n.getString('po-form-location-default')}</option>
                {locations
                  .filter((loc) => !loc.is_primary)
                  .map((loc) => (
                    <option key={loc.id} value={loc.id}>{loc.name}</option>
                  ))}
              </select>
            </label>
          </div>

          <div className="po-form-row">
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- input is nested inside label */}
            <label className="po-form-field">
              <Localized id="po-form-expected-date-label">
                <span className="po-form-label">Expected Date</span>
              </Localized>
              <input className="po-form-input" type="date" value={expectedDate} onChange={(e) => setExpectedDate(e.target.value)} />
            </label>
            {/* eslint-disable-next-line jsx-a11y/label-has-associated-control -- input is nested inside label */}
            <label className="po-form-field">
              <Localized id="po-form-notes-label">
                <span className="po-form-label">Notes</span>
              </Localized>
              <Localized id="po-form-notes-placeholder" attrs={{ placeholder: true }}>
                <input className="po-form-input" type="text" value={notes} onChange={(e) => setNotes(e.target.value)} placeholder="Optional notes" />
              </Localized>
            </label>
          </div>

          <div className="po-form-section">
            <div className="po-form-section-header">
              <Localized id="po-form-line-items">
                <span className="po-form-label">Line Items</span>
              </Localized>
              <Localized id="po-form-add-line">
                <Button variant="secondary" size="sm" onClick={addLine}>+ Add Line</Button>
              </Localized>
            </div>

            <table className="po-form-lines-table" aria-label={l10n.getString('po-form-table-aria')}>
              <thead>
                <tr>
                  <Localized id="po-form-sku"><th>SKU</th></Localized>
                  <Localized id="po-form-product-name"><th>Product Name</th></Localized>
                  <Localized id="po-form-qty"><th>Qty</th></Localized>
                  <Localized id="po-form-unit-cost"><th>Unit Cost</th></Localized>
                  <Localized id="po-form-line-total"><th>Line Total</th></Localized>
                  <th aria-label={l10n.getString('po-form-actions-label')}> </th>
                </tr>
              </thead>
              <tbody>{lines.map((line, idx) => (
                  <tr key={idx}>
                    <td>
                      <input
                        className="po-form-input po-form-input--sm"
                        type="text"
                        aria-label={l10n.getString('po-form-sku')}
                        value={line.sku}
                        onChange={(e) => updateLine(idx, 'sku', e.target.value)}
                        placeholder={l10n.getString('po-form-sku')}
                      />
                    </td>
                    <td>
                      <input
                        className="po-form-input po-form-input--sm"
                        type="text"
                        aria-label={l10n.getString('po-form-product-name')}
                        value={line.product_name}
                        onChange={(e) => updateLine(idx, 'product_name', e.target.value)}
                        placeholder={l10n.getString('po-form-product-name')}
                      />
                    </td>
                    <td>
                      <input
                        className="po-form-input po-form-input--sm po-form-input--num"
                        type="number"
                        min={0}
                        aria-label={l10n.getString('po-form-qty')}
                        value={line.qty}
                        onChange={(e) => {
                          // Whole number only — ignore fractional in-progress input
                          // instead of silently truncating it via parseInt.
                          const v = Number(e.target.value);
                          if (e.target.value === '' || (Number.isInteger(v) && v >= 0)) {
                            updateLine(idx, 'qty', e.target.value === '' ? 0 : v);
                          }
                        }}
                      />
                    </td>
                    <td>
                      <input
                        className="po-form-input po-form-input--sm po-form-input--num"
                        // TEXT, not `type="number"`: a native number input coerces its value
                        // to a JS number, so a decimal currency's "20.00" came back as "20"
                        // and the operator could not type trailing zeros at all (measured
                        // here, not assumed). money is a STRING while it is being typed, and
                        // `inputMode` still raises a numeric keypad on touch.
                        type="text"
                        inputMode="decimal"
                        aria-label={l10n.getString('po-form-unit-cost')}
                        value={costInputValue(line)}
                        onChange={(e) => updateLineCost(idx, e.target.value)}
                        placeholder={l10n.getString('po-form-unit-cost-placeholder', { currency })}
                      />
                    </td>
                    <td className="po-form-line-total">
                      {(line.qty * line.unit_cost_minor / 10 ** poExp).toFixed(poExp)}
                    </td>
                    <td>
                      {lines.length > 1 && (
                        <button type="button" className="po-form-remove-line" onClick={() => removeLine(idx)} aria-label={l10n.getString('po-form-remove-line-aria')}>&times;</button>
                      )}
                    </td>
                  </tr>
                ))}
</tbody>
              <tfoot>
                <tr>
                  <td colSpan={4} className="po-form-total-label">
                    <Localized id="po-form-subtotal"><span>Subtotal</span></Localized>
                  </td>
                  <td className="po-form-total-value">{(subtotal / 10 ** poExp).toFixed(poExp)}</td>
                  { }
                  <td />
                </tr>
              </tfoot>
            </table>
          </div>

          {error && <div className="po-form-error" role="alert">{error}</div>}
        </div>

        <div className="po-form-actions">
          <Button variant="ghost" onClick={onClose} disabled={saving}>
            <Localized id="po-form-cancel-btn"><span>Cancel</span></Localized>
          </Button>
          <Button variant="primary" loading={saving} disabled={!poNumber.trim() || !supplierId} onClick={handleSave}>
            <Localized id="po-form-create-btn"><span>Create PO</span></Localized>
          </Button>
        </div>
      </div>
    </div>
  );
}

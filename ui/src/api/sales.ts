// ── Sales: POS cart, history, void, discounts, held carts, refunds, dashboard, printing ──
//
// Specta POS slice (2026-12-26): the POS commands and DTOs are
// generated from Rust (generated/tablet.ts; both shells register the
// same eighteen doors). Generated calls route through loggedInvoke.
// Argument and result types re-export the generated `_Deserialize`
// shape: callers construct it, and for results its optional fields
// admit the partial shapes mocks and older payloads carry (the wire
// `_Serialize` shape always carries every field, nulls included).
// `StartSaleResult.cartId` is re-branded to the domain `CartId` at
// this IPC boundary, as the hand type had it. The void door joined
// the registry in the void/browser/scale/avatars batch (2026-12-26);
// history/refund/report/print commands below stay hand-invoked.

import { loggedInvoke } from '@/utils/logged-invoke';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { CartId, Money } from '@/types/domain';
import { commands } from './generated/tablet';
import type {
  AddLineArgs_Deserialize,
  AddLineResult_Deserialize,
  CartLineData_Deserialize,
  CompleteSaleResult_Deserialize,
  CompleteSaleScopedArgs_Deserialize,
  CompleteSaleWithResolvedShortfallsArgs_Deserialize,
  DeductionLocationInfo_Deserialize,
  HeldCartFull_Serialize,
  HeldCartRow_Serialize,
  HoldCartArgs_Deserialize,
  HoldCartResult as GeneratedHoldCartResult,
  LocationAllocation as GeneratedLocationAllocation,
  PaymentSplitArg_Deserialize,
  PreviewLineArgs as GeneratedPreviewLineArgs,
  PreviewPromotedTotalArgs_Deserialize,
  PreviewPromotedTotalFromLinesArgs_Deserialize,
  PreviewPromotedTotalResult as GeneratedPreviewPromotedTotalResult,
  PreviewPromotionDiscount as GeneratedPreviewPromotionDiscount,
  ResolvedShortfall as GeneratedResolvedShortfall,
  Sale_Serialize,
  SerialNumberArg as GeneratedSerialNumberArg,
  SerialTrackRow,
  SetCartDiscountScopedArgs_Deserialize,
  SetLineCourseArgs_Deserialize,
  StartSaleArgs_Deserialize,
  StartSaleResult_Deserialize,
  StockWarning as GeneratedStockWarning,
} from './generated/tablet';

// ── Cart operations (generated) ────────────────────────────────────

/** Arguments for starting a new sale (generated). */
export type StartSaleArgs = StartSaleArgs_Deserialize;

/** Result of starting a new sale (generated). */
export type StartSaleResult = Omit<StartSaleResult_Deserialize, 'cartId'> & {
  cartId: CartId;
};

/** Arguments for adding a line item to a cart (generated). */
export type AddLineArgs = AddLineArgs_Deserialize;

/** Result of adding a line item to a cart (generated). */
export type AddLineResult = AddLineResult_Deserialize;

/** A serial number captured at checkout for a tracked product (generated). */
export type SerialNumberArg = GeneratedSerialNumberArg;

/** A single payment split for multi-method payments (generated). */
export type PaymentSplitArg = PaymentSplitArg_Deserialize;

/** A stock warning for a sale line that had insufficient stock (generated). */
export type StockWarning = GeneratedStockWarning;

/** Result of completing a sale (generated; stockWarnings included). */
export type CompleteSaleResult = CompleteSaleResult_Deserialize;

/** ADR #7: Start a new sale in the store resolved from a session token. */
export const startSaleScoped = async (
  sessionToken: string,
  args: StartSaleArgs,
): Promise<StartSaleResult> => {
  const result = await commands.startSaleScoped(sessionToken, args);
  return { ...result, cartId: result.cartId as CartId };
};

/** ADR-19: Info about the deduction location locked on a cart (generated). */
export type DeductionLocationInfo = DeductionLocationInfo_Deserialize;

/**
 * ADR #7: Get the deduction location info for a cart in the store
 * resolved from a session token. Registered by BOTH shells; the
 * ambient tablet-only twin is retired, so a missing token fails here
 * and callers degrade to the raw location id.
 */
export const getCartDeductionLocationScoped = (
  sessionToken: string,
  cartId: string,
): Promise<DeductionLocationInfo | null> =>
  commands.getCartDeductionLocationScoped(sessionToken, cartId);

/** Arguments for assigning a restaurant course to a cart line (generated). */
export type SetLineCourseArgs = SetLineCourseArgs_Deserialize;

/**
 * Assign (or clear) the restaurant course on an active cart line.
 * `course: null` clears it; the backend normalizes legacy course
 * names and enforces `SALES_PROCESS`.
 */
export const setLineCourseScoped = async (sessionToken: string, args: SetLineCourseArgs): Promise<void> => {
  await commands.setLineCourseScoped(sessionToken, args);
};

/** ADR #7: Add a line to a cart in the store resolved from a session token. */
export const addLineScoped = (sessionToken: string, args: AddLineArgs): Promise<AddLineResult> =>
  commands.addLineScoped(sessionToken, args);

/** Arguments for completing a sale scoped to the session store (generated). */
export type CompleteSaleScopedArgs = CompleteSaleScopedArgs_Deserialize;

/** Complete a sale in the store resolved from a session token (ADR #7). */
export const completeSaleScoped = (
  sessionToken: string,
  args: CompleteSaleScopedArgs,
): Promise<CompleteSaleResult> => commands.completeSaleScoped(sessionToken, args);

/** PROMO-3: one promotion's discount in the checkout preview (generated). */
export type PromotionDiscountPreview = GeneratedPreviewPromotionDiscount;

/** Arguments for previewing the promotion-reduced payable of a cart (generated). */
export type PreviewPromotedTotalArgs = PreviewPromotedTotalArgs_Deserialize;

/** Result of previewing the promotion-reduced payable (generated). */
export type PreviewPromotedTotalResult = GeneratedPreviewPromotedTotalResult;

/**
 * PROMO-3 checkout integration: preview the promotion-reduced payable
 * for a cart without consuming it. The checkout call re-validates
 * splits against the freshly computed total.
 */
export const previewPromotedTotalScoped = (
  sessionToken: string,
  args: PreviewPromotedTotalArgs,
): Promise<PreviewPromotedTotalResult> => commands.previewPromotedTotalScoped(sessionToken, args);

/** One cart line for the lines-based promotion preview (generated). */
export type PreviewLineArg = GeneratedPreviewLineArgs;

/** Arguments for previewing the promotion-reduced payable from raw lines (generated). */
export type PreviewPromotedTotalFromLinesArgs = PreviewPromotedTotalFromLinesArgs_Deserialize;

/**
 * PROMO-3 checkout integration: preview the promotion-reduced payable
 * from raw cart lines — no backend cart needed.
 */
export const previewPromotedTotalFromLinesScoped = (
  sessionToken: string,
  args: PreviewPromotedTotalFromLinesArgs,
): Promise<PreviewPromotedTotalResult> =>
  commands.previewPromotedTotalFromLinesScoped(sessionToken, args);

// ── Shortfall Resolution — complete_sale_with_resolved_shortfalls ──

/** Per-location allocation for a resolved shortfall (generated). */
export type LocationAllocation = GeneratedLocationAllocation;

/** A cashier-resolved shortfall (generated). */
export type ResolvedShortfall = GeneratedResolvedShortfall;

/** One cart line reconstructed for the shortfall retry (generated). */
export type CartLineData = CartLineData_Deserialize;

/** Arguments for the shortfall-retry checkout (generated). */
export type CompleteSaleWithResolvedShortfallsArgs =
  CompleteSaleWithResolvedShortfallsArgs_Deserialize;

/** Complete a sale with cashier-resolved shortfalls (split fulfillment). */
export const completeSaleWithResolvedShortfalls = (
  sessionToken: string,
  args: CompleteSaleWithResolvedShortfallsArgs,
): Promise<CompleteSaleResult> =>
  commands.completeSaleWithResolvedShortfallsScoped(sessionToken, args);

// Export front-end types for the StockShortfallDialog
// PartialStockResult, Shortfall, LocationStock are returned by the backend
// and consumed by the front-end dialog; they are defined in the Rust side
// and serialized via JSON. The front-end types mirror the Rust definitions:
export interface LocationStock {
  locationId: string;
  locationName: string;
  qtyAvailable: number;
}

export interface Shortfall {
  sku: string;
  productName: string;
  requestedQty: number;
  primaryQtyAvailable: number;
  deficit: number;
  primaryLocationId: string;
  alternatives: LocationStock[];
}

export interface PartialStockResult {
  requiresResolution: boolean;
  shortfalls: Shortfall[];
}

/** ADR-20: Pending sale info returned after stock reservation. */
export interface PendingSale {
  saleId: string;
  receiptNumber: string;
  deductTxId: string;
  total: Money | null;
  lineCount: number;
}

/** ADR-20: Finalize a pending sale after successful payment capture.
 *  Transitions status from 'pending' to 'completed'. */
export const finalizeSale = (sessionToken: string, saleId: string): Promise<void> =>
  loggedInvoke<void>('finalize_sale', { sessionToken, saleId });

/** ADR-20: Void a pending sale and restore reserved stock back to
 *  original deduction locations. Called when payment capture fails
 *  or the transaction is abandoned. */
export const voidPendingSale = (sessionToken: string, saleId: string): Promise<void> =>
  loggedInvoke<void>('void_pending_sale', { sessionToken, saleId });

/** ADR-19 §17: Record a manager override of the deduction location on an active cart. */
export const overrideCartDeductionLocation = async (sessionToken: string, cartId: string): Promise<void> => {
  await commands.overrideCartDeductionLocationScoped(sessionToken, cartId);
};

/** One serial-tracking flag row in a batch response (generated, Specta H2). */
export type { SerialTrackRow };

/**
 * ADR #7: Scoped batch serial-tracking — `userId` is read from session.
 *
 * PERF-03: many SKUs in a single IPC round trip, replacing the N+1 per-SKU loop in the retail
 * cart. The unscoped twin of this call was deleted on 2026-09-16 (T25); its contract case came
 * here with it, because this is the only form the cart uses (RetailPosScreen.tsx:185).
 */
export const getProductTrackSerialBatchScoped = (sessionToken: string, skus: string[]): Promise<SerialTrackRow[]> =>
  commands.getProductTrackSerialBatchScoped(sessionToken, skus);

/** ADR #7: Scoped cart discount args — `userId` is read from session (generated). */
export type SetCartDiscountScopedArgs = SetCartDiscountScopedArgs_Deserialize;

export const setCartDiscountScoped = async (
  sessionToken: string,
  args: SetCartDiscountScopedArgs,
): Promise<void> => {
  await commands.setCartDiscountScoped(sessionToken, args);
};

/** ADR #7: Scoped line price override — `userId` is read from session. */
export const overrideLinePriceScoped = async (
  sessionToken: string,
  cartId: string,
  lineId: string,
  newPriceMinor: number,
): Promise<void> => {
  await commands.overrideLinePriceScoped(sessionToken, { cartId, lineId, newPriceMinor });
};

// ── Sales History ─────────────────────────────────────────────────

/** A summary row for a sale in the sales history list. */
export interface SaleListItem {
  id: string;
  total: Money;
  lineCount: number;
  status: string;
  paymentMethod: string | null;
  userId: string | null;
  createdAt: string;
  /** Phase 4: frozen 22-char receipt hierarchy code (location-terminal-YYMMDD-staff-seq),
   *  or null for sales predating the code / sales with no known terminal. */
  displayCode?: string | null;
  /** Phase 6: 17-digit DJP Faktur Pajak string ({kodeTransaksi}{status}{nsfp}) or null. */
  fakturPajak?: string | null;
}

/** Phase 6: Indonesian e-Faktur Pajak compliance metadata (DJP Coretax PER-11/PJ/2025). */
export interface FakturPajakDto {
  /** 13-digit NSFP issued by DJP (e.g. "2600000000123"). */
  nsfp: string;
  /** 2-digit transaction code ("01".."10"). */
  kodeTransaksi: string;
  /** 2-digit status code ("00" for normal, "01", "02"... for pengganti). */
  status: string;
  /** Complete 17-digit DJP string. */
  formatted: string;
}

/** A line item within a sale detail. */
export interface SaleLineDto {
  id: string;
  sku: string;
  name: string;
  qty: number;
  unit_price: Money;
  total_minor: number;
  tax_amount: Money | null;
  tax_rate_id: string | null;
  course?: string | null;
  modifiers_json?: string | null;
}

/** Full detail of a completed sale, including line items. */
export interface SaleDetail {
  id: string;
  total: Money;
  subtotal: Money;
  taxTotal: Money;
  lineCount: number;
  status: string;
  paymentMethod: string | null;
  tenderedMinor: number | null;
  userId: string | null;
  createdAt: string;
  lines: SaleLineDto[];
  /** F2-7 (forward-wired): the F2 audit stamp when the sale's tax was
   *  computed against a non-fresh estimate. Optional until F2-6 threads
   *  `Store::sale_tax_estimate_note` through the detail command — the same
   *  optional-field rule the caps DTO used (runtime presence pinned by the
   *  badge test, absence renders no badge). */
  taxEstimateNote?: string | null;
  /** Phase 4: frozen 22-char receipt hierarchy code (location-terminal-YYMMDD-staff-seq),
   *  or null for sales predating the code / sales with no known terminal. */
  displayCode?: string | null;
  /** Phase 6: Indonesian e-Faktur Pajak compliance metadata (DJP Coretax PER-11/PJ/2025). */
  fakturPajak?: FakturPajakDto | null;
  /** Units already refunded, keyed by sale-line id. The refund dialog caps each
   *  line at its SOLD quantity minus this, so the operator sees the real limit
   *  instead of meeting it as a server refusal (REFUND-MODAL-NO-CUMULATIVE-CAP-01). */
  refundedQtyByLine?: Record<string, number>;
  /** CUR-02: original sale currency when multi-currency checkout was used. */
  baseCurrency?: string | null;
  /** CUR-02: original sale total in baseCurrency minor units. */
  baseTotalMinor?: number | null;
  /** CUR-02: fixed-point rate (millionths) used for the conversion. */
  tenderRateMillionths?: number | null;
  /** Statutory document number (e.g. Tax Invoice number) stamped on the sale. */
  statutoryNumber?: string | null;
  /** Discount percentage applied (0-100). 0 means no discount.
   *  Non-optional: the bridge sends a bare `i64` with `#[serde(default)]`
   *  (history.rs:188-190), so the key is always present. */
  discountPercent: number;
  /** Human-readable discount label (e.g. "Senior 10%"). */
  discountLabel?: string | null;
  /** Tip amount in minor units collected at checkout (default 0).
   *  REQUIRED, not optional: `SaleDetail` (`history.rs:149`) declares
   *  `tip_minor: i64` with `#[serde(default)]` (:194-196), so serde always emits
   *  the key. Do not confuse this with `CompleteSaleArgs`, whose same-named field is
   *  an `Option<i64>` — two structs, opposite contracts. */
  tipMinor: number;
  /** Service-charge amount in minor units collected at checkout (default 0).
   *  REQUIRED for the same reason as `tipMinor`; see there. */
  serviceChargeMinor: number;
}

/**
 * C1.2: response for the sale-list commands — the sales (already capped to
 * the tier's history window) plus the cap flag so the UI can show the
 * upgrade teaser.
 */
export interface SaleListResponse {
  sales: SaleListItem[];
  /** True when the tier's history window (Free = 3 months) was applied. */
  salesHistoryCapped: boolean;
}

interface RawSaleListItem extends SaleListItem {
  line_count?: number;
  payment_method?: string | null;
  user_id?: string | null;
  created_at?: string;
  display_code?: string | null;
  faktur_pajak?: string | null;
}

const normalizeSaleListResponse = (res: SaleListResponse): SaleListResponse => {
  if (res && Array.isArray(res.sales)) {
    return {
      ...res,
      sales: res.sales.map((item: SaleListItem) => {
        const s = item as RawSaleListItem;
        return {
          ...s,
          lineCount: s.lineCount ?? s.line_count ?? 0,
          paymentMethod: s.paymentMethod ?? s.payment_method ?? null,
          userId: s.userId ?? s.user_id ?? null,
          createdAt: s.createdAt ?? s.created_at ?? '',
          displayCode: s.displayCode ?? s.display_code ?? null,
          fakturPajak: s.fakturPajak ?? s.faktur_pajak ?? null,
        };
      }),
    };
  }
  return res;
};

/** List all completed sales. */
export const listSales = async (): Promise<SaleListResponse> => {
  const res = await loggedInvoke<SaleListResponse>('list_sales');
  return normalizeSaleListResponse(res);
};

/**
 * ADR #7: List sales scoped to the store resolved from a session token.
 *
 * R3: `limit` and `offset` bound the page returned in `sales`. Both are
 * optional and additive — omitted, the whole tier-capped list comes back
 * exactly as before, which is what every existing caller relies on.
 */
export const listSalesScoped = async (
  sessionToken: string,
  limit?: number,
  offset?: number,
): Promise<SaleListResponse> => {
  const res = await loggedInvoke<SaleListResponse>('list_sales_scoped', { sessionToken, limit, offset });
  return normalizeSaleListResponse(res);
};

/** Fetch a single sale by its identifier. */
export const getSale = (id: string): Promise<SaleDetail | null> =>
  loggedInvoke<SaleDetail | null>('get_sale', { id });

/** ADR #7: Fetch a sale by ID from the store resolved from a session token. */
export const getSaleScoped = (sessionToken: string, id: string): Promise<SaleDetail | null> =>
  loggedInvoke<SaleDetail | null>('get_sale_scoped', { sessionToken, id });

/** Phase 6: Arguments for stamping a DJP-approved NSFP onto a completed sale. */
export interface StampFakturPajakArgs {
  saleId: string;
  nsfp: string;
  kodeTransaksi?: string;
}

/** Phase 6: Stamp a DJP-approved NSFP onto a completed sale. */
export const stampFakturPajakScoped = (
  sessionToken: string,
  args: StampFakturPajakArgs,
): Promise<FakturPajakDto> =>
  loggedInvoke<FakturPajakDto>('stamp_faktur_pajak_scoped', { sessionToken, args });

/** Phase 6: Create a Faktur Pengganti for an existing e-Faktur on a completed sale. */
export const createFakturPenggantiScoped = (
  sessionToken: string,
  saleId: string,
): Promise<FakturPajakDto> =>
  loggedInvoke<FakturPajakDto>('create_faktur_pengganti_scoped', { sessionToken, saleId });

// ── Void Sale ─────────────────────────────────────────────────────

/**
 * Result of voiding a sale: the full generated `Sale` shape. The old
 * hand type was a five-field subset; the wire has always carried the
 * whole sale (lines, tendered_minor, tax/discount/tip fields, the
 * kebab-case `status` union), with serde-defaulted fields always
 * present as null/0 in the `_Serialize` shape.
 */
export type VoidSaleResult = Sale_Serialize;

/** ADR #7: Void a sale in the store resolved from a session token. */
export const voidSaleScoped = (sessionToken: string, saleId: string, reason: string): Promise<VoidSaleResult> =>
  commands.voidSaleScoped(sessionToken, { saleId, reason });

// ── Hold Order ────────────────────────────────────────────────────

/**
 * The bill type a parked cart carries.
 *
 * `hold` is the serde default (`crates/kasirmu-bridge/src/pos/hold_orders.rs:75`),
 * and `open_bill` is `BILL_TYPE_OPEN_BILL` — the value the bridge compares
 * with `==` to decide whether the workspace may park an open bill (`hold_cart_scoped`
 * in apps/mobile-tauri/src/commands/pos.rs).
 *
 * Typed as a union rather than `string` because NEITHER end checks it: the
 * `held_carts.bill_type` column is `TEXT NOT NULL DEFAULT 'hold'` with no CHECK
 * constraint (`migrations/20260813_init.sql:166`), and the comparison above is a
 * plain string `==`. A typo therefore compiled clean, stored clean, and quietly
 * stopped matching — the `open_bill` path would fall through to a plain hold with
 * no error anywhere. Two UI sites write it: `ui/src/features/sales/PaymentModal.tsx:1516` and
 * `ui/src/features/sales/hooks/usePosHeldCarts.ts:318`.
 */
export type BillType = 'hold' | 'open_bill' | 'credit' | 'pay_later' | 'other';

/** Arguments for holding (parking) a cart for later retrieval (generated;
 *  snake_case keys are serde aliases of the camelCase wire names). */
export type HoldCartArgs = HoldCartArgs_Deserialize;

/** Result of holding a cart (generated). */
export type HoldCartResult = GeneratedHoldCartResult;

/** A summary row of a held (parked) cart (generated). */
export type HeldCartRow = HeldCartRow_Serialize;

/** Full detail of a held cart including serialised cart data (generated). */
export type HeldCartFull = HeldCartFull_Serialize;

/** ADR #7: Hold a cart in the store resolved from a session token. */
export const holdCartScoped = (sessionToken: string, args: HoldCartArgs): Promise<HoldCartResult> =>
  commands.holdCartScoped(sessionToken, args);

/** ADR #7: Scoped held carts listing. */
export const listHeldCartsScoped = (sessionToken: string): Promise<HeldCartRow[]> =>
  commands.listHeldCartsScoped(sessionToken);

/** ADR #7: Scoped open bills listing. */
export const listOpenBillsScoped = (sessionToken: string): Promise<HeldCartRow[]> =>
  commands.listOpenBillsScoped(sessionToken);

/** ADR #7: Scoped held cart retrieval. */
export const getHeldCartScoped = (sessionToken: string, id: string): Promise<HeldCartFull | null> =>
  commands.getHeldCartScoped(sessionToken, id);

/** ADR #7: Scoped held cart deletion. */
export const deleteHeldCartScoped = async (sessionToken: string, id: string): Promise<void> => {
  await commands.deleteHeldCartScoped(sessionToken, id);
};

// ── Refunds ───────────────────────────────────────────────────────

/** A single line item being refunded. */
export interface RefundLineArg {
  saleLineId: string;
  sku: string;
  qty: number;
  unitPriceMinor: number;
  currency: string;
  lineTotalMinor: number;
}

/** Arguments for processing a refund against a completed sale. */
export interface ProcessRefundArgs {
  saleId: string;
  reason: string;
  note?: string | null;
  userId: string;
  lines: RefundLineArg[];
}

/** Result of processing a refund. */
export interface ProcessRefundResult {
  refundId: string;
  totalMinor: number;
}

/** A processed refund record with its associated line items. */
export interface RefundDto {
  id: string;
  saleId: string;
  total: Money;
  reason: string;
  note: string;
  processedBy: string;
  createdAt: string;
  lines: RefundLineDto[];
}

/** A line item within a refund record. */
export interface RefundLineDto {
  id: string;
  refundId: string;
  saleLineId: string;
  sku: string;
  qty: number;
  unitPrice: Money;
  lineTotal: Money;
}

/** ADR #7: Scoped receipt barcode lookup using session token. */
export const lookupSaleByReceiptBarcodeScoped = (sessionToken: string, barcode: string): Promise<SaleDetail | null> =>
  loggedInvoke<SaleDetail | null>('lookup_sale_by_receipt_barcode_scoped', { sessionToken, barcode });

/** Arguments for processing a refund scoped to the session store. `userId` is read from session, not args. ADR #7. */
export interface ProcessRefundScopedArgs {
  saleId: string;
  reason: string;
  note?: string | null;
  lines: RefundLineArg[];
}

export const processRefundScoped = (sessionToken: string, args: ProcessRefundScopedArgs): Promise<ProcessRefundResult> =>
  loggedInvoke<ProcessRefundResult>('process_refund_scoped', { sessionToken, args });

/** ADR #7: Scoped refund listing using session token. */
export const listRefundsScoped = (sessionToken: string, saleId: string): Promise<RefundDto[]> =>
  loggedInvoke<RefundDto[]>('list_refunds_scoped', { sessionToken, saleId });

// ── Dashboard & Reports ───────────────────────────────────────────

/** A single row in the daily sales summary export. */
export interface DailySummaryRow {
  sale_id: string;
  total_minor: number;
  currency: string;
  line_count: number;
  status: string;
  created_at: string;
}

/** A row in the sales-by-hour breakdown. */
/** One hour's takings in ONE currency (HOURLY-EXPORT-MIXED-CURRENCY-01). */
export interface SalesByHourRow {
  hour: number;
  /** ISO-4217 code — rows are one per (hour, currency), never a mixed sum. */
  currency: string;
  total_minor: number;
  sale_count: number;
}

/** A payment method breakdown with count and total. */
export interface PaymentBreakdown {
  method: string;
  count: number;
  total: number;
}

/** End-of-day report aggregating sales, voids, discounts, and hourly breakdown. */
export interface EodReport {
  total_sales: number;
  total_revenue: number;
  currency: string;
  payment_breakdown: PaymentBreakdown[];
  void_count: number;
  void_total: number;
  discount_count: number;
  discount_total: number;
  hourly_breakdown: SalesByHourRow[];
  receivable_collections_count?: number;
  receivable_collections_total?: number;
  receivable_breakdown?: PaymentBreakdown[];
  /**
   * One slice per currency traded that day, largest first. The totals above
   * describe `currency` only — never a sum of different currencies
   * (EOD-MIXED-CURRENCY-SUM-01). Absent on older backends.
   */
  totals_by_currency?: EodCurrencyTotal[];
  /** True when the day held completed sales in more than one currency. */
  mixed_currency?: boolean;
}

/** One currency's slice of an EOD report. */
export interface EodCurrencyTotal {
  currency: string;
  sale_count: number;
  total_minor: number;
  discount_count: number;
  discount_total_minor: number;
  /** Voided sales in this currency; their totals are in `void_total_minor`. */
  void_count?: number;
  void_total_minor?: number;
}

/** Export the daily sales summary. */
export const exportDailySummary = (): Promise<DailySummaryRow[]> =>
  loggedInvoke<DailySummaryRow[]>('export_daily_summary');

/** ADR #7: Scoped daily summary report for the store resolved from a session token. */
export const exportDailySummaryScoped = (sessionToken: string): Promise<DailySummaryRow[]> =>
  loggedInvoke<DailySummaryRow[]>('export_daily_summary_scoped', { sessionToken });

/** Export the sales-by-hour breakdown. */
export const exportSalesByHour = (): Promise<SalesByHourRow[]> =>
  loggedInvoke<SalesByHourRow[]>('export_sales_by_hour');

/** ADR #7: Scoped sales-by-hour report for the store resolved from a session token. */
export const exportSalesByHourScoped = (sessionToken: string): Promise<SalesByHourRow[]> =>
  loggedInvoke<SalesByHourRow[]>('export_sales_by_hour_scoped', { sessionToken });

/** Export the end-of-day report. */
export const exportEodReport = (): Promise<EodReport> =>
  loggedInvoke<EodReport>('export_eod_report');

/** ADR #7: Scoped EOD report for the store resolved from a session token. */
export const exportEodReportScoped = (sessionToken: string): Promise<EodReport> =>
  loggedInvoke<EodReport>('export_eod_report_scoped', { sessionToken });

// ── Receipt Printing ──────────────────────────────────────────────

/** A line item for receipt printing. */
export interface LineItemDto {
  name: string;
  quantity: number;
  unitPrice: MoneyDto;
  totalPrice: MoneyDto;
  taxAmount?: MoneyDto;
  note?: string | null;
}

/** A payment entry for receipt printing. */
export interface PaymentDto {
  method: string;
  amount: MoneyDto;
  change: MoneyDto | null;
  reference?: string | null | undefined;
  cardLastFour?: string | null | undefined;
}

/** Monetary value representation for receipt printing. */
export interface MoneyDto {
  minorUnits: number;
  currency: string;
}

/** Arguments for printing a sales receipt. */
export interface PrintSalesReceiptArgs {
  date: string;
  receiptNumber: string;
  items: LineItemDto[];
  subtotal: MoneyDto;
  /**
   * Total taken off the sale (percent discount, promotions, loyalty) when the sale
   * carried one. Printed as its own DISCOUNT line: SUBTOTAL must reconcile with
   * TOTAL on the customer's paper, and before this field existed a discounted sale
   * printed SUBTOTAL 100 000 / TOTAL 90 000 with nothing in between
   * (RECEIPT-DISCOUNT-ROW-ABSENT-01).
   */
  discount?: MoneyDto | undefined;
  /**
   * Tip collected at checkout, when the sale carried one.
   *
   * RECEIPT-TIP-SERVICE-ROW-ABSENT-01: `Sale.total` includes the tip
   * (`compute_sale_tax_for_location` adds `total + tip + service`) while
   * `Sale.subtotal` does not, so without a row of its own a tipped sale printed a
   * TOTAL LARGER than SUBTOTAL + TAX with the difference unexplained.
   */
  tip?: MoneyDto | undefined;
  /** Service charge collected at checkout, when the sale carried one. See `tip`. */
  serviceCharge?: MoneyDto | undefined;
  tax?: MoneyDto;
  total: MoneyDto;
  payments: PaymentDto[];
  tableNumber?: string;
  /** Phase 6: 17-digit DJP Faktur Pajak string ({kodeTransaksi}{status}{nsfp}) or null. */
  fakturPajak?: string | null | undefined;
  storeName?: string | undefined;
  taxId?: string | null | undefined;
  taxIdLabel?: string | null | undefined;
  taxRegime?: string | null | undefined;
  documentKind?: 'receipt' | 'invoice' | 'kitchen' | 'kot' | 'bar' | undefined;
  isInvoice?: boolean | undefined;
  statutoryNumber?: string | null | undefined;
  customerName?: string | null | undefined;
  customerPhone?: string | null | undefined;
  /** Credit/kasbon due date, when the sale carries terms. */
  dueDate?: string | null | undefined;
  /** Outstanding debt after a credit sale (prints the credit-terms block). */
  outstandingBalance?: MoneyDto | null | undefined;
  /**
   * Money still owed after an under-total tender (RECEIPT-UNVERIFIED-PAYMENTS-01).
   * Printed as an explicit `BALANCE DUE:` line so the paper cannot read as
   * settled. The Rust twin at `crates/kasirmu-bridge/src/hardware.rs` carries
   * the same field.
   */
  balanceDue?: MoneyDto | undefined;
  /** ADR-74 D2 interim: localized stamp printed on every reprint copy
   *  (`REPRINT` / `CETAK ULANG`). Absent on an original checkout receipt. */
  reprintStamp?: string | undefined;
  /** ADR-74 D2 interim: localized line printed INSTEAD of tender rows when
   *  the reprint cannot prove the recorded breakdown (split / pay_later /
   *  legacy null method) — `payments` is empty in that case, never one
   *  fabricated full-total row. */
  tendersUnavailableNote?: string | undefined;
  customerTaxId?: string | null | undefined;
  printerTarget?: string | null | undefined;
}

/** Result of a receipt print request. */
export interface PrintSalesReceiptResult {
  printed: boolean;
}

/** Print a formatted sales receipt (session-scoped — ADR #7). */
export const printSalesReceipt = (sessionToken: string, args: PrintSalesReceiptArgs): Promise<PrintSalesReceiptResult> =>
  loggedInvoke<PrintSalesReceiptResult>('print_sales_receipt_scoped', { sessionToken, args });

/** Issue a formal statutory Tax Invoice for a sale in the store resolved from a session token. */
export const issueTaxInvoiceScoped = (sessionToken: string, saleId: string): Promise<string> =>
  commands.issueTaxInvoiceScoped(sessionToken, saleId);

/** Read the statutory document number stamped on a sale in the store resolved from a session token. */
export const getSaleStatutoryNumberScoped = (sessionToken: string, saleId: string): Promise<string | null> =>
  commands.getSaleStatutoryNumberScoped(sessionToken, saleId);

/** Subscribe to receipt-printed events from the backend. Returns an unsubscribe function. */
export const onReceiptPrinted = (handler: (lines: number) => void): Promise<UnlistenFn> =>
  listen<{ lines: number }>('receipt:printed', (e) => handler(e.payload.lines));

/**
 * Completed-sale -> receipt-preview derivation for the sales payment surface.
 *
 * The single home for the ADR #7 read-back mapping the payment modal needed
 * twice. PaymentModal.tsx built the same `PrintSalesReceiptArgs` twice, from
 * the same two inputs (`saleResult` from `completeSaleScoped` plus the
 * `getSale*` read-back of the sale that call just wrote): the gateway/QRIS tail
 * in `settleGatewaySale` and the cash/credit/split tail in `onComplete`. Before
 * this module existed the two copies were diffed line-by-line with leading
 * whitespace normalised, and every field of the DERIVATION agreed exactly —
 * date format, `SALE-${saleId}`, the positional `lines?.[i]` join,
 * `tax_amount`, the `unit_price.minor_units * qty` arithmetic, the
 * `completedSale.subtotal` -vs- `saleResult.total?.minor_units ?? effective`
 * fallback, the `taxTotal.minor_units > 0` gate, the `total` expression, the
 * tableNumber spread. So what is copied here is that agreed derivation moved
 * VERBATIM: no field changed shape, no fallback was picked over the other,
 * nothing was "simplified".
 *
 * The one thing the two sites genuinely do NOT share is the tender list, and it
 * is genuinely different rather than drifted: the QRIS tail always prints a
 * single `QRIS` payment with no change, while the direct tail maps the split
 * rows when split mode was used and otherwise prints the chosen method with the
 * real cash change. So `payments` is an explicit REQUIRED input with no
 * default. A third caller has to state its tenders; it cannot inherit one
 * site's answer by accident.
 */
import { allocateProportionally } from './receiptTaxAllocation';
import { formatStoreDayShort, storeDayOf } from '../eodReportRows';
import { courseLabel, type CartLine, type Money } from '@/types/domain';
import type { LineItemDto, PaymentDto, PrintSalesReceiptArgs, SaleDetail } from '@/api/sales';
import type { ActiveMarketProfile } from '@/api/regional';
import { bareTableNumber } from '../utils/tableLabel';
import { isFullyRefunded } from '../fullyRefunded';

/**
 * The date line the printer prints VERBATIM, computed as the store's trading day.
 *
 * PAPER-DATE-NOT-STORE-DAY-01 (round 97). `crates/kasirmu-hal/src/drivers/receipt.rs:674`
 * places `r.date` on the same line as `#<receipt number>` for every
 * SalesReceipt-shaped document, so this field is literally what the guest reads.
 * The three builders below each invented their own answer: the completed sale used
 * `toLocaleDateString('en-US', ...)` (a hardcoded locale, so an Indonesian store
 * printed an English month, read on the DEVICE calendar), and the bill and kitchen
 * chit used `new Date().toISOString()` — a raw UTC instant, 24 characters of
 * '2026-07-05T10:00:00.000Z' in a date cell that on a 32-column line leaves no room
 * for the receipt number beside it.
 *
 * Why the STORE day and not the device's: rounds 95/96 fixed exactly this class on
 * screen (the sales-history stamps, the void queue, the shift rows). Paper is worse,
 * because a statutory invoice dated the wrong day is an accounting document that
 * cannot be corrected without voiding the sale.
 *
 * `storeTz` unknown (null/undefined) falls back to FALLBACK_STORE_TZ, i.e. UTC —
 * never to the device zone. 'We do not know which day this is' must not silently
 * become 'whatever this machine's clock says', the same rule the currency-unknown
 * paths follow (CREDIT-CEILING-UNKNOWN-CURRENCY-01).
 *
 * `now` is a seam for tests, like `closedShiftsOnStoreDay`'s: production passes
 * nothing and gets the wall clock, and a test that pins an instant does not become
 * a case that only fails during certain hours.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function paperDateLine(
  now: number | Date | undefined,
  storeTz: string | null | undefined,
  locale: string,
): string {
  return formatStoreDayShort(storeDayOf(now ?? Date.now(), storeTz), locale);
}

export interface CompletedSaleReceiptInput {
  /** `saleResult.saleId` — keys the receipt number. */
  saleId: string;
  /** `saleResult.total`: what the backend rang the sale up for, or null. */
  saleTotal: Money | null | undefined;
  /**
   * ADR #7: the sale read back from the SAME store `completeSaleScoped` just
   * wrote to. Null/undefined when the read returned nothing, which is what
   * routes the subtotal to the fallback below.
   */
  completedSale: SaleDetail | null | undefined;
  /** The displayed cart lines, already re-stamped into the charge currency. */
  cartLines: CartLine[];
  /** Charge currency the sale was rung up in. */
  cartCurrency: string;
  /** Client-side effective total, used only when no server total exists. */
  fallbackTotalMinor: number;
  /** The tenders to print. See the header: deliberately has no default. */
  payments: PaymentDto[];
  /**
   * Whether the cart's tax is added on top of the line totals (exclusive) or sits
   * inside them (inclusive). Only consulted by the SUBTOTAL FALLBACK below, and
   * only when the read-back omitted the subtotal. Omitted/false = inclusive.
   */
  taxExclusive?: boolean;
  /** Restaurant table, printed only when present. */
  tableNumber?: string | undefined;
  /** Market profile for fiscal tax regime, rounding, and tax registration label. */
  marketProfile?: ActiveMarketProfile | null | undefined;
  /** Whether this receipt should be formatted as a formal statutory Tax Invoice. */
  isInvoice?: boolean | undefined;
  /** Statutory document number (e.g. Tax Invoice number) stamped on the sale. */
  statutoryNumber?: string | null | undefined;
  /** Customer or business name for B2B statutory invoice header. */
  customerName?: string | null | undefined;
  /** Customer Phone number for receipt/contact. */
  customerPhone?: string | null | undefined;
  /** Due date for credit / pay_later transaction. */
  dueDate?: string | null | undefined;
  /** Total outstanding debt balance after this sale. */
  outstandingBalance?: { minorUnits: number; currency: string } | null | undefined;
  /** Customer Tax ID (e.g. NPWP, VAT ID) for B2B statutory invoice header. */
  customerTaxId?: string | null | undefined;
  /** Clock seam for the printed date line; omitted = now. See paperDateLine. */
  now?: number | Date | undefined;
  /** Store's UTC offset ("+07:00"); omitted/unknown = UTC, never the device zone. */
  storeTz?: string | null | undefined;
  /** Operator locale for the printed date ("Jul 8, 2026" vs "8 Jul 2026"). */
  locale?: string | undefined;
}

/**
 * Format custom notes and modifier selections into a clean receipt line note.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function formatReceiptLineNote(
  modifiers?: { modifierName: string }[] | null,
  note?: string | null,
): string | undefined {
  const noteParts: string[] = [];
  if (modifiers && modifiers.length > 0) {
    noteParts.push(modifiers.map((m) => m.modifierName).join(', '));
  }
  if (note?.trim()) {
    noteParts.push(note.trim());
  }
  return noteParts.length > 0 ? noteParts.join(' | ') : undefined;
}

/**
 * The amount a receipt may print as DISCOUNT, recovered from figures the receipt
 * already prints: subtotal + tax + tip + service charge - total.
 *
 * RECEIPT-DISCOUNT-ROW-ABSENT-01: `Sale.subtotal` is the sum of line totals
 * BEFORE any discount (foundation/src/sales.rs:121-123) while `Sale.total` is the
 * grand total after it, so a discounted sale printed SUBTOTAL 100 000 directly
 * above TOTAL 90 000 with nothing between them. Subtraction rather than a second
 * rounding of `discount_percent` is deliberate: CART-DISCOUNT-ROW-DOES-NOT-RECONCILE-01
 * (round 59) measured the two independent roundings disagreeing by one minor unit
 * on 97 of 99 percentages.
 *
 * Tip and service charge are subtracted because `Sale.total` includes them
 * (foundation/src/sales.rs:150-157) while SUBTOTAL does not; without that a tip
 * would print as a discount (the conflation PROMO-DISCOUNTS-TIP-AND-SERVICE-01
 * fixed server-side). Statutory rounding is applied at print time, never stored in
 * the total, so it cannot leak in here.
 *
 * Returns 0 when there is no read-back, when nothing was taken off, or when the
 * difference cannot be a discount (a surcharge above the total, or a difference
 * larger than the subtotal itself). Every caller treats 0 as "print no row".
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function readBackDiscountMinor(
  detail: Pick<SaleDetail, 'subtotal' | 'taxTotal' | 'tipMinor' | 'serviceChargeMinor'> | null | undefined,
  totalMinor: number,
): number {
  if (!detail || detail.subtotal == null) return 0;
  const subtotalMinor = detail.subtotal.minor_units;
  const difference =
    subtotalMinor
    + (detail.taxTotal?.minor_units ?? 0)
    + (detail.tipMinor ?? 0)
    + (detail.serviceChargeMinor ?? 0)
    - totalMinor;
  return difference > 0 && difference <= subtotalMinor ? difference : 0;
}

/**
 * Build the receipt preview for a just-completed sale from the ADR #7 read-back.
 *
 * Field-for-field what both call sites did. Two places worth a second look:
 *  - `items` pairs the cart line at index `i` with `completedSale.lines?.[i]`
 *    POSITIONALLY, and takes only that line's tax from the read-back; name, qty,
 *    unit price and line total stay the client's. So a short or absent read-back
 *    degrades to a receipt built from the cart instead of a hole, and
 *    `taxAmount` is spread conditionally so an untaxed line never carries
 *    `taxAmount: undefined`.
 *
 *    WHY POSITIONAL IS THE CORRECT KEY HERE, verified 2026-12-22 (round 98) rather
 *    than assumed: `foundation/src/sales.rs:186-195` numbers the sale lines
 *    `i + 1` while enumerating `cart.lines()`, so `line_position` IS the cart
 *    order; both readers order by it (`crates/kasirmu-core/src/db/sales_crud.rs:594`
 *    on SQLite, `crates/kasirmu-api/src/pg/sales.rs:627` on Postgres); the shell
 *    hands this function `lineItemsInCartCurrency`, which maps `lineItems` 1:1 and
 *    does not sort (`useTenderMath.ts:168-178`); and the one sort in this file is
 *    in `buildKitchenChitReceipt` (course order), which prints no tax column.
 *    Keying by SKU instead would be a REGRESSION, not a fix: a cart may legally
 *    hold the same SKU twice (different modifiers, different notes) and the
 *    read-back carries no client line id to disambiguate them, so index is the
 *    only key that cannot merge two lines.
 *
 *    The column is all-or-nothing, see RECEIPT-SHORT-READBACK-TAX-01 below: a run
 *    of taxed lines followed by untaxed ones is a column that sums short of the
 *    printed total, which is a worse lie than printing no column at all.
 *  - `subtotal` prefers the read-back but `total` never does — `total` is the
 *    authoritative `saleResult.total` with the client estimate behind it. That
 *    asymmetry is the original behaviour of BOTH copies, kept exactly as found.
 */

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleTaxIdLabel(
  marketProfile: ActiveMarketProfile | null | undefined,
): string | undefined {
  return marketProfile
    ? marketProfile.country_code === 'ID'
      ? 'NPWP'
      : marketProfile.country_code === 'SG'
      ? 'GST Reg No'
      : marketProfile.country_code === 'MY'
      ? 'SST ID'
      : marketProfile.country_code === 'AU'
      ? 'ABN'
      : marketProfile.country_code === 'GB'
      ? 'VAT Reg No'
      : marketProfile.country_code === 'US'
      ? 'EIN'
      : 'Tax ID'
    : undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function receiptPaymentsWithChange(payments: PaymentDto[]): PaymentDto[] {
  return payments.map((payment) =>
    payment.change && (payment.change.minorUnits ?? payment.change.minor_units) > 0
      ? {
          ...payment,
          amount: {
            minorUnits: (payment.amount.minorUnits ?? payment.amount.minor_units) + (payment.change.minorUnits ?? payment.change.minor_units),
            currency: payment.amount.currency,
          },
        }
      : payment,
  );
}

interface CompletedSaleItemsParams {
  cartLines: CartLine[];
  completedSale: SaleDetail | null | undefined;
  taxColumnIsComplete: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleItems({
  cartLines,
  completedSale,
  taxColumnIsComplete,
}: CompletedSaleItemsParams): PrintSalesReceiptArgs['items'] {
  return cartLines.map((line, i) => {
    const computedLine = completedSale?.lines?.[i];
    const tax = taxColumnIsComplete && computedLine?.tax_amount
      ? { minorUnits: computedLine.tax_amount.minor_units, currency: computedLine.tax_amount.currency }
      : null;
    const note = formatReceiptLineNote(line.modifiers, line.note);
    return {
      name: line.name ?? line.sku,
      quantity: line.qty,
      unitPrice: { minorUnits: line.unit_price.minor_units, currency: line.unit_price.currency },
      totalPrice: {
        minorUnits: line.unit_price.minor_units * line.qty,
        currency: line.unit_price.currency,
      },
      ...(tax ? { taxAmount: tax } : {}),
      ...(note ? { note } : {}),
    };
  });
}

interface CompletedSaleSubtotalParams {
  completedSale: SaleDetail | null | undefined;
  cartCurrency: string;
  taxExclusive: boolean;
  saleTotal: Money | null | undefined;
  fallbackTotalMinor: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleSubtotal({
  completedSale,
  cartCurrency,
  taxExclusive,
  saleTotal,
  fallbackTotalMinor,
}: CompletedSaleSubtotalParams): PrintSalesReceiptArgs['subtotal'] {
  return completedSale?.subtotal != null
    ? { minorUnits: completedSale.subtotal.minor_units, currency: cartCurrency }
    : {
        // RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01: the fallback has to agree with
        // the tax line printed below it. In the EXCLUSIVE model the paper reads
        // SUBTOTAL + TAX = TOTAL, so the subtotal is the total MINUS the tax; in
        // the INCLUSIVE model the tax sits inside the total and the subtotal IS
        // the total. The old fallback always used the total, which was wrong by
        // exactly the tax in exclusive mode.
        minorUnits:
          taxExclusive && completedSale?.taxTotal != null && completedSale.taxTotal.minor_units > 0
            ? Math.max(0, (saleTotal?.minor_units ?? fallbackTotalMinor) - completedSale.taxTotal.minor_units)
            : (saleTotal?.minor_units ?? fallbackTotalMinor),
        currency: cartCurrency,
      };
}

interface CompletedSaleChargeExtrasParams {
  completedSale: SaleDetail | null | undefined;
  cartCurrency: string;
  printedDiscountMinor: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleChargeExtras({
  completedSale,
  cartCurrency,
  printedDiscountMinor,
}: CompletedSaleChargeExtrasParams): Partial<PrintSalesReceiptArgs> {
  return {
    ...(completedSale && completedSale.taxTotal && completedSale.taxTotal.minor_units > 0
      ? { tax: { minorUnits: completedSale.taxTotal.minor_units, currency: cartCurrency } }
      : {}),
    ...(printedDiscountMinor > 0
      ? { discount: { minorUnits: printedDiscountMinor, currency: cartCurrency } }
      : {}),
    // RECEIPT-TIP-SERVICE-ROW-ABSENT-01: both are stored fields of the sale
    // (`tip_minor` / `service_charge_minor`), so they print as read — no
    // arithmetic, and they must not be folded into the discount above (that is
    // the conflation PROMO-DISCOUNTS-TIP-AND-SERVICE-01 fixed server-side).
    ...((completedSale?.tipMinor ?? 0) > 0
      ? { tip: { minorUnits: completedSale!.tipMinor!, currency: cartCurrency } }
      : {}),
    ...((completedSale?.serviceChargeMinor ?? 0) > 0
      ? { serviceCharge: { minorUnits: completedSale!.serviceChargeMinor!, currency: cartCurrency } }
      : {}),
  };
}

interface CompletedSaleTailExtrasParams {
  balanceDueMinor: number;
  cartCurrency: string;
  tableNumber: string | undefined;
  taxIdLabel: string | undefined;
  taxRegime: string | undefined;
  isInvoice: boolean;
  statutoryNumber: string | null;
  customerName: string | null | undefined;
  customerPhone: string | null | undefined;
  dueDate: string | null | undefined;
  outstandingBalance: { minorUnits: number; currency: string } | null | undefined;
  customerTaxId: string | null | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleTailExtras({
  balanceDueMinor,
  cartCurrency,
  tableNumber,
  taxIdLabel,
  taxRegime,
  isInvoice,
  statutoryNumber,
  customerName,
  customerPhone,
  dueDate,
  outstandingBalance,
  customerTaxId,
}: CompletedSaleTailExtrasParams): Partial<PrintSalesReceiptArgs> {
  return {
    ...(balanceDueMinor > 0
      ? { balanceDue: { minorUnits: balanceDueMinor, currency: cartCurrency } }
      : {}),
    ...(tableNumber ? { tableNumber } : {}),
    ...(taxIdLabel ? { taxIdLabel } : {}),
    ...(taxRegime ? { taxRegime } : {}),
    ...(isInvoice ? { isInvoice: true, documentKind: 'invoice' as const } : {}),
    ...(statutoryNumber ? { statutoryNumber } : {}),
    ...(customerName ? { customerName } : {}),
    ...(customerPhone ? { customerPhone } : {}),
    ...(dueDate ? { dueDate } : {}),
    ...(outstandingBalance ? { outstandingBalance } : {}),
    ...(customerTaxId ? { customerTaxId } : {}),
  };
}

interface CompletedSaleInvoiceDerivedParams {
  saleId: string;
  completedSale: SaleDetail | null | undefined;
  marketProfile: ActiveMarketProfile | null | undefined;
  isInvoiceProp: boolean | undefined;
  statutoryNumberProp: string | null | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleInvoiceDerived({
  saleId,
  completedSale,
  marketProfile,
  isInvoiceProp,
  statutoryNumberProp,
}: CompletedSaleInvoiceDerivedParams) {
  const isInvoice = isInvoiceProp ?? Boolean(statutoryNumberProp ?? completedSale?.statutoryNumber);
  const statutoryNumber = statutoryNumberProp ?? completedSale?.statutoryNumber ?? null;

  const taxRegime = marketProfile?.tax_regime && marketProfile.tax_regime !== 'NONE'
    ? marketProfile.tax_regime
    : undefined;

  const receiptNumber = (isInvoice && statutoryNumber) ? statutoryNumber : (completedSale?.displayCode ?? `SALE-${saleId}`);
  return { isInvoice, statutoryNumber, taxRegime, receiptNumber };
}

interface CompletedSaleBalanceDerivedParams {
  completedSale: SaleDetail | null | undefined;
  cartLines: CartLine[];
  payments: PaymentDto[];
  saleTotal: Money | null | undefined;
  fallbackTotalMinor: number;
  outstandingBalance: { minorUnits: number; currency: string } | null | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function completedSaleBalanceDerived({
  completedSale,
  cartLines,
  payments,
  saleTotal,
  fallbackTotalMinor,
  outstandingBalance,
}: CompletedSaleBalanceDerivedParams) {
  // RECEIPT-SHORT-READBACK-TAX-01 (round 99): the per-line tax column is printed
  // only when the read-back COVERS the cart. With fewer read-back lines than cart
  // lines, the covered lines used to print a tax and the rest print none, so the
  // column summed SHORT of the printed tax total while looking complete. A partial
  // column invites the customer to add it up and find the difference, so it is
  // omitted entirely and only the total tax prints.
  const readBackLineCount = completedSale?.lines?.length ?? 0;
  const taxColumnIsComplete = readBackLineCount >= cartLines.length;

  // RECEIPT-UNVERIFIED-PAYMENTS-01 (round 62): the change-add-back below makes
  // each payment row the TRADE, not the applied amount, so summing the
  // transformed rows is the tendered total. A tender short of it leaves a
  // balance the paper has to show; credit sales are excluded because their
  // shortfall is already explained by the credit-terms block.
  const receiptPayments = receiptPaymentsWithChange(payments);
  const receiptTotalMinor = saleTotal?.minor_units ?? fallbackTotalMinor;
  const tenderedMinor = receiptPayments.reduce((sum, p) => sum + (p.amount.minorUnits ?? p.amount.minor_units), 0);
  const isCreditSale =
    outstandingBalance != null || payments.some((p) => p.method.toLowerCase() === 'pay_later');
  const balanceDueMinor = isCreditSale ? 0 : Math.max(0, receiptTotalMinor - tenderedMinor);

  // RECEIPT-DISCOUNT-ROW-ABSENT-01. A discounted sale printed SUBTOTAL and TOTAL with
  // nothing between them, so the customer's paper (and the preview the cashier checks
  // against it) did not add up: 100 000 - 10 000 percent discount = TOTAL 90 000 with
  // the 10 000 unexplained. The discount is recovered by SUBTRACTION from the numbers
  // the receipt already prints, never by a second rounding of `discountPercent` — the
  // same rule CART-DISCOUNT-ROW-DOES-NOT-RECONCILE-01 (round 59) fixed in the cart
  // footer, and the reason a percent-derived amount would drift by a cent on a
  // subtotal the percentage does not divide evenly.
  //
  // tipMinor/serviceChargeMinor are subtracted because `sale.total` includes them
  // (foundation/src/sales.rs:150-157) while SUBTOTAL does not; without that the
  // difference would be a tip shown as a discount (PROMO-DISCOUNTS-TIP-AND-SERVICE-01
  // saw the same conflation server-side). Statutory rounding is NOT part of the stored
  // total, and no statutory rounding is applied at print time either
  // (Phase 0 7B: the receipt declares no rounding mode), so neither can
  // leak in here.
  const printedDiscountMinor = readBackDiscountMinor(completedSale, receiptTotalMinor);

  return { taxColumnIsComplete, receiptPayments, balanceDueMinor, printedDiscountMinor };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function buildCompletedSaleReceipt({
  saleId,
  saleTotal,
  completedSale,
  cartLines,
  cartCurrency,
  fallbackTotalMinor,
  payments,
  tableNumber,
  marketProfile,
  taxExclusive = false,
  isInvoice: isInvoiceProp,
  statutoryNumber: statutoryNumberProp,
  customerName,
  customerPhone,
  dueDate,
  outstandingBalance,
  customerTaxId,
  now,
  storeTz,
  locale = 'en-US',
}: CompletedSaleReceiptInput): PrintSalesReceiptArgs {
  const taxIdLabel = completedSaleTaxIdLabel(marketProfile);
  const { isInvoice, statutoryNumber, taxRegime, receiptNumber } = completedSaleInvoiceDerived({
    saleId,
    completedSale,
    marketProfile,
    isInvoiceProp,
    statutoryNumberProp,
  });

  const {
    taxColumnIsComplete,
    receiptPayments,
    balanceDueMinor,
    printedDiscountMinor,
  } = completedSaleBalanceDerived({
    completedSale,
    cartLines,
    payments,
    saleTotal,
    fallbackTotalMinor,
    outstandingBalance,
  });

  return {
    date: paperDateLine(now, storeTz, locale),
    receiptNumber,
    items: completedSaleItems({ cartLines, completedSale, taxColumnIsComplete }),
    // `completedSale?.` on the SUBTOTAL too, not just on `completedSale`.
    //
    // MEASURED 2026-10-09 on the tablet: a completed sale (row 01-01-261009-01-000007,
    // total 15000, status completed) showed the bare "Sale Complete" branch with NO
    // receipt preview, so the operator had nothing to print. The cause was here — the
    // read-back came back SHORT and `completedSale.subtotal` was undefined, so this
    // dereference threw. PaymentModal.tsx:849 wraps the build in a try whose catch is
    // "Receipt/KDS may not be configured - non-blocking", so the throw was swallowed,
    // `setReceiptArgs` never ran, and the modal silently fell to its no-receipt branch.
    //
    // The declared type says `subtotal: Money` is required, and the docstring above
    // claims a "short or absent read-back degrades to a receipt built from the cart" —
    // this line did not honour that. `total` and `taxTotal` were already guarded; the
    // subtotal was the one that was not. Falling back keeps the promise the type cannot
    // enforce at runtime against an IPC boundary.
    subtotal: completedSaleSubtotal({ completedSale, cartCurrency, taxExclusive, saleTotal, fallbackTotalMinor }),
    ...completedSaleChargeExtras({ completedSale, cartCurrency, printedDiscountMinor }),
    total: { minorUnits: saleTotal?.minor_units ?? fallbackTotalMinor, currency: cartCurrency },
    // PRINTED-CASH-TENDER-UNDERSTATED-01 (round 100): a caller passes the amount
    // APPLIED to the sale, and the renderer prints `CASH <amount>` directly above
    // `CHANGE: <change>` (crates/kasirmu-hal/src/drivers/receipt.rs:713-727). A
    // 47_000 bill tendered with 50_000 therefore printed `CASH 47_000` /
    // `CHANGE 3_000` — change out of a payment that does not contain it.
    //
    // The trade, not the applied amount, is what a payment line has to show, so the
    // excess is added back here: tendered === applied + change by construction
    // (useTenderMath.ts:188-195, change = tendered - total, only on the cash path).
    // Split rows and gateway sales carry `change: null` and pass through untouched,
    // and their amounts still sum to the total.
    payments: receiptPayments,
    ...completedSaleTailExtras({
      balanceDueMinor,
      cartCurrency,
      tableNumber,
      taxIdLabel,
      taxRegime,
      isInvoice,
      statutoryNumber,
      customerName,
      customerPhone,
      dueDate,
      outstandingBalance,
      customerTaxId,
    }),
  };
}

export interface PreCheckoutBillReceiptInput {
  billNumber?: string;
  cartLines: CartLine[];
  cartCurrency: string;
  subtotal: Money;
  /**
   * The amount the BILL will collect: after the discount, after the service
   * charge and the tip, and (in the exclusive tax model) after the tax. The rows
   * below exist so this number can be reached by reading, not trusting
   * (BILL-DISCOUNT-SERVICE-ROW-ABSENT-01).
   */
  total: Money;
  /** Amount taken off between `subtotal` and `total`; omitted = no row. */
  discount?: Money | null | undefined;
  /** Service charge added between `subtotal` and `total`; omitted = no row. */
  serviceCharge?: Money | null | undefined;
  /** Tip added between `subtotal` and `total`; omitted = no row. */
  tip?: Money | null | undefined;
  taxAmount?: Money | null | undefined;
  tableNumber?: string | undefined;
  customerName?: string | undefined;
  marketProfile?: ActiveMarketProfile | null | undefined;
  /** Clock seam for the printed date line; omitted = now. See paperDateLine. */
  now?: number | Date | undefined;
  /** Store's UTC offset ("+07:00"); omitted/unknown = UTC, never the device zone. */
  storeTz?: string | null | undefined;
  /** Operator locale for the printed date ("Jul 8, 2026" vs "8 Jul 2026"). */
  locale?: string | undefined;
}

/**
 * Format a pre-checkout interim bill/check for a dining table before payment is collected.
 * Produces PrintSalesReceiptArgs with an unpaid indicator and no cash tender (preventing drawer pulse).
 */

// skipcq: JS-0067 -- ES module scope, not the global scope
function preCheckoutTaxIdLabel(
  marketProfile: ActiveMarketProfile | null | undefined,
): string | undefined {
  return marketProfile
    ? marketProfile.country_code === 'ID'
      ? 'NPWP'
      : marketProfile.country_code === 'SG'
      ? 'GST Reg No'
      : 'Tax ID'
    : undefined;
}

interface PreCheckoutItemsParams {
  cartLines: CartLine[];
  cartCurrency: string;
  taxAmount: Money | null | undefined;
  perLineTax: number[] | null | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function preCheckoutItems({
  cartLines,
  cartCurrency,
  taxAmount,
  perLineTax,
}: PreCheckoutItemsParams): PrintSalesReceiptArgs['items'] {
  return cartLines.map((line, index) => {
    // BILL-LINE-TAX-EVEN-SPLIT-01: proportional to the line's own gross and
    // exactly summing to the printed tax. Dividing by the line COUNT both
    // mis-stated every line and dropped the rounding residue.
    const share = perLineTax?.[index] ?? 0;
    const lineTax = taxAmount && share > 0
      ? { minorUnits: share, currency: cartCurrency }
      : undefined;
    const note = formatReceiptLineNote(line.modifiers, line.note);
    return {
      name: line.name ?? line.sku,
      quantity: line.qty,
      unitPrice: { minorUnits: line.unit_price.minor_units, currency: line.unit_price.currency },
      totalPrice: { minorUnits: line.unit_price.minor_units * line.qty, currency: line.unit_price.currency },
      ...(lineTax ? { taxAmount: lineTax } : {}),
      ...(note ? { note } : {}),
    };
  });
}

interface PreCheckoutChargeExtrasParams {
  discountProp: Money | null | undefined;
  serviceChargeProp: Money | null | undefined;
  tipProp: Money | null | undefined;
  taxAmount: Money | null | undefined;
  cartCurrency: string;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function preCheckoutChargeExtras({
  discountProp,
  serviceChargeProp,
  tipProp,
  taxAmount,
  cartCurrency,
}: PreCheckoutChargeExtrasParams): Partial<PrintSalesReceiptArgs> {
  return {
    ...((discountProp?.minor_units ?? 0) > 0
      ? { discount: { minorUnits: discountProp!.minor_units, currency: cartCurrency } }
      : {}),
    ...(taxAmount && taxAmount.minor_units > 0
      ? { tax: { minorUnits: taxAmount.minor_units, currency: cartCurrency } }
      : {}),
    // BILL-DISCOUNT-SERVICE-ROW-ABSENT-01: the cart's `total` already contains the
    // service charge and the tip (`usePosState` adds both to the discounted
    // subtotal), so a bill that printed neither read SUBTOTAL 100 000 above
    // TOTAL 110 000 with the 10 % unexplained. Printed from the caller's stored
    // amounts, never re-derived from the percentages (round 59).
    ...((serviceChargeProp?.minor_units ?? 0) > 0
      ? { serviceCharge: { minorUnits: serviceChargeProp!.minor_units, currency: cartCurrency } }
      : {}),
    ...((tipProp?.minor_units ?? 0) > 0
      ? { tip: { minorUnits: tipProp!.minor_units, currency: cartCurrency } }
      : {}),
  };
}

interface PreCheckoutTailExtrasParams {
  tableNumber: string | undefined;
  customerName: string | undefined;
  taxIdLabel: string | undefined;
  taxRegime: string | undefined;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function preCheckoutTailExtras({
  tableNumber,
  customerName,
  taxIdLabel,
  taxRegime,
}: PreCheckoutTailExtrasParams): Partial<PrintSalesReceiptArgs> {
  return {
    ...(tableNumber ? { tableNumber } : {}),
    ...(customerName ? { customerName } : {}),
    ...(taxIdLabel ? { taxIdLabel } : {}),
    ...(taxRegime ? { taxRegime } : {}),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function buildPreCheckoutBillReceipt({
  billNumber,
  cartLines,
  cartCurrency,
  subtotal,
  total,
  discount: discountProp,
  serviceCharge: serviceChargeProp,
  tip: tipProp,
  taxAmount,
  tableNumber,
  customerName,
  marketProfile,
  now,
  storeTz,
  locale = 'en-US',
}: PreCheckoutBillReceiptInput): PrintSalesReceiptArgs {
  const taxIdLabel = preCheckoutTaxIdLabel(marketProfile);
  const taxRegime = marketProfile?.tax_regime ?? undefined;

  const perLineTax = allocateProportionally(
    taxAmount && taxAmount.minor_units > 0 ? taxAmount.minor_units : 0,
    cartLines.map((line) => line.unit_price.minor_units * line.qty),
  );

  return {
    // PAPER-DATE-NOT-STORE-DAY-01: this used to be `new Date().toISOString()`, so the
    // bill's date cell held '2026-07-05T10:00:00.000Z'. A bill is the document the
    // guest checks against the menu, so it carries a human store date.
    date: paperDateLine(now, storeTz, locale),
    receiptNumber: billNumber ?? (tableNumber ? `CHECK-${tableNumber.trim()}` : `BILL-${Date.now().toString().slice(-6)}`),
    items: preCheckoutItems({ cartLines, cartCurrency, taxAmount, perLineTax }),
    subtotal: { minorUnits: subtotal.minor_units, currency: cartCurrency },
    ...preCheckoutChargeExtras({ discountProp, serviceChargeProp, tipProp, taxAmount, cartCurrency }),
    total: { minorUnits: total.minor_units, currency: cartCurrency },
    payments: [],
    ...preCheckoutTailExtras({ tableNumber, customerName, taxIdLabel, taxRegime }),
  };
}

export interface KitchenChitReceiptInput {
  chitNumber?: string;
  cartLines: CartLine[];
  cartCurrency: string;
  tableNumber?: string | undefined;
  customerName?: string | undefined;
  printerTarget?: string | undefined;
  documentKind?: 'receipt' | 'invoice' | 'kitchen' | 'kot' | 'bar' | undefined;
  /** Clock seam for the printed date line; omitted = now. See paperDateLine. */
  now?: number | Date | undefined;
  /** Store's UTC offset ("+07:00"); omitted/unknown = UTC, never the device zone. */
  storeTz?: string | null | undefined;
  /** Operator locale for the printed date ("Jul 8, 2026" vs "8 Jul 2026"). */
  locale?: string | undefined;
}

/**
 * Determine whether a cart item represents a drink/beverage destined for the bar.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function isBeverageItem(line: CartLine): boolean {
  if (line.courseId === 'beverage' || (line.courseId as string) === 'drinks') {
    return true;
  }
  const cat = (line.category || '').toLowerCase();
  return cat.includes('beverage') || cat.includes('drink') || cat.includes('minuman') || cat.includes('bar');
}

const COURSE_SORT_ORDER: Record<string, number> = {
  appetizer: 1,
  main: 2,
  side: 3,
  dessert: 4,
  beverage: 5,
  drinks: 5,
};

/**
 * Format a kitchen order ticket (KOT / chit) for food orders sent to the kitchen.
 * Formats line items with their quantity, modifiers, course indicators, and notes.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export function buildKitchenChitReceipt({
  chitNumber,
  cartLines,
  cartCurrency,
  tableNumber,
  customerName,
  printerTarget,
  documentKind,
  now,
  storeTz,
  locale = 'en-US',
}: KitchenChitReceiptInput): PrintSalesReceiptArgs {
  const tablePart = bareTableNumber(tableNumber || '');
  const customerPart = customerName ? customerName.trim().replace(/[^a-zA-Z0-9]/g, '').slice(0, 8).toUpperCase() : '';
  const identifier = tablePart || customerPart || 'ORDER';

  const sortedLines = [...cartLines].sort((a, b) => {
    const orderA = a.courseId ? (COURSE_SORT_ORDER[a.courseId] ?? 99) : 99;
    const orderB = b.courseId ? (COURSE_SORT_ORDER[b.courseId] ?? 99) : 99;
    return orderA - orderB;
  });

  return {
    // PAPER-DATE-NOT-STORE-DAY-01, same raw-ISO cell as the bill above. A chit is
    // how the kitchen knows WHICH service the ticket belongs to, so its date has to
    // be the store's trading day too (a 00:30 order at +07:00 belongs to the new day,
    // the UTC instant it was stamped with still says the old one).
    date: paperDateLine(now, storeTz, locale),
    receiptNumber: chitNumber ?? `KOT-${identifier}-${Date.now().toString().slice(-4)}`,
    items: sortedLines.map((line) => {
      let displayName = line.name ?? line.sku;
      if (line.courseId) {
        displayName = `[${courseLabel(line.courseId)}] ${displayName}`;
      }
      if (line.coursingStatus === 'hold') {
        displayName = `[HOLD] ${displayName}`;
      }
      const note = formatReceiptLineNote(line.modifiers, line.note);
      return {
        name: displayName,
        quantity: line.qty,
        unitPrice: { minorUnits: 0, currency: cartCurrency },
        totalPrice: { minorUnits: 0, currency: cartCurrency },
        ...(note ? { note } : {}),
      };
    }),
    subtotal: { minorUnits: 0, currency: cartCurrency },
    total: { minorUnits: 0, currency: cartCurrency },
    payments: [],
    ...(tableNumber ? { tableNumber } : {}),
    ...(customerName ? { customerName } : {}),
    documentKind: documentKind ?? 'kitchen',
    printerTarget: printerTarget ?? 'kitchen',
  };
}

/** Localized paper strings for a reprint copy (ADR-74 D2). Resolved by the
 *  caller from Fluent; the printer path has no locale of its own. */
export interface ReprintReceiptLabels {
  /** Stamp printed on every reprint (`sales-history-reprint-stamp`). */
  reprintStamp: string;
  /** Line printed instead of tender rows when the breakdown is unprovable
   *  (`sales-history-reprint-tenders-unavailable`). */
  tendersUnavailableNote: string;
  /** Localized sale status (`sales-history-status-*`) for a sale that is not
   *  completed, appended to the reprint stamp. A voided sale keeps its
   *  recorded tender, so without this the copy reads as proof of a payment
   *  the void reversed. Omitted for a completed sale. */
  statusStamp?: string;
  /** Localized refunded label (`refund-status-refunded`), appended to the
   *  reprint stamp when the detail records any refunded quantity. A refund
   *  does not change the sale status -- it stays completed with its recorded
   *  tender -- so without this a fully refunded sale reprints as a normal
   *  paid receipt for money that was handed back. The builder decides from
   *  `detail.refundedQtyByLine`; the caller only supplies the word. */
  refundedStamp?: string;
}

/**
 * Methods whose tender breakdown a `SaleDetail` cannot prove, so a reprint
 * must omit tender rows rather than fabricate one full-total row
 * (REPRINT-FABRICATES-TENDER-01 / ADR-74 D2 interim, paper-only):
 *  - `split`: the recorded rows live in the `payments` table, which no IPC
 *    surface exposes yet (post-freeze read path, ADR-74 D3 — not built here);
 *    the detail carries only the `split` marker.
 *  - `pay_later` / `credit` / `open_bill`: deferred, not settled — a
 *    full-total tender row reads as paid where the original said owed, and
 *    the detail carries no outstanding balance to print instead.
 * A null/empty method (legacy rows) is unprovable for the same reason: the
 * old code printed the generic localized "Payment" label as a method.
 * Any other single recorded method keeps its one row: one tender whose
 * amount equals the total is not a fabrication.
 */
const REPRINT_UNPROVABLE_METHODS = new Set(['split', 'pay_later', 'credit', 'open_bill']);

/**
 * Build the reprint of a recorded sale from its history detail.
 *
 * Every copy carries the REPRINT stamp. When the detail cannot prove the
 * tender breakdown (see above) `payments` is empty and the copy carries the
 * unavailable line — which also keeps a fabricated CASH row from pulsing
 * the cash drawer on a reprint. Field-for-field the document
 * `SalesHistoryScreen.handleReprint` built inline before, tender rows aside.
 */

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintItems(detail: SaleDetail): PrintSalesReceiptArgs['items'] {
  return detail.lines.map((l): LineItemDto => {
    const currency = l.unit_price?.currency ?? detail.total?.currency ?? 'IDR';
    const item: LineItemDto = {
      name: l.sku,
      quantity: l.qty,
      unitPrice: { minorUnits: l.unit_price?.minor_units ?? 0, currency },
      totalPrice: { minorUnits: l.line_total?.minor_units ?? 0, currency },
    };
    if (l.tax_amount) {
      item.taxAmount = { minorUnits: l.tax_amount.minor_units, currency: l.tax_amount.currency ?? currency };
    }
    return item;
  });
}

interface ReprintChargeExtrasParams {
  detail: SaleDetail;
  reprintDiscountMinor: number;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintChargeExtras({
  detail,
  reprintDiscountMinor,
}: ReprintChargeExtrasParams): Partial<PrintSalesReceiptArgs> {
  return {
    ...((detail.taxTotal?.minor_units ?? 0) > 0
      ? { tax: { minorUnits: detail.taxTotal!.minor_units, currency: detail.total.currency } }
      : {}),
    ...(reprintDiscountMinor > 0
      ? { discount: { minorUnits: reprintDiscountMinor, currency: detail.total.currency } }
      : {}),
    // RECEIPT-TIP-SERVICE-ROW-ABSENT-01: read-back fields, printed as stored.
    ...((detail.tipMinor ?? 0) > 0
      ? { tip: { minorUnits: detail.tipMinor!, currency: detail.total.currency } }
      : {}),
    ...((detail.serviceChargeMinor ?? 0) > 0
      ? { serviceCharge: { minorUnits: detail.serviceChargeMinor!, currency: detail.total.currency } }
      : {}),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintMethod(detail: SaleDetail): string {
  return detail.paymentMethod?.trim().toLowerCase() ?? '';
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintTendersUnprovable(detail: SaleDetail): boolean {
  const method = reprintMethod(detail);
  return method === '' || REPRINT_UNPROVABLE_METHODS.has(method);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintRefundedEntries(detail: SaleDetail): [string, number][] {
  return Object.entries(detail.refundedQtyByLine ?? {}).filter(([, qty]) => qty > 0);
}

/** A refund leaves the status 'completed' and the recorded tender intact, so
 *  the not-completed arm never fires for it. When every unit came back the
 *  tender row is suppressed for the same reason as a void -- it would assert
 *  a payment that was fully reversed. A partial refund keeps the tender
 *  (part of the sale still stands and was paid) and relies on the stamp to
 *  stop the copy reading as the net paid. `isFullyRefunded` is the same
 *  definition the refund action gates on, so paper and screen cannot
 *  disagree about "fully". */
// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintFullyRefunded(detail: SaleDetail): boolean {
  const refundedEntries = reprintRefundedEntries(detail);
  return (
    refundedEntries.length > 0 &&
    isFullyRefunded(detail.lines, [
      { lines: refundedEntries.map(([sale_line_id, qty]) => ({ sale_line_id, qty })) },
    ])
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintStampText(detail: SaleDetail, labels: ReprintReceiptLabels): string {
  const statusStamp = labels.statusStamp?.trim();
  const refundedStamp =
    reprintRefundedEntries(detail).length > 0 ? labels.refundedStamp?.trim() : undefined;
  return [labels.reprintStamp, statusStamp, refundedStamp].filter(Boolean).join(' — ');
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintPayments(
  detail: SaleDetail,
  suppressPayments: boolean,
): PrintSalesReceiptArgs['payments'] {
  return suppressPayments
    ? []
    : [
        {
          method: detail.paymentMethod!,
          amount: { minorUnits: detail.total.minor_units, currency: detail.total.currency },
          change: detail.tenderedMinor !== null
            ? { minorUnits: Math.max(0, detail.tenderedMinor - detail.total.minor_units), currency: detail.total.currency }
            : null,
        },
      ];
}

interface ReprintTendersNoteParams {
  labels: ReprintReceiptLabels;
  tendersUnprovable: boolean;
  notCompleted: boolean;
  fullyRefunded: boolean;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintTendersNote({
  labels,
  tendersUnprovable,
  notCompleted,
  fullyRefunded,
}: ReprintTendersNoteParams): Partial<PrintSalesReceiptArgs> {
  // The tenders-unavailable line stays off when a status/refund stamp already
  // names why no tender row prints: those tenders are not merely unrecorded.
  return tendersUnprovable && !notCompleted && !fullyRefunded
    ? { tendersUnavailableNote: labels.tendersUnavailableNote }
    : {};
}

/** Tender rows, stamp, and the tenders-unavailable line for a reprint. A
 *  sale that is not completed (voided, pending, active, or a status this
 *  build does not recognise) must not print a tender row: the recorded
 *  method/tendered amount survive a void, so the row would assert a payment
 *  that was reversed or never settled. The status stamp names why. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintTenderExtras(
  detail: SaleDetail,
  labels: ReprintReceiptLabels,
): Pick<PrintSalesReceiptArgs, 'payments' | 'reprintStamp'> &
  Partial<Pick<PrintSalesReceiptArgs, 'tendersUnavailableNote'>> {
  const tendersUnprovable = reprintTendersUnprovable(detail);
  const notCompleted = detail.status !== 'completed';
  const fullyRefunded = reprintFullyRefunded(detail);
  return {
    payments: reprintPayments(detail, tendersUnprovable || notCompleted || fullyRefunded),
    reprintStamp: reprintStampText(detail, labels),
    ...reprintTendersNote({ labels, tendersUnprovable, notCompleted, fullyRefunded }),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function reprintTailExtras(
  detail: SaleDetail,
): Pick<PrintSalesReceiptArgs, 'fakturPajak' | 'statutoryNumber' | 'isInvoice'> {
  return {
    fakturPajak: detail.fakturPajak?.formatted ?? null,
    statutoryNumber: detail.statutoryNumber ?? null,
    isInvoice: Boolean(detail.statutoryNumber),
  };
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function buildReprintReceipt(
  detail: SaleDetail,
  labels: ReprintReceiptLabels,
): PrintSalesReceiptArgs {
  // RECEIPT-DISCOUNT-ROW-ABSENT-01: a reprint is the same customer document
  // as the original, so it must reconcile the same way. `detail.subtotal` is
  // the pre-discount sum, so without this row a reprint of a discounted sale
  // printed SUBTOTAL above a smaller TOTAL with the difference unexplained.
  const reprintDiscountMinor = readBackDiscountMinor(detail, detail.total.minor_units);
  return {
    date: detail.createdAt,
    // Phase 4: print the frozen hierarchy code, never the sale UUID.
    // `display_code` is NULL for legacy sales, so fall back to the id.
    receiptNumber: detail.displayCode ?? detail.id,
    items: reprintItems(detail),
    subtotal: { minorUnits: detail.subtotal?.minor_units ?? detail.total.minor_units, currency: detail.total.currency },
    ...reprintChargeExtras({ detail, reprintDiscountMinor }),
    total: { minorUnits: detail.total.minor_units, currency: detail.total.currency },
    ...reprintTenderExtras(detail, labels),
    ...reprintTailExtras(detail),
  };
}

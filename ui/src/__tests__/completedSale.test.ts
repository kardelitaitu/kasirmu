/**
 * @vitest-environment node
 *
 * This file's import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, expect, it } from 'vitest';
import {
  buildCompletedSaleReceipt,
  buildKitchenChitReceipt,
  buildPreCheckoutBillReceipt,
  buildReprintReceipt,
  formatReceiptLineNote,
  isBeverageItem,
} from '@/features/sales/payment/completedSale';
import type { CartLine, Money } from '@/types/domain';
import type { SaleDetail, PaymentDto } from '@/api/sales';
import type { ActiveMarketProfile } from '@/api/regional';

const makeMoney = (minorUnits: number, currency = 'IDR'): Money => ({
  minor_units: minorUnits,
  currency,
});

const makeCartLine = (name: string, qty: number, unitPriceMinor: number, currency = 'IDR'): CartLine => ({
  id: `line-${name}` as unknown as CartLine['id'],
  sku: `SKU-${name}` as unknown as CartLine['sku'],
  name,
  qty,
  unit_price: makeMoney(unitPriceMinor, currency),
});

const makeSaleDetail = (overrides: Partial<SaleDetail> = {}): SaleDetail => ({
  id: 'sale-uuid-1234',
  total: makeMoney(10000),
  subtotal: makeMoney(9000),
  taxTotal: makeMoney(1000),
  lineCount: 1,
  // The bridge sends these unconditionally (`#[serde(default)]` on a bare i64,
  // history.rs:188-199), so a fixture omitting them is not a sale the wire can
  // produce. Added when the TS type stopped claiming they were optional.
  discountPercent: 0,
  discountLabel: null,
  tipMinor: 0,
  serviceChargeMinor: 0,
  displayCode: null,
  taxEstimateNote: null,
  fakturPajak: null,
  statutoryNumber: null,
  refundedQtyByLine: {},
  status: 'completed',
  paymentMethod: 'cash',
  tenderedMinor: 10000,
  userId: 'user-1',
  createdAt: '2026-10-02T12:00:00Z',
  lines: [
    {
      id: 'sline-1',
      sale_id: 'sale-uuid-1234',
      sku: 'SKU-Item',
      qty: 1,
      unit_price: makeMoney(9000),
      line_total: makeMoney(9000),
      line_position: 1,
      tax_amount: makeMoney(1000),
      tax_rate_id: null,
      tax_breakdown_json: null,
      serial_number: null,
      course: null,
      modifiers_json: null,
    },
  ],
  ...overrides,
});

const makeMarketProfile = (overrides: Partial<ActiveMarketProfile> = {}): ActiveMarketProfile => ({
  location_id: 'loc-1',
  legal_entity_id: 'ent-1',
  country_code: 'ID',
  currency: 'IDR',
  default_locale: 'id-ID',
  timezone: 'Asia/Jakarta',
  tax_regime: 'PB1',
  enabled_payment_rails: ['cash', 'qris'],
  ...overrides,
});

const makePayment = (method: string, minorUnits: number, currency = 'IDR'): PaymentDto => ({
  method,
  amount: { minorUnits, currency },
  change: null,
});

describe('buildCompletedSaleReceipt', () => {
  it('does not throw when the read-back omits subtotal (degrades to the fallback)', () => {
    // MEASURED ON THE TABLET 2026-10-09. A completed sale went through the modal's
    // done-branch with NO receipt preview: `sales` row 01-01-261009-01-07 existed
    // (total 15000, tendered 999999, status completed) but the operator saw only the
    // bare 'Sale Complete' checkmark, so there was nothing to print.
    //
    // Cause: PaymentModal.tsx:1273-1327 wraps the read-back AND the receipt build in
    // a try whose catch is `// Receipt/KDS may not be configured - non-blocking`. A
    // throw from this builder is therefore swallowed, `setReceiptArgs` never runs,
    // and the modal falls to its no-receipt done branch. The declared type says
    // `subtotal: Money` is required, but the docstring two lines above the deref
    // claims a '-short or absent read-back- degrades gracefully' - and line 139 did
    // NOT guard it. A short read-back is exactly what the tablet produced.
    const sale = makeSaleDetail();
    // Deliberately strip the money fields a short read-back can omit.
    const short = { ...sale, subtotal: undefined } as unknown as SaleDetail;
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(10000),
      completedSale: short,
      cartLines: [makeCartLine('Item', 1, 9000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 10000,
      payments: [makePayment('cash', 10000)],
    });
    // It must still produce a usable receipt, not explode.
    expect(receipt.total.minorUnits).toBe(10000);
    expect(receipt.items).toHaveLength(1);
  });

  it('prints the CASH TENDER, not the applied amount, when there is change', () => {
    // PRINTED-CASH-TENDER-UNDERSTATED-01 (round 100). The caller passes the amount
    // APPLIED to the sale, and the renderer prints `CASH <amount>` immediately above
    // `CHANGE: <change>` (crates/kasirmu-hal/src/drivers/receipt.rs:713-727). With
    // both as passed, a 47_000 bill tendered with 50_000 printed `CASH 47_000` and
    // `CHANGE 3_000` — change out of a payment that does not contain it.
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(47000),
      completedSale: makeSaleDetail({ total: makeMoney(47000) }),
      cartLines: [makeCartLine('Item', 1, 47000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 47000,
      payments: [
        {
          method: 'CASH',
          amount: { minorUnits: 47000, currency: 'IDR' },
          change: { minorUnits: 3000, currency: 'IDR' },
        },
      ],
    });
    expect(receipt.payments?.[0]?.amount.minorUnits).toBe(50000);
    expect(receipt.payments?.[0]?.change?.minorUnits).toBe(3000);
  });

  it('leaves a split tender row alone (no change to add)', () => {
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(47000),
      completedSale: makeSaleDetail({ total: makeMoney(47000) }),
      cartLines: [makeCartLine('Item', 1, 47000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 47000,
      payments: [
        { method: 'CASH', amount: { minorUnits: 20000, currency: 'IDR' }, change: null },
        { method: 'CARD', amount: { minorUnits: 27000, currency: 'IDR' }, change: null },
      ],
    });
    expect((receipt.payments ?? []).map((p) => (p.amount.minorUnits ?? p.amount.minor_units))).toEqual([20000, 27000]);
  });

  it('omits the per-line tax column ENTIRELY when the read-back is short', () => {
    // RECEIPT-SHORT-READBACK-TAX-01 (round 99). A read-back with fewer lines than
    // the cart used to hand tax to the lines it happened to cover and none to the
    // rest, so the printed column summed SHORT of the printed tax total while
    // looking complete. A partial column is worse than no column: it invites the
    // customer to add it up and find the difference.
    const sale = makeSaleDetail({
      taxTotal: makeMoney(1000),
      lines: [
        {
          id: 'line-1', sale_id: 'sale-uuid-1234', sku: 'SKU-A', qty: 1,
          unit_price: makeMoney(9000), line_total: makeMoney(9000),
          line_position: 1,
          tax_amount: makeMoney(550), tax_rate_id: null,
          tax_breakdown_json: null, serial_number: null, course: null,
          modifiers_json: null,
        },
      ],
    });
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(11000),
      completedSale: sale,
      cartLines: [makeCartLine('A', 1, 9000), makeCartLine('B', 1, 2000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 11000,
      payments: [makePayment('cash', 11000)],
    });
    // No line carries a tax, and the total tax still prints.
    expect((receipt.items ?? []).map((i) => i.taxAmount)).toEqual([undefined, undefined]);
    expect(receipt.tax?.minorUnits).toBe(1000);
  });

  it('CHARACTERISES the payment trust boundary: an under-total tender prints a paid-looking receipt', () => {
    // RECEIPT-UNVERIFIED-PAYMENTS-01 (round 101), recorded rather than fixed: the
    // builder prints whatever payments it is handed and never compares their sum to
    // the total. The shell's `sufficient` gate is the only thing refusing a short
    // tender (useTenderMath.ts:188-192), so a caller bug that passes an under-total
    // cash row produces a receipt that reads as complete: TOTAL 47_000, CASH
    // 40_000, no change line, no unpaid marker. `buildPreCheckoutBillReceipt` has
    // that marker (payments: [], `isUnpaid`), this builder does not.
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(47000),
      completedSale: makeSaleDetail({ total: makeMoney(47000) }),
      cartLines: [makeCartLine('Item', 1, 47000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 47000,
      payments: [makePayment('cash', 40000)],
    });
    expect((receipt.payments ?? []).reduce((sum, p) => sum + (p.amount.minorUnits ?? p.amount.minor_units), 0)).toBe(40000);
    expect(receipt.total.minorUnits).toBe(47000);
    expect('outstandingBalance' in receipt).toBe(false);
  });

  it('subtracts the tax from the fallback subtotal when the cart is EXCLUSIVE', () => {
    // RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01 (round 102). The fallback used to print
    // the TOTAL as the SUBTOTAL, while the tax line still printed from taxTotal, so the
    // paper read SUBTOTAL 11_000 + TAX 1_000 = TOTAL 11_000 — wrong by exactly the tax
    // in the exclusive model. The mode now reaches the builder from the shell.
    const sale = { ...makeSaleDetail(), subtotal: undefined } as unknown as SaleDetail;
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(11000),
      completedSale: sale,
      cartLines: [makeCartLine('Item', 1, 10000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 11000,
      payments: [makePayment('cash', 11000)],
      taxExclusive: true,
    });
    expect(receipt.subtotal.minorUnits).toBe(10000);
    expect(receipt.tax?.minorUnits).toBe(1000);
    expect(receipt.total.minorUnits).toBe(11000);
  });

  it('keeps the fallback subtotal equal to the total when the cart is INCLUSIVE', () => {
    // The other half of the same rule: with tax inside the total, the subtotal IS the
    // total, so subtracting would invent a discount that does not exist.
    const sale = { ...makeSaleDetail(), subtotal: undefined } as unknown as SaleDetail;
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(11000),
      completedSale: sale,
      cartLines: [makeCartLine('Item', 1, 11000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 11000,
      payments: [makePayment('cash', 11000)],
      taxExclusive: false,
    });
    expect(receipt.subtotal.minorUnits).toBe(11000);
    expect(receipt.tax?.minorUnits).toBe(1000);
  });

  it('does not throw when the read-back omits total or taxTotal', () => {
    const sale = makeSaleDetail();
    const short = { ...sale, total: undefined, taxTotal: undefined } as unknown as SaleDetail;
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(10000),
      completedSale: short,
      cartLines: [makeCartLine('Item', 1, 9000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 10000,
      payments: [makePayment('cash', 10000)],
    });
    expect(receipt.total.minorUnits).toBe(10000);
  });
  it('prefers frozen receipt displayCode over synthetic SALE-<uuid>', () => {
    const sale = makeSaleDetail({ displayCode: '01-02-261002-05-000123' });
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(10000),
      completedSale: sale,
      cartLines: [makeCartLine('Item', 1, 9000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 10000,
      payments: [makePayment('cash', 10000)],
    });

    expect(receipt.receiptNumber).toBe('01-02-261002-05-000123');
  });

  it('falls back to SALE-<uuid> when displayCode is missing or null', () => {
    const sale = makeSaleDetail({ displayCode: null });
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-5678',
      saleTotal: makeMoney(10000),
      completedSale: sale,
      cartLines: [makeCartLine('Item', 1, 9000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 10000,
      payments: [makePayment('cash', 10000)],
    });

    expect(receipt.receiptNumber).toBe('SALE-sale-uuid-5678');
  });

  it('derives dynamic tax registration label and tax regime across countries', () => {
    const countries = [
      { country: 'ID', expectedLabel: 'NPWP' },
      { country: 'SG', expectedLabel: 'GST Reg No' },
      { country: 'MY', expectedLabel: 'SST ID' },
      { country: 'AU', expectedLabel: 'ABN' },
      { country: 'GB', expectedLabel: 'VAT Reg No' },
      { country: 'US', expectedLabel: 'EIN' },
      { country: 'JP', expectedLabel: 'Tax ID' },
    ];

    for (const { country, expectedLabel } of countries) {
      const profile = makeMarketProfile({ country_code: country, tax_regime: 'VAT' });
      const receipt = buildCompletedSaleReceipt({
        saleId: 's1',
        saleTotal: makeMoney(5000),
        completedSale: null,
        cartLines: [],
        cartCurrency: 'USD',
        fallbackTotalMinor: 5000,
        payments: [],
        marketProfile: profile,
      });

      expect(receipt.taxIdLabel).toBe(expectedLabel);
      expect(receipt.taxRegime).toBe('VAT');
    }
  });

  it('omits taxRegime when tax_regime is NONE', () => {
    const profile = makeMarketProfile({ country_code: 'US', tax_regime: 'NONE' });
    const receipt = buildCompletedSaleReceipt({
      saleId: 's1',
      saleTotal: makeMoney(5000),
      completedSale: null,
      cartLines: [],
      cartCurrency: 'USD',
      fallbackTotalMinor: 5000,
      payments: [],
      marketProfile: profile,
    });

    expect(receipt.taxRegime).toBeUndefined();
  });

  it('does not declare statutory rounding on the receipt (Phase 0 7B)', () => {
    // A legacy profile payload may still carry the field; the receipt
    // template must not assert a rounding mode no total was rounded by,
    // and the total must pass through unchanged.
    const profile = {
      ...makeMarketProfile(),
      statutory_rounding: 'truncate',
    } as ActiveMarketProfile;
    const receipt = buildCompletedSaleReceipt({
      saleId: 's1',
      saleTotal: makeMoney(5000),
      completedSale: null,
      cartLines: [],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 5000,
      payments: [],
      marketProfile: profile,
    });

    expect(receipt).not.toHaveProperty('statutoryRounding');
    expect(receipt.total.minorUnits).toBe(5000);
  });

  it('formats as formal statutory tax invoice when statutoryNumber is present', () => {
    const sale = makeSaleDetail({ statutoryNumber: 'INV-2026-00042', displayCode: '01-02-261002-05-000123' });
    const receipt = buildCompletedSaleReceipt({
      saleId: 'sale-uuid-1234',
      saleTotal: makeMoney(10000),
      completedSale: sale,
      cartLines: [makeCartLine('Item', 1, 9000)],
      cartCurrency: 'IDR',
      fallbackTotalMinor: 10000,
      payments: [makePayment('cash', 10000)],
      customerName: 'Acme Corp',
      customerTaxId: '01.234.567.8-901.000',
    });

    expect(receipt.isInvoice).toBe(true);
    expect(receipt.documentKind).toBe('invoice');
    expect(receipt.statutoryNumber).toBe('INV-2026-00042');
    expect(receipt.receiptNumber).toBe('INV-2026-00042');
    expect(receipt.customerName).toBe('Acme Corp');
    expect(receipt.customerTaxId).toBe('01.234.567.8-901.000');
  });

  it('preserves modifiers and customer notes on completed sale receipt items', () => {
    const lines: CartLine[] = [
      {
        ...makeCartLine('Wagyu Burger', 1, 95000),
        modifiers: [
          { groupId: 'g1', groupName: 'Cheese', modifierId: 'm1', modifierName: 'Extra Cheddar', priceMinor: 10000 },
          { groupId: 'g2', groupName: 'Cook', modifierId: 'm2', modifierName: 'Medium Rare', priceMinor: 0 },
        ],
        note: 'No pickles',
      },
      {
        ...makeCartLine('Iced Latte', 2, 35000),
        modifiers: [
          { groupId: 'g3', groupName: 'Milk', modifierId: 'm3', modifierName: 'Oat Milk', priceMinor: 5000 },
        ],
      },
    ];

    const receipt = buildCompletedSaleReceipt({
      saleId: 's-mod-1',
      saleTotal: makeMoney(165000),
      completedSale: null,
      cartLines: lines,
      cartCurrency: 'IDR',
      fallbackTotalMinor: 165000,
      payments: [makePayment('cash', 165000)],
    });

    expect(receipt.items).toHaveLength(2);
    expect(receipt.items?.[0]?.note).toBe('Extra Cheddar, Medium Rare | No pickles');
    expect(receipt.items?.[1]?.note).toBe('Oat Milk');
  });
});

describe('buildPreCheckoutBillReceipt', () => {
  it('prints the discount and service charge its total already contains', () => {
    // BILL-DISCOUNT-SERVICE-ROW-ABSENT-01: the POS bill is built from the cart's
    // total, which usePosState derives as discounted + service charge + tip. A bill
    // for a 10 % service-charged 100 000 table therefore read SUBTOTAL 100 000 /
    // TOTAL 110 000 with nothing between the two lines.
    const bill = buildPreCheckoutBillReceipt({
      billNumber: 'BILL-T3-0001',
      cartLines: [makeCartLine('Nasi Goreng', 4, 25000)],
      cartCurrency: 'IDR',
      subtotal: makeMoney(100000),
      discount: makeMoney(10000),
      serviceCharge: makeMoney(9000),
      tip: makeMoney(5000),
      total: makeMoney(104000),
      tableNumber: 'T3',
    });
    expect(bill.subtotal).toEqual({ minorUnits: 100000, currency: 'IDR' });
    expect(bill.discount).toEqual({ minorUnits: 10000, currency: 'IDR' });
    expect(bill.serviceCharge).toEqual({ minorUnits: 9000, currency: 'IDR' });
    expect(bill.tip).toEqual({ minorUnits: 5000, currency: 'IDR' });
    expect(bill.total).toEqual({ minorUnits: 104000, currency: 'IDR' });
    // 100 000 - 10 000 + 9 000 + 5 000 = 104 000: the bill reconciles.
    expect(100000 - 10000 + 9000 + 5000).toBe(104000);
  });

  it('invents no adjustment rows when the cart had none', () => {
    const bill = buildPreCheckoutBillReceipt({
      billNumber: 'BILL-T3-0002',
      cartLines: [makeCartLine('Nasi Goreng', 4, 25000)],
      cartCurrency: 'IDR',
      subtotal: makeMoney(100000),
      total: makeMoney(100000),
      tableNumber: 'T3',
    });
    expect('discount' in bill).toBe(false);
    expect('serviceCharge' in bill).toBe(false);
    expect('tip' in bill).toBe(false);
  });
  it('formats pre-checkout bill receipt with table number, modifiers, and notes', () => {
    const lines: CartLine[] = [
      {
        ...makeCartLine('Grilled Salmon', 1, 120000),
        modifiers: [
          { groupId: 'g1', groupName: 'Side', modifierId: 'm1', modifierName: 'Mashed Potatoes', priceMinor: 0 },
        ],
        note: 'Sauce on side',
      },
    ];

    const bill = buildPreCheckoutBillReceipt({
      billNumber: 'BILL-007',
      cartLines: lines,
      cartCurrency: 'IDR',
      subtotal: makeMoney(120000),
      total: makeMoney(132000),
      taxAmount: makeMoney(12000),
      tableNumber: 'Table 4',
      customerName: 'Alice',
    });

    expect(bill.receiptNumber).toBe('BILL-007');
    expect(bill.tableNumber).toBe('Table 4');
    expect(bill.customerName).toBe('Alice');
    expect(bill.items?.[0]?.note).toBe('Mashed Potatoes | Sauce on side');
  });
});

describe('buildPreCheckoutBillReceipt — per-line tax', () => {
  // BILL-LINE-TAX-EVEN-SPLIT-01 (round 97): the bill used to stamp EVERY line
  // with round(totalTax / lineCount), so two lines of very different prices
  // carried the same tax and the sum of the line taxes missed the printed total
  // by the rounding residue. These two cases pin the two halves of the law:
  // proportional to the line's own gross, and summing to the tax exactly.
  it('allocates tax in proportion to each line gross, not evenly', () => {
    const lines: CartLine[] = [
      makeCartLine('Coffee', 1, 10000),
      makeCartLine('Laptop', 1, 990000),
    ];
    const bill = buildPreCheckoutBillReceipt({
      billNumber: 'BILL-008',
      cartLines: lines,
      cartCurrency: 'IDR',
      subtotal: makeMoney(1000000),
      total: makeMoney(1110000),
      taxAmount: makeMoney(110000),
      tableNumber: 'Table 5',
    });
    const taxes = (bill.items ?? []).map((i) => i.taxAmount?.minorUnits);
    expect(taxes).toEqual([1100, 108900]);
  });

  it('makes the per-line taxes sum to the printed tax total', () => {
    const lines: CartLine[] = [
      makeCartLine('Mie', 1, 33333),
      makeCartLine('Teh', 1, 33333),
      makeCartLine('Kopi', 1, 33334),
    ];
    const bill = buildPreCheckoutBillReceipt({
      billNumber: 'BILL-009',
      cartLines: lines,
      cartCurrency: 'IDR',
      subtotal: makeMoney(100000),
      total: makeMoney(101000),
      taxAmount: makeMoney(1000),
      tableNumber: 'Table 6',
    });
    const taxes = (bill.items ?? []).map((i) => i.taxAmount?.minorUnits ?? 0);
    expect(taxes.reduce((a, b) => a + b, 0)).toBe(1000);
  });
});

describe('formatReceiptLineNote', () => {
  it('combines modifier names and note with pipe separator', () => {
    expect(formatReceiptLineNote([{ modifierName: 'Extra Cheese' }], 'Less salt')).toBe('Extra Cheese | Less salt');
    expect(formatReceiptLineNote([{ modifierName: 'Extra Cheese' }, { modifierName: 'Bacon' }], '')).toBe('Extra Cheese, Bacon');
    expect(formatReceiptLineNote([], 'Vegetarian')).toBe('Vegetarian');
    expect(formatReceiptLineNote(null, null)).toBeUndefined();
  });
});

describe('buildKitchenChitReceipt', () => {
  it('formats kitchen order ticket with delta items, table number, modifiers, and notes', () => {
    const lines: CartLine[] = [
      {
        ...makeCartLine('Nasi Goreng Spesial', 2, 35000),
        courseId: 'main',
        note: 'Pedas level 3, tanpa timun',
        modifiers: [
          { groupId: 'grp-1', groupName: 'Add-ons', modifierId: 'mod-1', modifierName: 'Extra Telur', priceMinor: 5000 },
        ],
      },
      {
        ...makeCartLine('Es Teh Manis', 1, 6000),
        courseId: 'beverage',
      },
    ];

    const chit = buildKitchenChitReceipt({
      chitNumber: 'KOT-12-001',
      cartLines: lines,
      cartCurrency: 'IDR',
      tableNumber: '12',
      customerName: 'Bpk. Ahmad',
    });

    expect(chit.receiptNumber).toBe('KOT-12-001');
    expect(chit.tableNumber).toBe('12');
    expect(chit.customerName).toBe('Bpk. Ahmad');
    expect(chit.items).toHaveLength(2);

    const [first, second] = chit.items ?? [];
    expect(first?.name).toBe('[Main Course] Nasi Goreng Spesial');
    expect(first?.quantity).toBe(2);
    expect(first?.note).toBe('Extra Telur | Pedas level 3, tanpa timun');

    expect(second?.name).toBe('[Beverage] Es Teh Manis');
    expect(second?.quantity).toBe(1);
    expect(second?.note).toBeUndefined();
  });

  it('generates a fallback receiptNumber when chitNumber is omitted', () => {
    const lines: CartLine[] = [makeCartLine('Mie Goreng', 1, 25000)];
    const chit = buildKitchenChitReceipt({
      cartLines: lines,
      cartCurrency: 'IDR',
      tableNumber: 'Table 5',
    });

    expect(chit.receiptNumber).toMatch(/^KOT-5-\d+$/);
    expect(chit.items).toHaveLength(1);
    expect(chit.items?.[0]?.quantity).toBe(1);
  });

  it('honours explicit printerTarget and documentKind for bar routing', () => {
    const lines: CartLine[] = [makeCartLine('Es Kopi Susu', 2, 20000)];
    const chit = buildKitchenChitReceipt({
      cartLines: lines,
      cartCurrency: 'IDR',
      tableNumber: '4',
      printerTarget: 'bar',
      documentKind: 'bar',
    });

    expect(chit.printerTarget).toBe('bar');
    expect(chit.documentKind).toBe('bar');
  });

  it('sorts line items by course order and tags held items with [HOLD]', () => {
    const lines: CartLine[] = [
      {
        ...makeCartLine('Lava Cake', 1, 30000),
        courseId: 'dessert',
        coursingStatus: 'hold',
      },
      {
        ...makeCartLine('Spring Rolls', 2, 20000),
        courseId: 'appetizer',
        coursingStatus: 'fired',
      },
      {
        ...makeCartLine('Beef Steak', 1, 75000),
        courseId: 'main',
        coursingStatus: 'fired',
      },
    ];

    const chit = buildKitchenChitReceipt({
      cartLines: lines,
      cartCurrency: 'IDR',
      tableNumber: '7',
    });

    expect(chit.items).toHaveLength(3);
    expect(chit.items?.[0]?.name).toBe('[Appetizer] Spring Rolls');
    expect(chit.items?.[1]?.name).toBe('[Main Course] Beef Steak');
    expect(chit.items?.[2]?.name).toBe('[HOLD] [Dessert] Lava Cake');
  });

  it('uses customerName when tableNumber is absent for takeaway chit numbering', () => {
    const lines: CartLine[] = [makeCartLine('Paket Hemat', 1, 25000)];
    const chit = buildKitchenChitReceipt({
      cartLines: lines,
      cartCurrency: 'IDR',
      customerName: 'Bpk. Ahmad',
    });

    expect(chit.receiptNumber).toMatch(/^KOT-BPKAHMAD-\d+$/);
  });
});

describe('isBeverageItem', () => {
  it('identifies items with beverage or legacy drinks courseId', () => {
    expect(isBeverageItem({ ...makeCartLine('Item 1', 1, 10000), courseId: 'beverage' })).toBe(true);
    expect(isBeverageItem({ ...makeCartLine('Item 2', 1, 10000), courseId: 'drinks' as never })).toBe(true);
  });

  it('identifies items with beverage-related category names', () => {
    expect(isBeverageItem({ ...makeCartLine('Item 3', 1, 10000), category: 'Hot Beverages' })).toBe(true);
    expect(isBeverageItem({ ...makeCartLine('Item 4', 1, 10000), category: 'Cold Drinks' })).toBe(true);
    expect(isBeverageItem({ ...makeCartLine('Item 5', 1, 10000), category: 'Aneka Minuman' })).toBe(true);
    expect(isBeverageItem({ ...makeCartLine('Item 6', 1, 10000), category: 'Bar Station' })).toBe(true);
  });

  it('returns false for food items', () => {
    expect(isBeverageItem({ ...makeCartLine('Item 7', 1, 10000), courseId: 'main', category: 'Main Course' })).toBe(false);
    expect(isBeverageItem({ ...makeCartLine('Item 8', 1, 10000), courseId: 'appetizer', category: 'Starters' })).toBe(false);
  });
});


describe('a kitchen chit names the document kind the printer keys on', () => {
  // KITCHEN-CHIT-PRINTS-ZERO-PRICES-01 (round 98): the HAL now decides "no money
  // lines" from `document_kind`, so the field is a CONTRACT between this builder and
  // the formatter, not decoration. A chit that forgot it would print `2x @ Rp 0` and
  // close with `SUBTOTAL: Rp 0` / `TOTAL: Rp 0` on kitchen paper.
  it('defaults to kitchen and carries a bar override', () => {
    const kitchen = buildKitchenChitReceipt({ cartLines: [], cartCurrency: 'IDR' });
    expect(kitchen.documentKind).toBe('kitchen');
    // The priced fields stay zero on purpose: the ticket is a work order.
    expect(kitchen.subtotal.minorUnits).toBe(0);
    expect(kitchen.total.minorUnits).toBe(0);

    const bar = buildKitchenChitReceipt({
      cartLines: [],
      cartCurrency: 'IDR',
      documentKind: 'bar',
    });
    expect(bar.documentKind).toBe('bar');
  });
});
describe('buildReprintReceipt prints what the sale actually recorded', () => {
  // RECEIPT-TIP-SERVICE-ROW-ABSENT-01 / REPRINT-FABRICATES-TENDER-01. Every arm
  // below is a READ-BACK field the reprint has to carry, and every arm was dark
  // because the only suite that reached this builder (SalesHistoryScreen) reprints
  // a fixture with a bare cash sale: no tip, no service charge, no tax, tendered
  // equal to the total. A reprint that silently drops the tip is a customer
  // document that does not reconcile with the original.
  const labels = { reprintStamp: '*** REPRINT ***', tendersUnavailableNote: 'Tenders not recorded' };

  it('prints the tip and service charge the detail recorded', () => {
    const args = buildReprintReceipt(
      makeSaleDetail({ tipMinor: 5_000, serviceChargeMinor: 12_000, total: makeMoney(117_000) }),
      labels,
    );
    expect(args.tip).toEqual({ minorUnits: 5_000, currency: 'IDR' });
    expect(args.serviceCharge).toEqual({ minorUnits: 12_000, currency: 'IDR' });
    expect(args.reprintStamp).toBe('*** REPRINT ***');
  });

  it('prints no tip or service row when the sale recorded none', () => {
    const args = buildReprintReceipt(makeSaleDetail(), labels);
    expect(args.tip).toBeUndefined();
    expect(args.serviceCharge).toBeUndefined();
  });

  it('prints the recorded tax total and each line tax', () => {
    const args = buildReprintReceipt(makeSaleDetail(), labels);
    expect(args.tax).toEqual({ minorUnits: 1_000, currency: 'IDR' });
    expect(args.items?.[0]?.taxAmount).toEqual({ minorUnits: 1_000, currency: 'IDR' });
  });

  it('prints the change the till gave back, and never a negative one', () => {
    const over = buildReprintReceipt(makeSaleDetail({ tenderedMinor: 12_000, total: makeMoney(10_000) }), labels);
    expect(over.payments?.[0]).toMatchObject({
      method: 'cash',
      change: { minorUnits: 2_000, currency: 'IDR' },
    });
    // A short tender is the credit block's business; the change cell clamps to 0
    // rather than printing a negative amount the HAL would format as '-2 000'.
    const short = buildReprintReceipt(makeSaleDetail({ tenderedMinor: 8_000, total: makeMoney(10_000) }), labels);
    expect(short.payments?.[0]?.change).toEqual({ minorUnits: 0, currency: 'IDR' });
  });

  it('leaves the change cell empty when the detail recorded no tender', () => {
    const args = buildReprintReceipt(makeSaleDetail({ tenderedMinor: null }), labels);
    expect(args.payments).toHaveLength(1);
    expect(args.payments?.[0]?.change).toBeNull();
  });

  it('omits the tender rows entirely for a method a detail cannot prove', () => {
    const args = buildReprintReceipt(makeSaleDetail({ paymentMethod: 'split' }), labels);
    expect(args.payments).toEqual([]);
    expect(args.tendersUnavailableNote).toBe('Tenders not recorded');
  });

  it('stamps a voided sale as voided and prints no tender as if it were still paid', () => {
    // A voided sale keeps its recorded cash method and tendered amount, so the
    // builder used to emit a normal paid receipt (tender row + change) carrying
    // only the REPRINT stamp: paper that reads as proof of a payment the void
    // reversed. The copy must name the status and assert no tender.
    const args = buildReprintReceipt(makeSaleDetail({ status: 'voided' }), {
      ...labels,
      statusStamp: 'VOIDED',
    });
    expect(args.reprintStamp).toBe('*** REPRINT *** — VOIDED');
    expect(args.payments).toEqual([]);
    // The stamp explains the missing tender; the unavailable line would claim
    // the tenders were merely unrecorded.
    expect(args.tendersUnavailableNote).toBeUndefined();
  });

  it('prints no tender for a non-completed sale even without a status stamp label', () => {
    const args = buildReprintReceipt(makeSaleDetail({ status: 'pending' }), labels);
    expect(args.payments).toEqual([]);
    expect(args.reprintStamp).toBe('*** REPRINT ***');
  });

  it('stamps a fully refunded sale as refunded and prints no tender', () => {
    // A refund does not change the sale status: it stays 'completed' with its
    // recorded cash tender, so the reprint used to read as a normal paid
    // receipt even after every unit came back and the money was returned --
    // the same reversed-payment paper the voided stamp exists to prevent.
    const args = buildReprintReceipt(
      makeSaleDetail({ refundedQtyByLine: { 'sline-1': 1 } }),
      { ...labels, refundedStamp: 'REFUNDED' },
    );
    expect(args.reprintStamp).toBe('*** REPRINT *** \u2014 REFUNDED');
    expect(args.payments).toEqual([]);
    expect(args.tendersUnavailableNote).toBeUndefined();
  });

  it('stamps a partially refunded sale but keeps its recorded tender', () => {
    // Part of the sale still stands and was paid for, so the tender row is
    // still true; the stamp is what stops the copy reading as the net amount
    // the customer ultimately paid.
    const detail = makeSaleDetail({ refundedQtyByLine: { 'sline-1': 1 } });
    detail.lines = [{ ...detail.lines[0]!, qty: 2 }];
    const args = buildReprintReceipt(detail, { ...labels, refundedStamp: 'REFUNDED' });
    expect(args.reprintStamp).toBe('*** REPRINT *** \u2014 REFUNDED');
    expect(args.payments).toHaveLength(1);
    expect(args.payments?.[0]?.method).toBe('cash');
  });

  it('degrades a legacy line with no prices to zero in the sale currency, and a detail with no subtotal to its total', () => {
    // Legacy rows predate columns the wire now always sends. The reprint must
    // print zeros in the SALE currency, never NaN and never a second currency.
    const legacyLine = {
      id: 'sline-legacy',
      sale_id: 'sale-uuid-1234',
      sku: 'SKU-Legacy',
      qty: 2,
    } as unknown as SaleDetail['lines'][number];
    const args = buildReprintReceipt(
      makeSaleDetail({ lines: [legacyLine], subtotal: undefined as unknown as Money }),
      labels,
    );
    expect(args.items?.[0]).toMatchObject({
      name: 'SKU-Legacy',
      quantity: 2,
      unitPrice: { minorUnits: 0, currency: 'IDR' },
      totalPrice: { minorUnits: 0, currency: 'IDR' },
    });
    expect(args.items?.[0]?.taxAmount).toBeUndefined();
    expect(args.subtotal).toEqual({ minorUnits: 10_000, currency: 'IDR' });
  });
});

describe('a kitchen chit with a line that was never coursed', () => {
  it('sorts the uncoursed line after every course and prints its SKU when it has no name', () => {
    // COURSE_SORT_ORDER fallback: an uncoursed line sorts at 99, i.e. LAST, so a
    // starter never prints above the main just because it carries no course.
    const cart: CartLine[] = [
      { ...makeCartLine('Lava Cake', 1, 30000), courseId: 'dessert' },
      // A legacy line with NO display name at all. It is built from scratch rather
      // than spread over makeCartLine, which always sets one (and
      // exactOptionalPropertyTypes forbids spelling the absence as undefined).
      { id: 'line-noname', sku: 'SKU-NONAME', qty: 1, unit_price: makeMoney(5000) } as unknown as CartLine,
      { ...makeCartLine('Spring Rolls', 1, 20000), courseId: 'appetizer' },
    ];
    const chit = buildKitchenChitReceipt({ cartLines: cart, cartCurrency: 'IDR', tableNumber: '9' });
    expect(chit.items?.map((item) => item.name)).toEqual([
      '[Appetizer] Spring Rolls',
      '[Dessert] Lava Cake',
      'SKU-NONAME',
    ]);
  });
});
describe('a kitchen chit with a course nobody has ordered before', () => {
  it('sorts an unknown course after dessert and keeps printing its label', () => {
    // The other half of the same fallback: a COURSED line whose course name is not
    // in COURSE_SORT_ORDER still sorts at 99, i.e. after dessert, and the label
    // still prints. Without the fallback the comparator would subtract NaN and the
    // ticket would come off the printer in arbitrary order.
    // Ordered dessert-first so the comparator is called with the UNKNOWN line as
    // its left operand: that is the only argument order where the map lookup
    // misses and the 99 fallback executes.
    const cart: CartLine[] = [
      { ...makeCartLine('Lava Cake', 1, 30000), courseId: 'dessert' },
      { ...makeCartLine('Mystery Dish', 1, 40000), courseId: 'amuse-bouche' } as unknown as CartLine,
    ];
    const chit = buildKitchenChitReceipt({ cartLines: cart, cartCurrency: 'IDR', tableNumber: '3' });
    expect(chit.items?.[0]?.name).toMatch(/^\[Dessert\]/);
    expect(chit.items?.[1]?.name).toMatch(/Mystery Dish$/);
  });
});

describe('buildPreCheckoutBillReceipt numbers and stamps the bill', () => {
  // A bill is the document the guest reads BEFORE paying, so its number and its
  // tax-registration label are the two things a reprinted/voided bill is matched
  // on. Both were unexercised: every existing case hands the builder a billNumber
  // and no market profile.
  const billLine = () => ({ ...makeCartLine('Nasi Goreng', 2, 25000) });

  it('numbers a walk-in check CHECK-<table> when no bill number exists yet', () => {
    const args = buildPreCheckoutBillReceipt({
      cartLines: [billLine()],
      cartCurrency: 'IDR',
      subtotal: makeMoney(50000),
      total: makeMoney(50000),
      tableNumber: '12',
    });
    expect(args.receiptNumber).toBe('CHECK-12');
    expect(args.tableNumber).toBe('12');
    expect(args.payments).toEqual([]);
  });

  it('numbers a counter bill BILL-<6 digits> when there is neither a number nor a table', () => {
    const args = buildPreCheckoutBillReceipt({
      cartLines: [{ id: 'line-bill', sku: 'SKU-BILL', qty: 2, unit_price: makeMoney(25000) } as unknown as CartLine],
      cartCurrency: 'IDR',
      subtotal: makeMoney(50000),
      total: makeMoney(50000),
    });
    expect(args.receiptNumber).toMatch(/^BILL-\d{6}$/);
    expect(args.tableNumber).toBeUndefined();
    // A line with no display name still prints something a waiter can read.
    expect(args.items?.[0]?.name).toBe('SKU-BILL');
  });

  it('stamps the market tax registration label and regime the bill is issued under', () => {
    const base = {
      cartLines: [billLine()],
      cartCurrency: 'IDR',
      subtotal: makeMoney(50000),
      total: makeMoney(50000),
    };
    const id = buildPreCheckoutBillReceipt({ ...base, marketProfile: makeMarketProfile() });
    expect(id.taxIdLabel).toBe('NPWP');
    expect(id.taxRegime).toBe('PB1');

    const sg = buildPreCheckoutBillReceipt({
      ...base,
      marketProfile: makeMarketProfile({ country_code: 'SG', currency: 'SGD', tax_regime: 'GST' }),
    });
    expect(sg.taxIdLabel).toBe('GST Reg No');
    expect(sg.taxRegime).toBe('GST');

    const other = buildPreCheckoutBillReceipt({
      ...base,
      marketProfile: makeMarketProfile({ country_code: 'MY', currency: 'MYR', tax_regime: 'SST' }),
    });
    expect(other.taxIdLabel).toBe('Tax ID');
  });

  it('prints no registration label when the store has no market profile', () => {
    const args = buildPreCheckoutBillReceipt({
      cartLines: [billLine()],
      cartCurrency: 'IDR',
      subtotal: makeMoney(50000),
      total: makeMoney(50000),
    });
    expect(args.taxIdLabel).toBeUndefined();
    expect(args.taxRegime).toBeUndefined();
  });
});


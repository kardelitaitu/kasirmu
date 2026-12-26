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
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';
import type { CartId } from '@/types/domain';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

// onReceiptPrinted subscribes through @tauri-apps/api/event rather than
// loggedInvoke. The factory reads listenMock only when listen() is called, so
// the hoisted vi.mock stays safe with a plain const declaration.
const listenMock = vi.fn();
vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

import {
  startSaleScoped,
  addLineScoped,
  completeSaleScoped,
  previewPromotedTotalScoped,
  holdCartScoped,
  voidSaleScoped,
  processRefundScoped,
  listSalesScoped,
  getSaleScoped,
  listHeldCartsScoped,
  getCartDeductionLocationScoped,
  setLineCourseScoped,
  overrideCartDeductionLocation,
  listOpenBillsScoped,
  getHeldCartScoped,
  deleteHeldCartScoped,
  lookupSaleByReceiptBarcodeScoped,
  listRefundsScoped,
  exportDailySummaryScoped,
  exportSalesByHourScoped,
  exportEodReportScoped,
  stampFakturPajakScoped,
  createFakturPenggantiScoped,
  issueTaxInvoiceScoped,
  getSaleStatutoryNumberScoped,
  onReceiptPrinted,
} from '@/api/sales';

describe('sales.ts API contract', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('startSaleScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ saleId: 's1', cartId: 'c1' });
    await startSaleScoped('tok', { currency: 'IDR' });
    expect(mockInvoke).toHaveBeenCalledWith('start_sale_scoped', { sessionToken: 'tok', args: { currency: 'IDR' } });
  });

  it('addLineScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ lineId: 'l1' });
    await addLineScoped('tok', { cartId: 'c1' as CartId, sku: 'SKU-1', qty: 1, unitPriceMinor: 1000 });
    expect(mockInvoke).toHaveBeenCalledWith('add_line_scoped', { sessionToken: 'tok', args: { cartId: 'c1', sku: 'SKU-1', qty: 1, unitPriceMinor: 1000 } });
  });

  // FRONTEND-03: the line's own currency must cross the IPC boundary so
  // the backend can enforce it against the cart currency.
  it('addLineScoped passes unitPriceCurrency through to the backend', async () => {
    mockInvoke.mockResolvedValue({ lineId: 'l1' });
    await addLineScoped('tok', { cartId: 'c1' as CartId, sku: 'SKU-1', qty: 1, unitPriceMinor: 1000, unitPriceCurrency: 'EUR' });
    expect(mockInvoke).toHaveBeenCalledWith('add_line_scoped', { sessionToken: 'tok', args: { cartId: 'c1', sku: 'SKU-1', qty: 1, unitPriceMinor: 1000, unitPriceCurrency: 'EUR' } });
  });

  // Restaurant coursing: the checkout push carries the assignment so
  // `sale_lines.course` reaches the KDS fan-out.
  it('addLineScoped passes course through to the backend', async () => {
    mockInvoke.mockResolvedValue({ lineId: 'l1' });
    await addLineScoped('tok', { cartId: 'c1' as CartId, sku: 'SKU-1', qty: 1, unitPriceMinor: 1000, course: 'main' });
    expect(mockInvoke).toHaveBeenCalledWith('add_line_scoped', { sessionToken: 'tok', args: { cartId: 'c1', sku: 'SKU-1', qty: 1, unitPriceMinor: 1000, course: 'main' } });
  });

  it('completeSaleScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ saleId: 's1' });
    await completeSaleScoped('tok', { cartId: 'c1' as CartId, paymentMethod: 'card', tenderedMinor: 5000 });
    expect(mockInvoke).toHaveBeenCalledWith('complete_sale_scoped', { sessionToken: 'tok', args: { cartId: 'c1', paymentMethod: 'card', tenderedMinor: 5000 } });
  });

  // PROMO-3: promotionIds must cross the IPC boundary on checkout attempts
  it('completeSaleScoped passes promotionIds through to the backend', async () => {
    mockInvoke.mockResolvedValue({ saleId: 's1' });
    await completeSaleScoped('tok', { cartId: 'c1' as CartId, paymentMethod: 'cash', tenderedMinor: 5000, promotionIds: ['promo-2'] });
    expect(mockInvoke).toHaveBeenCalledWith('complete_sale_scoped', { sessionToken: 'tok', args: { cartId: 'c1', paymentMethod: 'cash', tenderedMinor: 5000, promotionIds: ['promo-2'] } });
  });

  // F2-6: the estimate claim crosses the IPC boundary — the caller flags
  // a checkout whose displayed tax was not freshly computed; absent is
  // the no-stamp default and is covered by PaymentModalSaleFlow.
  it('completeSaleScoped passes taxEstimated through to the backend', async () => {
    mockInvoke.mockResolvedValue({ saleId: 's1' });
    await completeSaleScoped('tok', { cartId: 'c1' as CartId, paymentMethod: 'cash', tenderedMinor: 5000, taxEstimated: true });
    expect(mockInvoke).toHaveBeenCalledWith('complete_sale_scoped', { sessionToken: 'tok', args: { cartId: 'c1', paymentMethod: 'cash', tenderedMinor: 5000, taxEstimated: true } });
  });

  // PROMO-3: the preview command drives split construction before checkout
  it('previewPromotedTotalScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ baseTotalMinor: 50000, totalMinor: 42500, discounts: [{ promotionId: 'promo-2', discountMinor: 7500, description: 'Happy Hour 15%: 7500 off' }] });
    await previewPromotedTotalScoped('tok', { cartId: 'c1', promotionIds: ['promo-2'] });
    expect(mockInvoke).toHaveBeenCalledWith('preview_promoted_total_scoped', { sessionToken: 'tok', args: { cartId: 'c1', promotionIds: ['promo-2'] } });
  });

  it('holdCartScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ id: 'held-1' });
    await holdCartScoped('tok', { label: 'Table 2', cart_data: '{}', item_count: 1, total_minor: 3000, currency: 'IDR' });
    expect(mockInvoke).toHaveBeenCalledWith('hold_cart_scoped', { sessionToken: 'tok', args: { label: 'Table 2', cart_data: '{}', item_count: 1, total_minor: 3000, currency: 'IDR' } });
  });

  it('voidSaleScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ voided: true });
    await voidSaleScoped('tok', 's1', 'Damaged');
    expect(mockInvoke).toHaveBeenCalledWith('void_sale_scoped', { sessionToken: 'tok', args: { saleId: 's1', reason: 'Damaged' } });
  });

  it('processRefundScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ refundId: 'r1' });
    await processRefundScoped('tok', { saleId: 's1', reason: 'Wrong item', lines: [] });
    expect(mockInvoke).toHaveBeenCalledWith('process_refund_scoped', { sessionToken: 'tok', args: { saleId: 's1', reason: 'Wrong item', lines: [] } });
  });

  it('listSalesScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue({ sales: [], salesHistoryCapped: false });
    await listSalesScoped('tok');
    // Generated command always carries the Option args (null = absent).
    expect(mockInvoke).toHaveBeenCalledWith('list_sales_scoped', { sessionToken: 'tok', limit: null, offset: null });
  });

  it('listSalesScoped normalizes camelCase, snake_case and absent optional row fields', async () => {
    mockInvoke.mockResolvedValue({
      sales: [
        {
          saleId: 's1',
          lineCount: 1,
          paymentMethod: 'card',
          userId: 'u0',
          createdAt: '2026-01-01',
          displayCode: 'C1',
          fakturPajak: 'F0',
        },
        {
          saleId: 's2',
          line_count: 2,
          payment_method: 'cash',
          user_id: 'u1',
          created_at: '2026-01-02',
          display_code: 'S2',
          faktur_pajak: 'F2',
        },
        { saleId: 's3' },
      ],
      salesHistoryCapped: false,
    });
    const res = await listSalesScoped('tok');
    expect(res.sales[0]).toMatchObject({
      lineCount: 1, paymentMethod: 'card', userId: 'u0', createdAt: '2026-01-01', displayCode: 'C1', fakturPajak: 'F0',
    });
    expect(res.sales[1]).toMatchObject({
      lineCount: 2, paymentMethod: 'cash', userId: 'u1', createdAt: '2026-01-02', displayCode: 'S2', fakturPajak: 'F2',
    });
    expect(res.sales[2]).toMatchObject({
      lineCount: 0, paymentMethod: null, userId: null, createdAt: '', displayCode: null, fakturPajak: null,
    });
  });

  it('listSalesScoped leaves a response without a sales array untouched', async () => {
    const raw = { salesHistoryCapped: false };
    mockInvoke.mockResolvedValue(raw);
    const res = await listSalesScoped('tok');
    expect(res).toBe(raw);
  });

  it('getSaleScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue(null);
    await getSaleScoped('tok', 's1');
    expect(mockInvoke).toHaveBeenCalledWith('get_sale_scoped', { sessionToken: 'tok', id: 's1' });
  });

  it('listHeldCartsScoped calls correct command', async () => {
    mockInvoke.mockResolvedValue([]);
    await listHeldCartsScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_held_carts_scoped', { sessionToken: 'tok' });
  });

  it('propagates errors', async () => {
    mockInvoke.mockRejectedValue(new Error('cart not found'));
    await expect(startSaleScoped('tok', { currency: 'IDR' })).rejects.toThrow('cart not found');
  });

  // Sixteen of the sales doors had never been called by any suite. Each is a
  // one-line pass-through, which is exactly why nothing noticed: the wrapper
  // name and the command name are the only contract, and a rename on either
  // side fails silently as "no rows" rather than as an error.
  it('drives the remaining cart, bill, refund and report doors', async () => {
    const deduction = { location_id: 'loc-1', locked: true };
    mockInvoke.mockResolvedValue(deduction);
    await expect(getCartDeductionLocationScoped('tok', 'cart-1')).resolves.toBe(deduction);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_cart_deduction_location_scoped', {
      sessionToken: 'tok',
      cartId: 'cart-1',
    });

    const courseArgs = { cartId: 'cart-1', lineId: 'line-1', course: 'main' } as unknown as Parameters<
      typeof setLineCourseScoped
    >[1];
    mockInvoke.mockResolvedValue(null);
    await expect(setLineCourseScoped('tok', courseArgs)).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('set_line_course_scoped', {
      sessionToken: 'tok',
      args: courseArgs,
    });

    await expect(overrideCartDeductionLocation('tok', 'cart-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('override_cart_deduction_location_scoped', {
      sessionToken: 'tok',
      cartId: 'cart-1',
    });

    const bills = [{ id: 'bill-1' }];
    mockInvoke.mockResolvedValue(bills);
    await expect(listOpenBillsScoped('tok')).resolves.toBe(bills);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_open_bills_scoped', { sessionToken: 'tok' });

    const held = { id: 'cart-2', lines: [] };
    mockInvoke.mockResolvedValue(held);
    await expect(getHeldCartScoped('tok', 'cart-2')).resolves.toBe(held);
    expect(mockInvoke).toHaveBeenLastCalledWith('get_held_cart_scoped', {
      sessionToken: 'tok',
      id: 'cart-2',
    });

    mockInvoke.mockResolvedValue(null);
    await expect(deleteHeldCartScoped('tok', 'cart-2')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenLastCalledWith('delete_held_cart_scoped', {
      sessionToken: 'tok',
      id: 'cart-2',
    });

    const sale = { id: 'sale-1', status: 'completed' };
    mockInvoke.mockResolvedValue(sale);
    await expect(lookupSaleByReceiptBarcodeScoped('tok', 'RCPT-1')).resolves.toBe(sale);
    expect(mockInvoke).toHaveBeenLastCalledWith('lookup_sale_by_receipt_barcode_scoped', {
      sessionToken: 'tok',
      barcode: 'RCPT-1',
    });

    const refunds = [{ refund_id: 'ref-1' }];
    mockInvoke.mockResolvedValue(refunds);
    await expect(listRefundsScoped('tok', 'sale-1')).resolves.toBe(refunds);
    expect(mockInvoke).toHaveBeenLastCalledWith('list_refunds_scoped', {
      sessionToken: 'tok',
      saleId: 'sale-1',
    });

    const rows = [{ date: '2026-12-27' }];
    mockInvoke.mockResolvedValue(rows);
    await expect(exportDailySummaryScoped('tok')).resolves.toBe(rows);
    expect(mockInvoke).toHaveBeenLastCalledWith('export_daily_summary_scoped', {
      sessionToken: 'tok',
    });

    mockInvoke.mockResolvedValue(rows);
    await expect(exportSalesByHourScoped('tok')).resolves.toBe(rows);
    expect(mockInvoke).toHaveBeenLastCalledWith('export_sales_by_hour_scoped', {
      sessionToken: 'tok',
    });

    const eod = { total_minor: 100, currencies: [] };
    mockInvoke.mockResolvedValue(eod);
    await expect(exportEodReportScoped('tok')).resolves.toBe(eod);
    expect(mockInvoke).toHaveBeenLastCalledWith('export_eod_report_scoped', {
      sessionToken: 'tok',
    });
  });

  it('drives the statutory and e-Faktur doors', async () => {
    const faktur = { nsfp: '0123456789012', kode_transaksi: '01' };
    mockInvoke.mockResolvedValue(faktur);
    await expect(issueTaxInvoiceScoped('tok', 'sale-1')).resolves.toBe(faktur);
    expect(mockInvoke).toHaveBeenLastCalledWith('issue_tax_invoice_scoped', {
      sessionToken: 'tok',
      saleId: 'sale-1',
    });

    mockInvoke.mockResolvedValue('0123456789012');
    await expect(getSaleStatutoryNumberScoped('tok', 'sale-1')).resolves.toBe('0123456789012');
    expect(mockInvoke).toHaveBeenLastCalledWith('get_sale_statutory_number_scoped', {
      sessionToken: 'tok',
      saleId: 'sale-1',
    });

    const stampArgs = { sale_id: 'sale-1', nsfp: '0123456789012', kode_transaksi: '01' } as unknown as Parameters<
      typeof stampFakturPajakScoped
    >[1];
    mockInvoke.mockResolvedValue(faktur);
    await expect(stampFakturPajakScoped('tok', stampArgs)).resolves.toBe(faktur);
    expect(mockInvoke).toHaveBeenLastCalledWith('stamp_faktur_pajak_scoped', {
      sessionToken: 'tok',
      args: stampArgs,
    });

    const pengganti = { nsfp: '0123456789013', kode_transaksi: '03' };
    mockInvoke.mockResolvedValue(pengganti);
    await expect(createFakturPenggantiScoped('tok', 'sale-1')).resolves.toBe(pengganti);
    expect(mockInvoke).toHaveBeenLastCalledWith('create_faktur_pengganti_scoped', {
      sessionToken: 'tok',
      saleId: 'sale-1',
    });
  });

  it('subscribes to receipt-printed events and forwards the line count', async () => {
    const unlisten = vi.fn();
    let deliver: ((e: { payload: { lines: number } }) => void) | null = null;
    listenMock.mockImplementation(async (event: string, cb: (e: { payload: { lines: number } }) => void) => {
      expect(event).toBe('receipt:printed');
      deliver = cb;
      return unlisten;
    });
    const handler = vi.fn();
    const stop = await onReceiptPrinted(handler);
    expect(stop).toBe(unlisten);
    const fire = deliver as ((e: { payload: { lines: number } }) => void) | null;
    fire?.({ payload: { lines: 24 } });
    expect(handler).toHaveBeenCalledWith(24);
  });
});

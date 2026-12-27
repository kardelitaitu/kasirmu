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
// ── Contract tests for receivables.ts (kasbon / AR) ─────────────────────────────────────
//
// Receivables are reached from the customer screens and the AR aging report. The
// wire argument ORDER differs per command (some take args first, the id first),
// which is exactly what a hand-written call site gets wrong.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  listReceivablesScoped,
  listCustomerReceivablesScoped,
  getReceivableScoped,
  getCustomerReceivablesSummaryScoped,
  createReceivableScoped,
  recordReceivablePaymentScoped,
  writeOffReceivableScoped,
  getArAgingReportScoped,
} from '@/api/receivables';

describe('receivables.ts contract', () => {
  beforeEach(() => vi.clearAllMocks());

  const receivable = {
    id: 'r-1',
    customerId: 'c-1',
    amount: { minor_units: 50000, currency: 'IDR' },
    status: 'open',
  };

  it('listReceivablesScoped sends the status filter as an explicit null when omitted', async () => {
    mockInvoke.mockResolvedValue([receivable]);
    await expect(listReceivablesScoped('tok')).resolves.toEqual([receivable]);
    expect(mockInvoke).toHaveBeenCalledWith('list_receivables_scoped', {
      status: null,
      sessionToken: 'tok',
    });
  });

  it('listReceivablesScoped forwards an explicit status', async () => {
    mockInvoke.mockResolvedValue([receivable]);
    await listReceivablesScoped('tok', 'partial');
    expect(mockInvoke).toHaveBeenCalledWith('list_receivables_scoped', {
      status: 'partial',
      sessionToken: 'tok',
    });
  });

  it('listCustomerReceivablesScoped carries the customer id as the first wire field', async () => {
    mockInvoke.mockResolvedValue([receivable]);
    await listCustomerReceivablesScoped('tok', 'c-1');
    expect(mockInvoke).toHaveBeenCalledWith('list_customer_receivables_scoped', {
      customerId: 'c-1',
      status: null,
      sessionToken: 'tok',
    });
  });

  it('getReceivableScoped returns null for an unknown id', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(getReceivableScoped('tok', 'r-missing')).resolves.toBeNull();
    expect(mockInvoke).toHaveBeenCalledWith('get_receivable_scoped', {
      receivableId: 'r-missing',
      sessionToken: 'tok',
    });
  });

  it('getCustomerReceivablesSummaryScoped scopes to the customer', async () => {
    const summary = { customerId: 'c-1', total: { minor_units: 50000, currency: 'IDR' }, count: 1 };
    mockInvoke.mockResolvedValue(summary);
    await expect(getCustomerReceivablesSummaryScoped('tok', 'c-1')).resolves.toEqual(summary);
    expect(mockInvoke).toHaveBeenCalledWith('get_customer_receivables_summary_scoped', {
      customerId: 'c-1',
      sessionToken: 'tok',
    });
  });

  it('createReceivableScoped sends args before the token (generated order)', async () => {
    const args = { customerId: 'c-1', amount: { minor_units: 25000, currency: 'IDR' } } as unknown as Parameters<typeof createReceivableScoped>[1];
    mockInvoke.mockResolvedValue(receivable);
    await expect(createReceivableScoped('tok', args)).resolves.toEqual(receivable);
    expect(mockInvoke).toHaveBeenCalledWith('create_receivable_scoped', {
      args,
      sessionToken: 'tok',
    });
  });

  it('recordReceivablePaymentScoped records the repayment payload', async () => {
    const args = { receivableId: 'r-1', amountMinor: 10000 } as unknown as Parameters<typeof recordReceivablePaymentScoped>[1];
    mockInvoke.mockResolvedValue({ ...receivable, status: 'partial' });
    await recordReceivablePaymentScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('record_receivable_payment_scoped', {
      args,
      sessionToken: 'tok',
    });
  });

  it('writeOffReceivableScoped writes the id off', async () => {
    mockInvoke.mockResolvedValue({ ...receivable, status: 'written_off' });
    const result = await writeOffReceivableScoped('tok', 'r-1');
    expect(mockInvoke).toHaveBeenCalledWith('write_off_receivable_scoped', {
      receivableId: 'r-1',
      sessionToken: 'tok',
    });
    expect(result.status).toBe('written_off');
  });

  it('getArAgingReportScoped sends asOfDate as an explicit null when omitted', async () => {
    const report = { asOfDate: null, buckets: [] };
    mockInvoke.mockResolvedValue(report);
    await expect(getArAgingReportScoped('tok')).resolves.toEqual(report);
    expect(mockInvoke).toHaveBeenCalledWith('get_ar_aging_report_scoped', {
      asOfDate: null,
      sessionToken: 'tok',
    });

    await getArAgingReportScoped('tok', '2026-12-31');
    expect(mockInvoke).toHaveBeenLastCalledWith('get_ar_aging_report_scoped', {
      asOfDate: '2026-12-31',
      sessionToken: 'tok',
    });
  });
});

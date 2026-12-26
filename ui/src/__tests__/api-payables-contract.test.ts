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
// ── Contract tests for payables.ts (hutang / AP) ─────────────────────────────────────
//
// Payables are desktop-only doors (generated/desktop.ts) used by the purchasing
// screens. PayableDto is camelCase on the wire, so the wrapper returns it as-is
// and the type narrows only the status union.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  listPayablesScoped,
  createPayableScoped,
  recordPayablePaymentScoped,
  writeOffPayableScoped,
  getApAgingReportScoped,
} from '@/api/payables';

describe('payables.ts contract', () => {
  beforeEach(() => vi.clearAllMocks());

  const payable = {
    id: 'p-1',
    tenantId: 't-1',
    supplierId: 's-1',
    amount: { minor_units: 120000, currency: 'IDR' },
    status: 'open',
    isOverdue: false,
  };

  it('listPayablesScoped sends the status filter as an explicit null when omitted', async () => {
    mockInvoke.mockResolvedValue([payable]);
    await expect(listPayablesScoped('tok')).resolves.toEqual([payable]);
    expect(mockInvoke).toHaveBeenCalledWith('list_payables_scoped', {
      status: null,
      sessionToken: 'tok',
    });
  });

  it('listPayablesScoped treats an empty status as "all"', async () => {
    // The wrapper uses status || null, so an empty select value does not ask the
    // backend for status = '' (which would match nothing and read as "no debts").
    mockInvoke.mockResolvedValue([]);
    await listPayablesScoped('tok', '');
    expect(mockInvoke).toHaveBeenCalledWith('list_payables_scoped', {
      status: null,
      sessionToken: 'tok',
    });
  });

  it('createPayableScoped sends args before the token (generated order)', async () => {
    const args = { supplierId: 's-1', amountMinor: 120000 } as unknown as Parameters<typeof createPayableScoped>[1];
    mockInvoke.mockResolvedValue(payable);
    await expect(createPayableScoped('tok', args)).resolves.toEqual(payable);
    expect(mockInvoke).toHaveBeenCalledWith('create_payable_scoped', {
      args,
      sessionToken: 'tok',
    });
  });

  it('recordPayablePaymentScoped records the settlement payload', async () => {
    const args = { payableId: 'p-1', amountMinor: 60000, method: 'cash' } as unknown as Parameters<typeof recordPayablePaymentScoped>[1];
    mockInvoke.mockResolvedValue({ ...payable, status: 'partial' });
    await recordPayablePaymentScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('record_payable_payment_scoped', {
      args,
      sessionToken: 'tok',
    });
  });

  it('writeOffPayableScoped writes the id off', async () => {
    mockInvoke.mockResolvedValue({ ...payable, status: 'written_off' });
    const result = await writeOffPayableScoped('tok', 'p-1');
    expect(mockInvoke).toHaveBeenCalledWith('write_off_payable_scoped', {
      payableId: 'p-1',
      sessionToken: 'tok',
    });
    expect(result.status).toBe('written_off');
  });

  it('getApAgingReportScoped sends asOfDate as an explicit null when omitted', async () => {
    const report = { asOfDate: null, buckets: [] };
    mockInvoke.mockResolvedValue(report);
    await expect(getApAgingReportScoped('tok')).resolves.toEqual(report);
    expect(mockInvoke).toHaveBeenCalledWith('get_ap_aging_report_scoped', {
      asOfDate: null,
      sessionToken: 'tok',
    });

    await getApAgingReportScoped('tok', '2026-12-31');
    expect(mockInvoke).toHaveBeenLastCalledWith('get_ap_aging_report_scoped', {
      asOfDate: '2026-12-31',
      sessionToken: 'tok',
    });
  });
});

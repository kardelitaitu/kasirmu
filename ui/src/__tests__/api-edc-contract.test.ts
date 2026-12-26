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
// ── Behaviour tests for edc.ts ─────────────────────────────────────
//
// Specta money slice 1 (2026-12-25): the wire shape (command names,
// argument names, DTO fields for all EDC commands) is generated from
// Rust and pinned by the verify-ipc-bindings drift gate, so the hand
// shape pins that used to live here are deleted. What remains is
// wrapper behaviour: omitted optional ids cross as explicit null
// (the generated `string | null` contract), explicit values and the
// session token forward untouched, and backend errors propagate.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { trimTrailingUndefinedOptions } from '@/__tests__/test-utils/loggedInvokeMock';

const mockInvoke = vi.fn();
vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (...args: unknown[]) => mockInvoke(...trimTrailingUndefinedOptions(args)),
}));

import {
  edcTerminalStatusScoped,
  edcSale,
  edcRefund,
  edcVoid,
  edcSettle,
  edcInquiry,
  listEdcTerminalsScoped,
  createEdcTerminalScoped,
  updateEdcTerminalScoped,
  deleteEdcTerminalScoped,
} from '@/api/edc';

describe('edc.ts wrapper behaviour', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('scoped status forwards session token and explicit terminal id', async () => {
    mockInvoke.mockResolvedValue({ status: 'ready' });
    await edcTerminalStatusScoped('tok', 'term-2');
    expect(mockInvoke).toHaveBeenCalledWith('edc_terminal_status_scoped', {
      sessionToken: 'tok',
      terminalId: 'term-2',
    });
  });

  it('sale forwards amount/currency and nulls omitted optionals', async () => {
    mockInvoke.mockResolvedValue({ success: true, message: 'ok' });
    await edcSale('tok', 1500, 'USD');
    expect(mockInvoke).toHaveBeenCalledWith('edc_sale', {
      sessionToken: 'tok',
      amountMinor: 1500,
      currency: 'USD',
      terminalId: null,
      reference: null,
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
    await expect(edcVoid('tok', 'txn-1')).rejects.toThrow('permission denied');
  });

  // ── Remaining card-present operations ────────────────────────
  //
  // Every one of these forwards a nullable terminal id: omitting it must send an
  // explicit null so the backend falls back to the configured default terminal
  // rather than treating the call as unscoped.

  it('edcRefund forwards transaction, amount, currency and an explicit null terminal', async () => {
    mockInvoke.mockResolvedValue({ approved: true });
    await edcRefund('tok', 'txn-9', 150000, 'IDR');
    expect(mockInvoke).toHaveBeenCalledWith('edc_refund', {
      sessionToken: 'tok',
      transactionId: 'txn-9',
      amountMinor: 150000,
      currency: 'IDR',
      terminalId: null,
    });
  });

  it('edcSettle forwards the terminal id', async () => {
    mockInvoke.mockResolvedValue({ settled: true });
    await edcSettle('tok', 'term-2');
    expect(mockInvoke).toHaveBeenCalledWith('edc_settle', {
      sessionToken: 'tok',
      terminalId: 'term-2',
    });
  });

  it('edcInquiry forwards the invoice reference and terminal id', async () => {
    mockInvoke.mockResolvedValue({ status: 'captured' });
    await edcInquiry('tok', 'INV-42', 'term-2');
    expect(mockInvoke).toHaveBeenCalledWith('edc_inquiry', {
      sessionToken: 'tok',
      invoice: 'INV-42',
      terminalId: 'term-2',
    });
  });

  // ── Terminal registry writes ─────────────────────────────────

  it('createEdcTerminalScoped sends args before the token (generated order)', async () => {
    const args = { name: 'Counter 1', connectionType: 'serial' } as unknown as Parameters<typeof createEdcTerminalScoped>[1];
    mockInvoke.mockResolvedValue({ id: 'edc-1', name: 'Counter 1' });
    await expect(createEdcTerminalScoped('tok', args)).resolves.toEqual({ id: 'edc-1', name: 'Counter 1' });
    expect(mockInvoke).toHaveBeenCalledWith('create_edc_terminal_scoped', {
      sessionToken: 'tok',
      args,
    });
  });

  it('updateEdcTerminalScoped sends args before the token (generated order)', async () => {
    const args = { id: 'edc-1', name: 'Counter 1 renamed' } as unknown as Parameters<typeof updateEdcTerminalScoped>[1];
    mockInvoke.mockResolvedValue({ id: 'edc-1', name: 'Counter 1 renamed' });
    await updateEdcTerminalScoped('tok', args);
    expect(mockInvoke).toHaveBeenCalledWith('update_edc_terminal_scoped', {
      sessionToken: 'tok',
      args,
    });
  });

  it('deleteEdcTerminalScoped awaits the null answer and resolves to void', async () => {
    mockInvoke.mockResolvedValue(null);
    await expect(deleteEdcTerminalScoped('tok', 'edc-1')).resolves.toBeUndefined();
    expect(mockInvoke).toHaveBeenCalledWith('delete_edc_terminal_scoped', {
      sessionToken: 'tok',
      id: 'edc-1',
    });
  });

  it('listEdcTerminalsScoped reads the configured terminals for the session', async () => {
    const terminals = [{ id: 'edc-1', name: 'Counter 1', isDefault: true }];
    mockInvoke.mockResolvedValue(terminals);
    await expect(listEdcTerminalsScoped('tok')).resolves.toEqual(terminals);
    expect(mockInvoke).toHaveBeenCalledWith('list_edc_terminals_scoped', {
      sessionToken: 'tok',
    });
  });
});

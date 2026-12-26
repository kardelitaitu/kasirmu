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

import { edcTerminalStatus, edcTerminalStatusScoped, edcSale, edcVoid } from '@/api/edc';

describe('edc.ts wrapper behaviour', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('omitted terminal id crosses as explicit null', async () => {
    mockInvoke.mockResolvedValue({ status: 'ready' });
    await edcTerminalStatus();
    expect(mockInvoke).toHaveBeenCalledWith('edc_terminal_status', { terminalId: null });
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
});

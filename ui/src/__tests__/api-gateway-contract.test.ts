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
// ── Behaviour tests for gateway.ts ──────────────────────────────
//
// Specta settings slice (2026-12-26): the gateway_status wire shape
// is generated from Rust and pinned by the verify-ipc-bindings drift
// gate. What remains is wrapper behaviour: the backend array passes
// through untouched and errors propagate.
//
// UI-1: the backend computes configured/online server-side, so this
// module must forward the payload unchanged and must NOT swallow
// errors into a synthetic fallback array.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import { getGatewayStatus, type GatewayStatus } from '@/api/gateway';

const PAYLOAD: GatewayStatus[] = [
  { name: 'stripe', configured: true, online: true },
  { name: 'square', configured: false, online: false },
  { name: 'midtrans', configured: true, online: false },
];

describe('gateway.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('getGatewayStatus → gateway_status (no args)', async () => {
    mockInvoke.mockResolvedValue(PAYLOAD);
    await getGatewayStatus();
    expect(mockInvoke).toHaveBeenCalledWith('gateway_status', undefined);
  });

  it('getGatewayStatus passes the backend array through unchanged', async () => {
    mockInvoke.mockResolvedValue(PAYLOAD);
    const result = await getGatewayStatus();
    expect(result).toEqual(PAYLOAD);
    expect(result).toHaveLength(3);
  });

  it('getGatewayStatus does not invent entries when the backend returns an empty list', async () => {
    mockInvoke.mockResolvedValue([]);
    const result = await getGatewayStatus();
    expect(result).toEqual([]);
    expect(mockInvoke).toHaveBeenCalledTimes(1);
  });

  it('propagates backend errors instead of returning a synthetic fallback', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('settings table unavailable'));
    await expect(getGatewayStatus()).rejects.toThrow('settings table unavailable');
  });
});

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
// ── Behaviour tests for reports.ts ─────────────────────────────────
//
// Specta migration (2026-12-25): the wire shape (command names, argument
// names, DTO fields for all 25 report commands) is generated from Rust
// and pinned by the verify-ipc-bindings drift gate, so the hand shape
// pins that used to live here are deleted. What remains is wrapper
// behaviour: results pass through untouched, a missing session token
// crosses as the empty string (the pre-migration `?? ''` contract), and
// backend errors propagate.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import { getDailyRevenue, getTopProducts, buildCustomReport } from '@/api/reports';

describe('reports.ts wrapper behaviour', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('returns backend rows untouched', async () => {
    const rows = [{ date: '2026-07-01', total_minor: 100 }];
    mockInvoke.mockResolvedValue(rows);
    await expect(getDailyRevenue('2026-07-01', '2026-07-31', 'tok')).resolves.toEqual(rows);
  });

  it('a missing session token crosses as the empty string', async () => {
    mockInvoke.mockResolvedValue([]);
    await getTopProducts('2026-07-01', '2026-07-31', 5, undefined as unknown as string);
    expect(mockInvoke).toHaveBeenCalledWith(
      expect.any(String),
      expect.objectContaining({ sessionToken: '' }),
    );
  });

  it('buildCustomReport returns the backend grid untouched', async () => {
    const grid = { columns: ['sku'], rows: [['A-1']], truncated: false };
    mockInvoke.mockResolvedValue(grid);
    await expect(
      buildCustomReport({ dataset: 'inventory', columns: ['sku'] }, 'tok'),
    ).resolves.toEqual(grid);
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
    await expect(getDailyRevenue('2026-07-01', '2026-07-31', 'tok')).rejects.toThrow(
      'permission denied',
    );
  });
});

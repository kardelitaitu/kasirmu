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
// ── Behaviour tests for analytics.ts (analytics:view) ─────────────
//
// Specta migration (2026-12-25): the wire shape (command names, argument
// names, DTO fields) is generated from Rust and pinned by the
// verify-ipc-bindings drift gate, so the hand shape pins that used to
// live here are deleted. What remains is wrapper behaviour: results pass
// through untouched and backend errors propagate to the caller.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import { getStaffAnalyticsScoped, getStaffAnalyticsDailyScoped } from '@/api/analytics';

const staffRow = {
  user_id: 'user-staff',
  display_name: 'Staff',
  shift_count: 1,
  closed_shift_count: 1,
  shift_sales_minor: 20000,
  sale_count: 2,
  sale_totals_by_currency: [{ currency: 'USD', sale_count: 2, sale_total_minor: 20000 }],
};

const dailyRow = {
  day: '2026-07-10',
  sale_count: 2,
  sale_totals_by_currency: [{ currency: 'USD', sale_count: 2, sale_total_minor: 20000 }],
  shift_count: 1,
  shift_sales_minor: 20000,
};

describe('analytics.ts wrapper behaviour (analytics:view)', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('getStaffAnalyticsScoped returns the backend rows untouched', async () => {
    mockInvoke.mockResolvedValue([staffRow]);
    await expect(getStaffAnalyticsScoped('session-1', '2026-07-01', '2026-07-31')).resolves.toEqual([
      staffRow,
    ]);
  });

  it('getStaffAnalyticsDailyScoped returns the backend rows untouched', async () => {
    mockInvoke.mockResolvedValue([dailyRow]);
    await expect(
      getStaffAnalyticsDailyScoped('session-1', 'user-staff', '2026-07-01', '2026-07-31'),
    ).resolves.toEqual([dailyRow]);
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('permission denied'));
    await expect(getStaffAnalyticsScoped('session-1', '2026-07-01', '2026-07-31')).rejects.toThrow(
      'permission denied',
    );
  });
});

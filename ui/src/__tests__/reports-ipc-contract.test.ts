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
// ── Behaviour tests for the scoped report wrappers ─────────────────
//
// Specta migration (2026-12-25): scoped command names and argument
// shapes are generated from Rust and pinned by the verify-ipc-bindings
// drift gate; the hand shape pins that used to live here are deleted.
// What remains is the wrapper-level contract the generator does not
// own: default argument values (topPerCategory, granularity top-N,
// voided-items limit, top-products order) and result pass-through.

import { describe, expect, it, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (command: string, args?: Record<string, unknown>) => mockInvoke(command, args),
}));

import {
  getCategoryPopularity,
  getCategoryForecast,
  getVoidedItems,
  getTopProducts,
  getMenuEngineering,
} from '@/api/reports';

describe('reports.ts scoped wrapper defaults', () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockInvoke.mockResolvedValue([]);
  });

  it('applies the documented default argument values', async () => {
    await getCategoryPopularity('tok');
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ topPerCategory: 3 }),
    );
    await getCategoryForecast('tok', '2026-07-01', '2026-07-31', 'weekly');
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ topCategories: 5 }),
    );
    await getVoidedItems('2026-07-01', '2026-07-31', 'tok');
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ limit: 5 }),
    );
    await getTopProducts('2026-07-01', '2026-07-31', 5, 'tok');
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ orderBy: 'revenue' }),
    );
  });

  it('explicit arguments override the defaults', async () => {
    await getCategoryPopularity('tok', 7);
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ topPerCategory: 7 }),
    );
    await getTopProducts('2026-07-01', '2026-07-31', 5, 'tok', 'profit');
    expect(mockInvoke).toHaveBeenLastCalledWith(
      expect.any(String),
      expect.objectContaining({ orderBy: 'profit' }),
    );
  });

  it('menu engineering result passes through untouched', async () => {
    const result = { rows: [], median_volume: 0, median_margin: 0 };
    mockInvoke.mockResolvedValue(result);
    await expect(getMenuEngineering('2026-07-01', '2026-07-31', 'tok')).resolves.toEqual(result);
  });
});

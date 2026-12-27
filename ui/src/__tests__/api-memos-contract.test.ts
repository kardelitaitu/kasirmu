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
// ── IPC contract tests for memos.ts ───────────────────────────
//
// Verifies every exported function calls loggedInvoke with the
// correct IPC command name and argument shape (sessionToken + args),
// pinning the wire contract against the Rust scoped commands.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  listActiveMemosScoped,
  acknowledgeMemoScoped,
  createMemoScoped,
  publishMemoScoped,
  stopMemoScoped,
  reviseMemoScoped,
  listAuthoredMemosScoped,
} from '@/api/memos';

describe('memos.ts IPC contract', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('listActiveMemosScoped → list_active_memos_scoped with sessionToken', async () => {
    mockInvoke.mockResolvedValue({ memos: [], cadence: { baseIntervalSecs: 900, kdsIntervalSecs: 1800 } });
    await listActiveMemosScoped('tok');
    expect(mockInvoke).toHaveBeenCalledWith('list_active_memos_scoped', { sessionToken: 'tok' });
  });

  it('acknowledgeMemoScoped → acknowledge_memo_scoped with sessionToken + memoId', async () => {
    mockInvoke.mockResolvedValue(null);
    await acknowledgeMemoScoped('tok', 'memo-1');
    expect(mockInvoke).toHaveBeenCalledWith('acknowledge_memo_scoped', {
      sessionToken: 'tok',
      memoId: 'memo-1',
    });
  });

  it('createMemoScoped → create_memo_scoped with nested args; locationIds defaults to [] (Organization)', async () => {
    mockInvoke.mockResolvedValue({});
    await createMemoScoped('tok', { title: 'T', body: 'B', duration: '7d', locationIds: ['loc-1'] });
    expect(mockInvoke).toHaveBeenCalledWith('create_memo_scoped', {
      sessionToken: 'tok',
      args: { title: 'T', body: 'B', duration: '7d', locationIds: ['loc-1'] },
    });
    await createMemoScoped('tok', { title: 'T', body: 'B' });
    expect(mockInvoke).toHaveBeenLastCalledWith('create_memo_scoped', {
      sessionToken: 'tok',
      args: { title: 'T', body: 'B', locationIds: [] },
    });
  });

  it('publishMemoScoped → publish_memo_scoped with sessionToken + memoId', async () => {
    mockInvoke.mockResolvedValue({});
    await publishMemoScoped('tok', 'memo-1');
    expect(mockInvoke).toHaveBeenCalledWith('publish_memo_scoped', {
      sessionToken: 'tok',
      memoId: 'memo-1',
    });
  });

  it('stopMemoScoped → stop_memo_scoped with sessionToken + memoId (A2 ruling)', async () => {
    mockInvoke.mockResolvedValue({});
    await stopMemoScoped('tok', 'memo-1');
    expect(mockInvoke).toHaveBeenCalledWith('stop_memo_scoped', {
      sessionToken: 'tok',
      memoId: 'memo-1',
    });
  });

  it('reviseMemoScoped → revise_memo_scoped with nested args', async () => {
    mockInvoke.mockResolvedValue({});
    await reviseMemoScoped('tok', 'memo-1', { title: 'T2', body: 'B2' });
    expect(mockInvoke).toHaveBeenCalledWith('revise_memo_scoped', {
      sessionToken: 'tok',
      memoId: 'memo-1',
      args: { title: 'T2', body: 'B2' },
    });
  });

  it('listAuthoredMemosScoped lists every memo the session user wrote', async () => {
    mockInvoke.mockResolvedValue([]);
    const memos = await listAuthoredMemosScoped('tok_memo');
    // The management read behind the authoring screen, separate from the
    // store-wide list the banner reads.
    expect(mockInvoke).toHaveBeenCalledWith('list_authored_memos_scoped', { sessionToken: 'tok_memo' });
    expect(memos).toEqual([]);
  });
});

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
// ── Behaviour tests for topology.ts ────────────────────────────
//
// Specta topology slice (2026-12-26): wire shape for the nine
// collected topology commands is generated from Rust and pinned by
// the verify-ipc-bindings drift gate. What remains is wrapper
// behaviour: omitted branch crosses as explicit null, wrapper
// argument order maps onto the generated order, errors propagate.
// apply_topology_diff stays hand-invoked (specta arity cap); its
// payload behaviour is pinned in api-ipc-contract.test.ts.

import { describe, it, expect, vi, beforeEach } from 'vitest';

const { mockInvoke } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
}));

vi.mock('@/utils/logged-invoke', () => ({
  loggedInvoke: (cmd: string, args?: Record<string, unknown>) => mockInvoke(cmd, args),
}));

import {
  canSaveTopology,
  loadTopology,
  pinTopologyRevision,
} from '@/api/topology';

describe('topology.ts wrapper behaviour', () => {
  beforeEach(() => mockInvoke.mockReset());

  it('omitted branch crosses as explicit null', async () => {
    mockInvoke.mockResolvedValue(true);
    await canSaveTopology('tok');
    expect(mockInvoke).toHaveBeenCalledWith('can_save_topology', {
      sessionToken: 'tok',
      branchId: null,
    });
  });

  it('loadTopology forwards the session and explicit branch', async () => {
    mockInvoke.mockResolvedValue(null);
    await loadTopology('tok', 'branch-1');
    expect(mockInvoke).toHaveBeenCalledWith('load_topology', {
      sessionToken: 'tok',
      branchId: 'branch-1',
    });
  });

  it('pinTopologyRevision reorders wrapper args into generated order', async () => {
    mockInvoke.mockResolvedValue({ status: 'updated', revision: 3, pinned: true, restorable: true, prunedByNextSweep: false });
    await pinTopologyRevision('tok', 3, true, 'branch-1');
    expect(mockInvoke).toHaveBeenCalledWith('pin_topology_revision', {
      sessionToken: 'tok',
      branchId: 'branch-1',
      revision: 3,
      pinned: true,
    });
  });

  it('propagates backend errors', async () => {
    mockInvoke.mockRejectedValueOnce(new Error('invalid topology'));
    await expect(canSaveTopology('tok')).rejects.toThrow('invalid topology');
  });
});

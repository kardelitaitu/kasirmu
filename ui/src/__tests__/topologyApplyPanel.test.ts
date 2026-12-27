//! Direct seam tests for the topology editor's Apply panel (round 119).
//!
//! useTopologyEditorApplyPanel owns three things the editor's own suites only
//! ever reach side-on: the Apply GATE (validate, open the issues panel, toast
//! the block), the diff PREVIEW both the chip and the confirm dialog read, and
//! confirmApply - the PIN check, the id-map remap of the committed canvas, the
//! revision-conflict reload handshake and the deferred finishApply release.
//!
//! Every dependency is passed IN, so the panel is driven directly through
//! renderHook with a deps object a case can restage: a refusal is a mock
//! returning false, not a whole screen rendered around it. Only the two calls
//! the panel makes OUT of itself are mocked - verifyPin (a dynamic import the
//! panel performs during confirm) and validateEditorGraph (its real rules are
//! covered by nodeTopologyEditorHelpers.test.ts; here the gate needs a
//! verdict it can be told). Everything else - planTopologyDiff,
//! summarizeTopologyPlan, isTopologyRevisionConflict, parseAppError - is the
//! real thing.
//!
//! COVERAGE CEILING, measured on the union of this suite and the six editor
//! suites: 118/118 statements, 25/25 functions, 105/105 lines, 96/98 branches.
//! The two arms left are argued, not skipped:
//! - nodeTopologyEditorApplyPanel.ts:199  'if (sessionToken)' inside the
//!   remember branch. The only path into it has already returned at :187 when
//!   the token is missing, so the false arm cannot run.
//! - nodeTopologyEditorApplyPanel.ts:342  the '?? id' half of
//!   wsNodes.get(id)?.name ?? id. The id comes from plan.createNodeIds, which
//!   is built from the SAME wsNodes map, so the lookup always hits and name is
//!   never absent.

import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
  verifyPin: vi.fn(),
  validate: vi.fn(() => [] as unknown[]),
}));

vi.mock('@/api/staff', () => ({ verifyPin: mocks.verifyPin }));

vi.mock('@/features/locations/topologyEditorHelpers', async (importOriginal) => {
  const actual = await importOriginal<typeof helpModule>();
  return { ...actual, validateEditorGraph: mocks.validate };
});

import {
  PIN_VERIFIED_SESSIONS,
  useTopologyEditorApplyPanel,
} from '@/features/locations/nodeTopologyEditorApplyPanel';
import type { TopologyApplyPanelDeps } from '@/features/locations/nodeTopologyEditorApplyPanel';
import type * as helpModule from '@/features/locations/topologyEditorHelpers';
import { TopologyApplyValidationError } from '@/features/locations/topologyApply';
import { topologyIssueKey } from '@/features/locations/topologyContract';
import type {
  TopologyNodeData,
  TopologyWireData,
  WorkspaceInstanceSeed,
} from '@/features/locations/nodeTopologyEditorTypes';

function wsNode(id: string, over: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return {
    id,
    type: 'workspace',
    name: id,
    x: 0,
    y: 0,
    metadata: { typeKey: 'store-pos', purposeKey: 'general' },
    ...over,
  };
}

function storeNode(over: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return { id: 'branch-1', type: 'store', name: 'Branch', x: 0, y: 0, ...over };
}

function wire(id: string, from: string, to: string): TopologyWireData {
  return { id, fromNodeId: from, toNodeId: to, direction: 'one-way' };
}

function seed(over: Partial<WorkspaceInstanceSeed> = {}): WorkspaceInstanceSeed {
  return {
    instanceId: 'ws-1',
    typeKey: 'store-pos',
    purposeKey: 'general',
    name: 'ws-1',
    ...over,
  };
}

type SaveFn = NonNullable<TopologyApplyPanelDeps['onSave']>;
type SaveResult = Awaited<ReturnType<SaveFn>>;

function withoutPurpose(item: WorkspaceInstanceSeed): WorkspaceInstanceSeed {
  const copy: WorkspaceInstanceSeed = { ...item };
  delete copy.purposeKey;
  return copy;
}

function makeDeps(over: Partial<TopologyApplyPanelDeps> = {}): TopologyApplyPanelDeps {
  const deps: TopologyApplyPanelDeps = {
    nodes: [],
    wires: [],
    topologyRevision: 7,
    resolvedIssues: new Set<string>(),
    onSave: vi.fn(async () => ({ revision: 8 })),
    addToast: vi.fn(),
    l10n: {
      getString: (id: string, args?: Record<string, string>) =>
        args && typeof args['count'] === 'string' ? id + ':' + args['count'] : id,
    } as unknown as TopologyApplyPanelDeps['l10n'],
    beginApply: vi.fn(() => true),
    failApply: vi.fn(),
    finishApply: vi.fn(),
    commitSnapshot: vi.fn(),
    sessionToken: 'tok-1',
    allowLegacyApply: false,
    currentTier: 'pro',
    workspaceInstances: undefined,
    sessionStoreId: 'store-session',
    setValidationPanelOpen: vi.fn(),
    isDirty: false,
    pinVerifiedRef: { current: false },
    skipNextLoadRef: { current: false },
    appliedSnapshotRef: { current: null },
    setNodes: vi.fn(),
    setWires: vi.fn(),
    setHistory: vi.fn(),
    setRedo: vi.fn(),
    clearAll: vi.fn(),
    setReloadKey: vi.fn(),
  };
  return { ...deps, ...over };
}

async function flush() {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

beforeEach(() => {
  mocks.verifyPin.mockReset();
  mocks.validate.mockReset();
  mocks.validate.mockReturnValue([]);
  PIN_VERIFIED_SESSIONS.clear();
});

describe('useTopologyEditorApplyPanel - the dirty chip preview', () => {
  it('is null until the canvas is dirty', () => {
    const deps = makeDeps();
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    expect(result.current.dirtySummary).toBeNull();
  });

  it('counts a canvas against the LOADED instances when there are any', () => {
    const deps = makeDeps({
      isDirty: true,
      nodes: [wsNode('ws-1'), wsNode('ws-2', { name: 'Back' })],
      workspaceInstances: [seed(), seed({ instanceId: 'ws-3', name: 'Gone' })],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    expect(result.current.dirtySummary).toEqual({
      created: 1,
      updated: 0,
      archived: 1,
      typeChanged: 0,
    });
  });

  it('synthesises the before-side from the applied snapshot when no instances are loaded', () => {
    const deps = makeDeps({
      isDirty: true,
      nodes: [wsNode('ws-1'), wsNode('ws-2')],
      appliedSnapshotRef: {
        current: {
          nodes: [
            wsNode('ws-1'),
            wsNode('ws-9', { metadata: { typeKey: 'store-pos' } }),
          ],
          wires: [],
        },
      },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    expect(result.current.dirtySummary).toEqual({
      created: 1,
      updated: 0,
      archived: 1,
      typeChanged: 0,
    });
  });

  it('reports a type change as a destructive recreate, not a create plus archive', () => {
    const deps = makeDeps({
      isDirty: true,
      nodes: [wsNode('ws-1', { metadata: { typeKey: 'restaurant-pos' } })],
      workspaceInstances: [seed()],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    expect(result.current.dirtySummary).toEqual({
      created: 0,
      updated: 0,
      archived: 0,
      typeChanged: 1,
    });
  });
});

describe('useTopologyEditorApplyPanel - the Apply gate', () => {
  const blocked = {
    code: 'missing-branch-location',
    messageId: 'topology-validation-missing-branch',
    nodeId: undefined,
  };

  it('opens the issues panel and toasts the block instead of the confirm dialog', async () => {
    const deps = makeDeps();
    mocks.validate.mockReturnValue([blocked, blocked]);
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    expect(mocks.validate).toHaveBeenCalledWith([], [], false, 'pro');
    expect(deps.setValidationPanelOpen).toHaveBeenCalledWith(true);
    expect(deps.addToast).toHaveBeenCalledWith({
      message: 'topology-apply-blocked:2',
      type: 'error',
    });
    expect(result.current.applyConfirmOpen).toBe(false);
    expect(result.current.applyConfirmData).toBeNull();
  });

  it('lets a deliberately dismissed warehouse prompt through', async () => {
    const nodeId = 'wh-1';
    const messageId = 'topology-validation-warehouse-missing-stock-routing';
    const deps = makeDeps({
      resolvedIssues: new Set([topologyIssueKey(nodeId, messageId)]),
    });
    mocks.validate.mockReturnValue([
      { code: 'warehouse-missing-stock-routing', messageId, nodeId },
    ]);
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    expect(deps.setValidationPanelOpen).not.toHaveBeenCalled();
    expect(deps.addToast).not.toHaveBeenCalled();
    expect(result.current.applyConfirmOpen).toBe(true);
  });

  it('previews create, update, archive and the branch store id', async () => {
    const deps = makeDeps({
      nodes: [
        storeNode({ storeProfileId: 'store-branch' }),
        wsNode('ws-1', { name: 'ws-1' }),
        wsNode('ws-2', { name: 'Renamed' }),
        wsNode('ws-new', { name: 'New Pos' }),
      ],
      workspaceInstances: [seed(), seed({ instanceId: 'ws-2', name: 'Old' }), seed({ instanceId: 'ws-gone', name: 'Gone' })],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    const data = result.current.applyConfirmData;
    expect(data).not.toBeNull();
    expect(data?.created).toEqual([{ id: 'ws-new', name: 'New Pos', typeKey: 'store-pos' }]);
    expect(data?.updated).toEqual([{ id: 'ws-2', name: 'Old', typeKey: 'store-pos' }]);
    expect(data?.archived).toEqual([{ id: 'ws-gone', name: 'Gone', typeKey: 'store-pos' }]);
    expect(data?.typeChanged).toEqual([]);
    expect(data?.effectiveStoreId).toBe('store-branch');
    expect(data?.sessionStoreId).toBe('store-session');
  });

  it('falls back from the store prop to its metadata and then to the session store', async () => {
    const metadataDeps = makeDeps({
      nodes: [storeNode({ metadata: { storeProfileId: 'store-meta' } })],
    });
    const first = renderHook(() => useTopologyEditorApplyPanel(metadataDeps));
    await act(async () => {
      await first.result.current.handleApplyClick();
    });
    expect(first.result.current.applyConfirmData?.effectiveStoreId).toBe('store-meta');

    const bareDeps = makeDeps();
    const second = renderHook(() => useTopologyEditorApplyPanel(bareDeps));
    await act(async () => {
      await second.result.current.handleApplyClick();
    });
    expect(second.result.current.applyConfirmData?.effectiveStoreId).toBe('store-session');
  });
});

describe('useTopologyEditorApplyPanel - confirmApply PIN gate', () => {
  it('is a no-op while an apply is already in flight', async () => {
    const deps = makeDeps({ beginApply: vi.fn(() => false) });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('1234', false, 'note');
    });
    expect(answer).toBe(true);
    expect(mocks.verifyPin).not.toHaveBeenCalled();
    expect(deps.onSave).not.toHaveBeenCalled();
    expect(deps.addToast).not.toHaveBeenCalled();
  });

  it('a rejected PIN reopens the dialog and resolves false', async () => {
    const deps = makeDeps();
    mocks.verifyPin.mockResolvedValue(false);
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('0000', false, '');
    });
    expect(answer).toBe(false);
    expect(mocks.verifyPin).toHaveBeenCalledWith('tok-1', '0000');
    expect(result.current.applyConfirmOpen).toBe(true);
    expect(deps.failApply).toHaveBeenCalled();
    expect(deps.onSave).not.toHaveBeenCalled();
  });

  it('refuses without a session and never reaches verifyPin', async () => {
    const deps = makeDeps({ sessionToken: null });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('1234', false, '');
    });
    expect(answer).toBe(false);
    expect(mocks.verifyPin).not.toHaveBeenCalled();
    expect(result.current.applyConfirmOpen).toBe(true);
    expect(deps.failApply).toHaveBeenCalled();
  });

  it('treats a throwing verify as a failed PIN', async () => {
    const deps = makeDeps();
    mocks.verifyPin.mockRejectedValue(new Error('bridge down'));
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('1234', false, '');
    });
    expect(answer).toBe(false);
    expect(result.current.applyConfirmOpen).toBe(true);
    expect(deps.failApply).toHaveBeenCalled();
  });

  it('skips verification once the session PIN is remembered', async () => {
    const pinVerifiedRef = { current: true };
    const deps = makeDeps({ pinVerifiedRef });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(mocks.verifyPin).not.toHaveBeenCalled();
    expect(deps.onSave).toHaveBeenCalled();
  });

  it('remembers the PIN for the session only when asked', async () => {
    mocks.verifyPin.mockResolvedValue(true);
    const rememberDeps = makeDeps();
    const first = renderHook(() => useTopologyEditorApplyPanel(rememberDeps));
    await act(async () => {
      await first.result.current.confirmApply('1234', true, '');
    });
    expect(rememberDeps.pinVerifiedRef.current).toBe(true);
    expect(PIN_VERIFIED_SESSIONS.has('tok-1')).toBe(true);

    PIN_VERIFIED_SESSIONS.clear();
    const forgetDeps = makeDeps();
    const second = renderHook(() => useTopologyEditorApplyPanel(forgetDeps));
    await act(async () => {
      await second.result.current.confirmApply('1234', false, '');
    });
    expect(forgetDeps.pinVerifiedRef.current).toBe(false);
    expect(PIN_VERIFIED_SESSIONS.has('tok-1')).toBe(false);
  });
});

describe('useTopologyEditorApplyPanel - the save', () => {
  it('sends the canvas positionally, then releases the apply on the next tick', async () => {
    const onSave = vi.fn(async () => ({ revision: 12 }));
    const deps = makeDeps({
      nodes: [wsNode('ws-1')],
      wires: [wire('w-1', 'ws-1', 'branch-1')],
      resolvedIssues: new Set(['node:wh-1:msg']),
      onSave,
      pinVerifiedRef: { current: true },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, 'shipped');
    });
    expect(deps.addToast).toHaveBeenCalledWith({
      message: 'topology-apply-status-saving',
      type: 'info',
    });
    expect(onSave).toHaveBeenCalledWith(
      [wsNode('ws-1')],
      [wire('w-1', 'ws-1', 'branch-1')],
      7,
      ['node:wh-1:msg'],
      'shipped',
    );
    expect(deps.commitSnapshot).toHaveBeenCalledWith({
      nodes: [wsNode('ws-1')],
      wires: [wire('w-1', 'ws-1', 'branch-1')],
    });
    await flush();
    expect(deps.finishApply).toHaveBeenCalledWith(12);
    expect(deps.skipNextLoadRef.current).toBe(false);
  });

  it('remaps the committed canvas through the id map and clears history and selection', async () => {
    const onSave = vi.fn(async () => ({ revision: 3, idMap: { 'ws-1': 'ws-fresh' } }));
    const deps = makeDeps({
      nodes: [wsNode('ws-1'), wsNode('ws-2')],
      wires: [wire('w-1', 'ws-1', 'ws-2'), wire('w-2', 'ws-2', 'ws-1'), wire('w-3', 'ws-2', 'ws-2')],
      onSave,
      pinVerifiedRef: { current: true },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(deps.clearAll).toHaveBeenCalled();
    expect(deps.setHistory).toHaveBeenCalledWith([]);
    expect(deps.setRedo).toHaveBeenCalledWith([]);
    const remappedNodes = [wsNode('ws-1', { id: 'ws-fresh' }), wsNode('ws-2')];
    expect(deps.setNodes).toHaveBeenCalledWith(remappedNodes);
    const remappedWires = [
      wire('w-1', 'ws-fresh', 'ws-2'),
      wire('w-2', 'ws-2', 'ws-fresh'),
      wire('w-3', 'ws-2', 'ws-2'),
    ];
    expect(deps.setWires).toHaveBeenCalledWith(remappedWires);
    expect(deps.commitSnapshot).toHaveBeenCalledWith({ nodes: remappedNodes, wires: remappedWires });
    await flush();
    expect(deps.finishApply).toHaveBeenCalledWith(3);
  });

  it('reads a bare record as the id map and keeps the current revision', async () => {
    const onSave = vi.fn(async () => ({ 'ws-1': 'ws-fresh' }));
    const deps = makeDeps({
      nodes: [wsNode('ws-1')],
      wires: [],
      onSave,
      pinVerifiedRef: { current: true },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(deps.setNodes).toHaveBeenCalledWith([wsNode('ws-1', { id: 'ws-fresh' })]);
    await flush();
    expect(deps.finishApply).toHaveBeenCalledWith(7);
  });

  it('leaves the canvas alone when the answer carries no id map', async () => {
    const deps = makeDeps({
      nodes: [wsNode('ws-1')],
      pinVerifiedRef: { current: true },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(deps.clearAll).not.toHaveBeenCalled();
    expect(deps.setNodes).not.toHaveBeenCalled();
    expect(deps.commitSnapshot).toHaveBeenCalledWith({ nodes: [wsNode('ws-1')], wires: [] });
  });

  it('writes the failure before it defers the conflict reload', async () => {
    const conflict = { kind: 'topologyValidation', code: 'topology-revision-conflict', message: 'moved' };
    const onSave = vi.fn(async () => {
      throw new Error(JSON.stringify(conflict));
    });
    const deps = makeDeps({ onSave, pinVerifiedRef: { current: true } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('', false, '');
    });
    expect(answer).toBe(true);
    expect(deps.addToast).toHaveBeenCalledWith({
      message: 'topology-toast-revision-conflict',
      type: 'error',
    });
    expect(deps.failApply).toHaveBeenCalled();
    expect(deps.skipNextLoadRef.current).toBe(false);
    expect(deps.commitSnapshot).not.toHaveBeenCalled();
    await flush();
    expect(deps.setReloadKey).toHaveBeenCalled();
  });

  it('stays quiet on a graph the backend rejected as invalid', async () => {
    const onSave = vi.fn(async () => {
      throw new TopologyApplyValidationError('duplicate node');
    });
    const deps = makeDeps({ onSave, pinVerifiedRef: { current: true } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(deps.addToast).toHaveBeenCalledTimes(1);
    expect(deps.failApply).toHaveBeenCalled();
    expect(deps.finishApply).not.toHaveBeenCalled();
  });

  it('reports an unexpected failure with the localized copy and no raw detail when they agree', async () => {
    const onSave = vi.fn(async () => {
      throw new Error('db is locked');
    });
    const deps = makeDeps({ onSave, pinVerifiedRef: { current: true } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    const copies = vi.mocked(deps.addToast).mock.calls.map(([toast]) => toast.message);
    const saveToast = copies.find((message) => message.indexOf('topology-toast-save-error') === 0);
    expect(saveToast).toBe(
      'topology-toast-save-error: Something went wrong. Please try again.',
    );
    expect(saveToast).not.toContain('db is locked');
    expect(deps.failApply).toHaveBeenCalled();
  });

  it('appends the backend detail when the typed error carries one', async () => {
    const typed = { kind: 'internal', code: 'internal-error', message: 'disk full' };
    const onSave = vi.fn(async () => {
      throw new Error(JSON.stringify(typed));
    });
    const deps = makeDeps({ onSave, pinVerifiedRef: { current: true } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    const copies = vi.mocked(deps.addToast).mock.calls.map(([toast]) => toast.message);
    const saveToast = copies.find((message) => message.indexOf('topology-toast-save-error') === 0);
    expect(saveToast).toContain('(disk full)');
  });

  it('completes the apply even when the parent supplied no save at all', async () => {
    const deps = makeDeps({ onSave: undefined, pinVerifiedRef: { current: true } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    let answer: boolean | undefined;
    await act(async () => {
      answer = await result.current.confirmApply('', false, '');
    });
    expect(answer).toBe(true);
    await flush();
    expect(deps.finishApply).toHaveBeenCalledWith(7);
    expect(deps.commitSnapshot).toHaveBeenCalled();
  });
});
describe('useTopologyEditorApplyPanel - the remaining preview arms', () => {
  it('sizes the before-side from nothing when the canvas has no snapshot', () => {
    const deps = makeDeps({ isDirty: true, nodes: [], appliedSnapshotRef: { current: null } });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    expect(result.current.dirtySummary).toEqual({
      created: 0,
      updated: 0,
      archived: 0,
      typeChanged: 0,
    });
  });

  it('omits purpose and type keys a bare instance and a bare node never carried', () => {
    const deps = makeDeps({
      isDirty: true,
      nodes: [wsNode('ws-1', { metadata: {} })],
      workspaceInstances: [withoutPurpose(seed())],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    // No purpose on either side reads as the generic one, so nothing moved;
    // the point of the case is the two OMIT arms of the before-side builder.
    expect(result.current.dirtySummary).toEqual({
      created: 0,
      updated: 1,
      archived: 0,
      typeChanged: 0,
    });
  });

  it('previews a type change as a destructive recreate with a fresh identity', async () => {
    const deps = makeDeps({
      nodes: [wsNode('ws-1', { name: 'Counter', metadata: { typeKey: 'restaurant-pos' } })],
      workspaceInstances: [seed()],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    const data = result.current.applyConfirmData;
    expect(data?.created).toEqual([]);
    expect(data?.archived).toEqual([]);
    expect(data?.updated).toEqual([]);
    expect(data?.typeChanged).toHaveLength(1);
    expect(data?.typeChanged[0]?.name).toBe('Counter');
    expect(data?.typeChanged[0]?.typeKey).toBe('restaurant-pos');
    expect(data?.typeChanged[0]?.id).toMatch(/^ws-/);
    expect(data?.typeChanged[0]?.id).not.toBe('ws-1');
  });

  it('ignores an id map that is not an object', async () => {
    const onSave = vi.fn(async () => ({ revision: 4, idMap: 'nope' }) as unknown as SaveResult);
    const deps = makeDeps({
      nodes: [wsNode('ws-1')],
      onSave,
      pinVerifiedRef: { current: true },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.confirmApply('', false, '');
    });
    expect(deps.clearAll).not.toHaveBeenCalled();
    expect(deps.commitSnapshot).toHaveBeenCalledWith({ nodes: [wsNode('ws-1')], wires: [] });
  });
});
describe('useTopologyEditorApplyPanel - the before-side arms', () => {
  it('previews loaded instances that carry no purpose key', async () => {
    const deps = makeDeps({
      nodes: [wsNode('ws-1', { metadata: {} })],
      workspaceInstances: [withoutPurpose(seed())],
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    // MEASURED, not assumed: an instance whose purpose_key was OMITTED reads
    // as an update, because planTopologyDiff normalizes the node side with
    // ?? existing.purpose_key ?? 'general' while comparing against the RAW
    // existing.purpose_key. computeTopologyDiff then writes that normalized
    // 'general' back (topologyDiff.ts update builder), so the update is the
    // record that makes the default explicit - not a mis-classification.
    expect(result.current.applyConfirmData?.updated).toEqual([
      { id: 'ws-1', name: 'ws-1', typeKey: 'store-pos' },
    ]);
    expect(result.current.applyConfirmData?.created).toEqual([]);
  });

  it('falls back to the generic type for a snapshot node that never carried one', async () => {
    const deps = makeDeps({
      nodes: [wsNode('ws-1', { metadata: { typeKey: 'kds' } })],
      workspaceInstances: undefined,
      appliedSnapshotRef: {
        current: { nodes: [wsNode('ws-1', { metadata: {} })], wires: [] },
      },
    });
    const { result } = renderHook(() => useTopologyEditorApplyPanel(deps));
    await act(async () => {
      await result.current.handleApplyClick();
    });
    // A kds node over a store-pos snapshot is a destructive recreate.
    expect(result.current.applyConfirmData?.typeChanged).toHaveLength(1);
    expect(result.current.applyConfirmData?.typeChanged[0]?.typeKey).toBe('kds');
  });
});
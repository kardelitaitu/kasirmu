// ── applyTopologyWithDiagram unit tests ────────────────────────────
//
// TopologyScreen.test.tsx drives this helper end-to-end, but only through the
// happy shapes its fixtures build: one rename, one create, one archive. The
// helper's own contract is wider — it is the boundary where a backend answer
// with no committed revision must become a thrown error, where a refresh
// failure must stay non-fatal, and where the diagram payload must carry every
// optional field of a node and a wire. Those arms live here, driven through
// the real normalize/validate/diff stack with only the two IPC calls mocked.

import { beforeEach, describe, expect, it, vi } from 'vitest';

const { mockApply, mockList } = vi.hoisted(() => ({
  mockApply: vi.fn(),
  mockList: vi.fn(),
}));

vi.mock('@/api/topology', () => ({ applyTopologyDiff: mockApply }));
vi.mock('@/api/workspaces', () => ({ listWorkspacesScoped: mockList }));

import type { WorkspaceDto } from '@/api/workspaces';
import {
  applyTopologyWithDiagram,
  TopologyApplyValidationError,
  type ApplyContext,
} from '@/features/locations/topologyApply';
import { isTopologyInstance, topologyIssueKey } from '@/features/locations/topologyContract';
import type {
  TopologyNodeData,
  TopologyWireData,
} from '@/features/locations/NodeTopologyEditor';

// ── Fixtures ──────────────────────────────────────────────────────

const stores = [{
  id: 'store-1', name: 'Main Street', is_primary: true, address: '', tax_id: '',
  currency: 'USD', timezone: 'UTC', created_at: '', updated_at: '',
}];

const loadedInstances: WorkspaceDto[] = [{
  instance_id: 'ws-existing',
  type_key: 'store-pos',
  store_id: 'store-1',
  store_name: 'Main Street',
  purpose_key: 'checkout',
  name: 'Front Register',
  description: 'Old desc',
  icon: 'pos',
  layout_mode: 'sidebar',
  colour: null,
  is_default: false,
}];

function storeNode(overrides: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return {
    id: 'store-1', type: 'store', name: 'Main Street', storeProfileId: 'store-1',
    x: 0, y: 0, ...overrides,
  };
}

function wsNode(overrides: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return {
    id: 'ws-existing', type: 'workspace', name: 'Front Register', x: 320, y: 0,
    metadata: { typeKey: 'store-pos', purposeKey: 'checkout' }, ...overrides,
  };
}

function whNode(overrides: Partial<TopologyNodeData> = {}): TopologyNodeData {
  return {
    id: 'wh-1', type: 'warehouse', name: 'Gudang', x: 640, y: 0,
    // A design-time capacity is what makes the "route stock in" prompt apply.
    metadata: { typeKey: 'warehouse', purposeKey: 'stock-control', capacity: 100, stock: 0 },
    ...overrides,
  };
}

function locationWire(overrides: Partial<TopologyWireData> = {}): TopologyWireData {
  return {
    id: 'w-location', fromNodeId: 'store-1', fromPort: 'right', fromPortId: 'location-out',
    toNodeId: 'ws-existing', toPort: 'left', toPortId: 'location-in',
    relationshipType: 'location', direction: 'one-way', ...overrides,
  };
}

function makeCtx(overrides: Partial<ApplyContext> = {}): ApplyContext {
  return {
    sessionToken: 'tok-1',
    workspaceInstances: loadedInstances,
    stores,
    licenseTier: 'premium',
    branchId: 'branch-1',
    baseRevision: 7,
    resolvedIssueKeys: [],
    changeNote: 'rename front register',
    ...overrides,
  };
}

const toast = vi.fn();
const l10n = {
  getString: vi.fn((key: string, vars?: Record<string, string | number>) =>
    vars ? `${key}|${JSON.stringify(vars)}` : key),
};

function payloadOf(callIndex = 0): unknown[] {
  const call = mockApply.mock.calls[callIndex];
  if (!call) throw new Error('applyTopologyDiff was not called');
  return call as unknown[];
}

beforeEach(() => {
  mockApply.mockReset();
  mockList.mockReset();
  toast.mockReset();
  l10n.getString.mockClear();
});

// ── Validation boundary ───────────────────────────────────────────

describe('applyTopologyWithDiagram — validation boundary', () => {
  it('toasts and throws on a blocking validation error, before any IPC', async () => {
    const dup = storeNode();
    await expect(
      applyTopologyWithDiagram([dup, storeNode()], [], makeCtx(), toast, l10n),
    ).rejects.toBeInstanceOf(TopologyApplyValidationError);

    expect(mockApply).not.toHaveBeenCalled();
    expect(toast).toHaveBeenCalledWith('topology-validation-duplicate-node', 'error');
    const err = await applyTopologyWithDiagram([dup, storeNode()], [], makeCtx(), toast, l10n)
      .catch((e: unknown) => e);
    expect((err as Error).message).toBe('topology-validation-duplicate-node');
  });

  it('blocks on an UNDISMISSED warehouse-stock-routing issue', async () => {
    // The same issue that the dismissal above lets through must block when the
    // operator has not dismissed it — otherwise the resolved-key filter would
    // be an unconditional bypass.
    const nodes = [storeNode(), wsNode(), whNode()];
    const whWire = locationWire({ id: 'w-wh', toNodeId: 'wh-1', toPortId: 'location-in' });
    const err = await applyTopologyWithDiagram(
      nodes, [locationWire(), whWire], makeCtx({ resolvedIssueKeys: [] }), toast, l10n,
    ).catch((e: unknown) => e);

    expect(err).toBeInstanceOf(TopologyApplyValidationError);
    expect((err as Error).message).toBe('topology-validation-warehouse-missing-stock-routing');
    expect(mockApply).not.toHaveBeenCalled();
  });

  it('lets a dismissed warehouse-stock-routing issue through to the diff', async () => {
    // A warehouse with no stock wire is the one issue the operator may resolve
    // by hand; the key must be the contract's own topologyIssueKey format or
    // the dismissal silently stops working.
    const nodes = [storeNode(), wsNode(), whNode()];
    const whWire = locationWire({ id: 'w-wh', toNodeId: 'wh-1', toPortId: 'location-in' });
    const wires = [locationWire(), whWire];
    mockApply.mockResolvedValue({ revision: 8 });
    mockList.mockResolvedValue(loadedInstances);

    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    const resolvedOnly = await applyTopologyWithDiagram(
      nodes, wires, makeCtx({ resolvedIssueKeys: [topologyIssueKey('wh-1', 'topology-validation-warehouse-missing-stock-routing')] }),
      toast, l10n,
    ).catch((e: unknown) => e);
    warn.mockRestore();

    // The UNdismissed twin above proves this issue is the only blocker, so the
    // dismissal must carry the apply all the way through.
    expect((resolvedOnly as { revision: number }).revision).toBe(8);
    expect(mockApply).toHaveBeenCalledTimes(1);
  });
});

// ── Committed-revision guard ──────────────────────────────────────

describe('applyTopologyWithDiagram — the committed-revision guard', () => {
  it('throws when the backend answers null instead of a revision', async () => {
    mockApply.mockResolvedValue(null);
    await expect(
      applyTopologyWithDiagram([storeNode(), wsNode()], [locationWire()], makeCtx(), toast, l10n),
    ).rejects.toThrow('topology Apply returned no committed revision');
  });

  it('throws when the revision is not a safe integer', async () => {
    mockApply.mockResolvedValue({ revision: 1.5 });
    await expect(
      applyTopologyWithDiagram([storeNode(), wsNode()], [locationWire()], makeCtx(), toast, l10n),
    ).rejects.toThrow('topology Apply returned no committed revision');
  });

  it('throws when the revision is negative', async () => {
    mockApply.mockResolvedValue({ revision: -1 });
    await expect(
      applyTopologyWithDiagram([storeNode(), wsNode()], [locationWire()], makeCtx(), toast, l10n),
    ).rejects.toThrow('topology Apply returned no committed revision');
  });
});

// ── Payload completeness ──────────────────────────────────────────

describe('applyTopologyWithDiagram — the diagram payload', () => {
  it('carries every optional node and wire field, and remaps a type change', async () => {
    // A type change is archive + recreate under a NEW instance id, and every
    // wire that pointed at the old id must follow it — otherwise the apply
    // leaves the canvas wired to an instance it just deleted.
    mockApply.mockResolvedValue({ revision: 9 });
    mockList.mockResolvedValue(loadedInstances);

    const nodes: TopologyNodeData[] = [
      storeNode({ subtitle: 'HQ', tierRequirement: 'pro', telemetryBadge: 'HOT', telemetryStatus: 'warning' }),
      wsNode({
        metadata: { typeKey: 'restaurant-pos', purposeKey: 'dining-room', note: 'kept' },
        subtitle: 'Dine in',
        tierRequirement: 'enterprise',
        telemetryBadge: 'OK',
        telemetryStatus: 'online',
      }),
    ];
    const wires: TopologyWireData[] = [locationWire({
      label: 'feeds',
      bends: [{ x: 1, y: 2 }],
      id: 'w-location',
    })];

    const result = await applyTopologyWithDiagram(nodes, wires, makeCtx(), toast, l10n);

    const args = payloadOf();
    const diagramNodes = args[4] as Array<Record<string, unknown>>;
    const diagramWires = args[5] as Array<Record<string, unknown>>;

    const storePayload = diagramNodes.find((n) => n['type'] === 'store')!;
    expect(storePayload).toMatchObject({
      id: 'store-1', name: 'Main Street', store_profile_id: 'store-1',
      subtitle: 'HQ', tier_requirement: 'pro', telemetry_badge: 'HOT', telemetry_status: 'warning',
    });
    expect(storePayload['metadata']).toEqual({ storeProfileId: 'store-1' });

    const wsPayload = diagramNodes.find((n) => n['type'] === 'workspace')!;
    const newId = String(wsPayload['id']);
    expect(newId).not.toBe('ws-existing');
    // computeTopologyDiff's default id maker prefixes the fresh UUID.
    expect(newId).toMatch(/^ws-[0-9a-f]{8}-[0-9a-f]{4}-/);
    expect(wsPayload['metadata']).toEqual({
      typeKey: 'restaurant-pos', purposeKey: 'dining-room', note: 'kept', persisted: true,
    });

    // The wire follows the recreated instance, keeps its geometry and label,
    // and carries the semantic ports from the normalized graph.
    expect(diagramWires[0]).toMatchObject({
      id: 'w-location', from_node_id: 'store-1', to_node_id: newId,
      label: 'feeds', bends: [{ x: 1, y: 2 }], from_port: 'right', to_port: 'left',
      from_port_id: 'location-out', to_port_id: 'location-in', relationship_type: 'location',
    });

    expect(result.idMap).toEqual({ 'ws-existing': newId });
    expect(result.refreshedInstances?.map((w) => w.instance_id)).toEqual(['ws-existing']);
    expect(args[8]).toMatch(/^[0-9a-f-]{36}$/);
    expect(args[9]).toEqual([]);
    expect(args[10]).toBe('rename front register');
    // A type change rides the recreate vector: it is counted ONCE, as
    // typeChanged, and excluded from created/archived/updated alike.
    expect(toast).toHaveBeenCalledWith(
      'topology-toast-saved|{"created":0,"updated":0,"archived":0,"typeChanged":1}', 'success');
  });

  it('defaults a missing baseRevision to 0 and a missing resolved list to []', async () => {
    mockApply.mockResolvedValue({ revision: 3 });
    mockList.mockResolvedValue([]);

    // Both fields are typed required; the ?? arms exist for callers that build
    // a partial context (the editor's Save path can pass neither).
    const ctx = {
      ...makeCtx({ baseRevision: undefined }),
      resolvedIssueKeys: undefined,
    } as unknown as ApplyContext;

    // A legacy wire carries no label, bends or presentation ports; the
    // semantic ports are inferred and still travel in the payload.
    // exactOptionalPropertyTypes forbids passing explicit undefined, so the
    // legacy wire is spelled as a bare literal with the fields ABSENT.
    const legacyWire: TopologyWireData = {
      id: 'w-location', fromNodeId: 'store-1', toNodeId: 'ws-existing', direction: 'one-way',
    };
    // A bare node: no metadata, no storeProfileId — the payload must not carry
    // an empty metadata object for it.
    const printer: TopologyNodeData = { id: 'hw-1', type: 'hardware', name: 'Printer', x: 0, y: 480 };
    const result = await applyTopologyWithDiagram([storeNode(), wsNode(), printer], [legacyWire], ctx, toast, l10n);

    const args = payloadOf();
    expect(args[7]).toBe(0);
    expect(args[9]).toEqual([]);
    expect(result.idMap).toBeUndefined();
    expect(result.refreshedInstances).toEqual([]);
    const diagramNodes = payloadOf()[4] as Array<Record<string, unknown>>;
    const bare = diagramNodes.find((n) => n['id'] === 'hw-1')!;
    expect(bare['metadata']).toBeUndefined();
    expect(Object.keys(bare).sort()).toEqual(['id', 'name', 'type', 'x', 'y']);
  });
});

// ── Ceiling, measured ─────────────────────────────────────────────
//
// applyTopology.diagramWires has a legacy fallback: when a wire's id is not
// found in the normalized graph it copies fromPortId/toPortId/
// relationshipType straight off the input wire (topologyApply.ts:242-246).
// That branch cannot run: normalizeTopologyGraph maps EVERY input wire into
// semanticGraph.wires with the SAME id (topologyContract.ts:429-445, one
// map() over the input array, id passed through verbatim), so the find()
// above it always matches. The six statements there are dead; the case in
// "the diagram payload" pins the live half (semantic ports win) instead of
// pretending to exercise the fallback.

// ── Refresh is best-effort ────────────────────────────────────────

describe('applyTopologyWithDiagram — the post-apply refresh', () => {
  it('keeps the result when the refresh read fails', async () => {
    mockApply.mockResolvedValue({ revision: 11 });
    mockList.mockRejectedValue(new Error('offline'));

    const result = await applyTopologyWithDiagram(
      [storeNode(), wsNode()], [locationWire()], makeCtx(), toast, l10n);

    expect(result.revision).toBe(11);
    expect(result.refreshedInstances).toBeUndefined();
    expect(toast).toHaveBeenCalledTimes(1);
  });

  it('still returns the id map when the refresh fails after a type change', async () => {
    // The caller repoints its canvas from idMap; losing it because a
    // best-effort refresh failed would leave the diagram wired to the
    // archived instance.
    mockApply.mockResolvedValue({ revision: 13 });
    mockList.mockRejectedValue(new Error('offline'));

    const nodes: TopologyNodeData[] = [storeNode(), wsNode({
      metadata: { typeKey: 'restaurant-pos', purposeKey: 'dining-room' },
    })];
    const result = await applyTopologyWithDiagram(nodes, [locationWire()], makeCtx(), toast, l10n);

    expect(result.revision).toBe(13);
    expect(result.refreshedInstances).toBeUndefined();
    expect(Object.keys(result.idMap ?? {})).toEqual(['ws-existing']);
    expect((result.idMap ?? {})['ws-existing']).toMatch(/^ws-/);
  });

  it('filters the refreshed list with the contract predicate', async () => {
    const mixed: WorkspaceDto[] = [
      ...loadedInstances,
      { ...loadedInstances[0]!, instance_id: 'ws-kds', type_key: 'kds' },
      { ...loadedInstances[0]!, instance_id: 'not-topology', type_key: 'hardware' as unknown as string },
    ];
    mockApply.mockResolvedValue({ revision: 12 });
    mockList.mockResolvedValue(mixed);

    const result = await applyTopologyWithDiagram(
      [storeNode(), wsNode()], [locationWire()], makeCtx(), toast, l10n);

    expect(result.refreshedInstances?.map((w) => w.instance_id))
      .toEqual(mixed.filter(isTopologyInstance).map((w) => w.instance_id));
  });
});

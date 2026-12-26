// ── Topology editor: the wire-commit controller ────────────────────
//
// useTopologyEditorWireCommit owns the three callbacks that turn a port
// gesture into a wire (ADR #34). The editor suites drive it end to end through
// 550 render-and-interact tests, which is why most of commitWire was already
// covered — but every guard that needs a REFUSAL, a deleted endpoint or a
// cancelled gesture stayed dark, because those are hard to stage through the
// canvas.
//
// Testing the hook directly is the right seam: it takes every piece of parent
// state as a deps field (refs, the node map, the picker payload, the
// connection reducer callbacks), so each guard can be staged exactly.
//
// Pairing table facts used below (ui/src/features/locations/topologySemantics.json,
// NODE_KIND_REGISTRY at topologyCard.ts:600):
//   branch-location right  -> location-out   pairs with workspace left location-in  ('location')
//   workspace:store-pos right[0] stock-out   -> warehouse left[2] stock-in          ('stock-routing')
//   workspace:store-pos right[1] transfer-out-> warehouse left[3] transfer-in       ('inventory-transfer')
//   workspace:kds right       ticket-out     -> hardware left[1] ticket-in          ('ticket-routing')

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useTopologyEditorWireCommit, type TopologyWireCommitDeps } from '@/features/locations/nodeTopologyEditorWireCommit';
import type { TopologyNodeData, TopologyWireData } from '@/features/locations/nodeTopologyEditorTypes';
import type { TopologyPickerState } from '@/features/locations/nodeTopologyEditorConnectionState';

function node(
  id: string,
  type: TopologyNodeData['type'],
  metadata?: Record<string, unknown>,
): TopologyNodeData {
  return { id, type, name: id, x: 0, y: 0, ...(metadata ? { metadata } : {}) };
}

const store = node('store-1', 'store');
const pos = node('pos-1', 'workspace', { typeKey: 'store-pos' });
const warehouse = node('wh-1', 'warehouse');
const kds = node('kds-1', 'workspace', { typeKey: 'kds' });
const printer = node('printer-1', 'hardware');
const secondStore = node('store-2', 'store');
const warehouse2 = node('wh-2', 'warehouse');

const pairStorePos = { fromPortId: 'location-out', toPortId: 'location-in', relationshipType: 'location', labelId: 'x' } as const;
const pairStock = { fromPortId: 'stock-out', toPortId: 'stock-in', relationshipType: 'stock-routing', labelId: 'x' } as const;
const pairTransfer = { fromPortId: 'transfer-out', toPortId: 'transfer-in', relationshipType: 'inventory-transfer', labelId: 'x' } as const;
const pairTicket = { fromPortId: 'ticket-out', toPortId: 'ticket-in', relationshipType: 'ticket-routing', labelId: 'x' } as const;

const getString = vi.fn((id: string, args?: Record<string, unknown>) =>
  args && 'priority' in args ? id + '#' + String(args['priority']) : id,
);

type WiresBox = { current: TopologyWireData[] };

function buildDeps(overrides: Partial<TopologyWireCommitDeps> = {}) {
  const wiresBox: WiresBox = { current: [] };
  const stateBox = { wires: [] as TopologyWireData[] };
  const pushHistory = vi.fn();
  const deps: TopologyWireCommitDeps = {
    wiresRef: wiresBox,
    pushHistoryRef: { current: pushHistory },
    nodeMap: new Map([store, pos, warehouse, warehouse2, kds, printer, secondStore].map((n) => [n.id, n])),
    warehouseTierAllowed: true,
    addToast: vi.fn(),
    // The deps field carries Fluent's getString signature; the spy narrows its
    // argument map so the assertions can read the priority it was handed.
    l10n: { getString: getString as unknown as TopologyWireCommitDeps['l10n']['getString'] },
    cancelRelationshipPicker: vi.fn(),
    setWires: vi.fn((value) => {
      const next = typeof value === 'function' ? value(stateBox.wires) : value;
      stateBox.wires = next;
    }),
    relationshipPicker: null,
    connectingFromNodeId: null,
    connectingFromPort: null,
    connectingFromVariantIndex: 0,
    beginConnection: vi.fn(),
    cancelConnection: vi.fn(),
    openPicker: vi.fn(),
    setPreviewCursor: vi.fn(),
    ...overrides,
  };
  return { deps, wiresBox, stateBox, pushHistory };
}

function mouseEvent(): React.MouseEvent {
  return { stopPropagation: vi.fn() } as unknown as React.MouseEvent;
}

beforeEach(() => {
  getString.mockClear();
});

describe('useTopologyEditorWireCommit — picker commits', () => {
  it('does nothing when no picker is open', () => {
    const { deps } = buildDeps();
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStorePos);

    expect(deps.setWires).not.toHaveBeenCalled();
    expect(deps.cancelRelationshipPicker).not.toHaveBeenCalled();
  });

  it('cancels when the source node was deleted underneath the dialog', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'gone', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'pos-1', toPort: 'left', toVariantIndex: 0, options: [pairStorePos],
    };
    const { deps } = buildDeps({ relationshipPicker: picker });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStorePos);

    expect(deps.cancelRelationshipPicker).toHaveBeenCalledTimes(1);
    expect(deps.setWires).not.toHaveBeenCalled();
  });

  it('cancels when the target node was deleted underneath the dialog', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'store-1', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'gone', toPort: 'left', toVariantIndex: 0, options: [pairStorePos],
    };
    const { deps } = buildDeps({ relationshipPicker: picker });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStorePos);

    expect(deps.cancelRelationshipPicker).toHaveBeenCalledTimes(1);
    expect(deps.setWires).not.toHaveBeenCalled();
  });

  it('commits the chosen relationship with a history push and the generic label', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'store-1', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'pos-1', toPort: 'left', toVariantIndex: 0, options: [pairStorePos],
    };
    const { deps, stateBox, pushHistory } = buildDeps({ relationshipPicker: picker });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStorePos);

    expect(pushHistory).toHaveBeenCalledTimes(1);
    expect(stateBox.wires).toHaveLength(1);
    const wire = stateBox.wires[0]!;
    expect(wire.id).toMatch(/^wire-/);
    expect(wire).toMatchObject({
      fromNodeId: 'store-1', fromPort: 'right', toNodeId: 'pos-1', toPort: 'left',
      direction: 'one-way', label: 'topology-wire-label-connected',
      fromPortId: 'location-out', toPortId: 'location-in', relationshipType: 'location',
    });
    expect(deps.cancelRelationshipPicker).toHaveBeenCalledTimes(1);
  });

  it('refuses a duplicate through the picker: toast, cancel, no history, no wire', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'store-1', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'pos-1', toPort: 'left', toVariantIndex: 0, options: [pairStorePos],
    };
    const { deps, wiresBox, stateBox, pushHistory } = buildDeps({ relationshipPicker: picker });
    wiresBox.current = [{
      id: 'wire-legacy', fromNodeId: 'store-1', fromPort: 'right', toNodeId: 'pos-1', toPort: 'left',
      direction: 'one-way', label: 'Connected',
    }];
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStorePos);

    expect(deps.addToast).toHaveBeenCalledWith({ message: 'topology-toast-wire-duplicate', type: 'warning' });
    expect(deps.cancelRelationshipPicker).toHaveBeenCalledTimes(1);
    expect(pushHistory).not.toHaveBeenCalled();
    expect(stateBox.wires).toHaveLength(0);
  });

  it('refuses the Pro-tier stock fallback and names that copy', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'pos-1', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'wh-1', toPort: 'left', toVariantIndex: 2, options: [pairStock],
    };
    const { deps, wiresBox } = buildDeps({ relationshipPicker: picker, warehouseTierAllowed: false });
    // A stock wire to the OTHER warehouse: the population gate counts it, but
    // it cannot trip the duplicate gate for the pair under test.
    wiresBox.current = [{
      id: 'wire-existing', fromNodeId: 'pos-1', fromPort: 'right', toNodeId: 'wh-2', toPort: 'left',
      direction: 'one-way', label: 'Stock', relationshipType: 'stock-routing', toPortId: 'stock-in',
    }];
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairStock);

    expect(deps.addToast).toHaveBeenCalledWith({ message: 'topology-toast-fallback-warehouse', type: 'warning' });
    expect(deps.setWires).not.toHaveBeenCalled();
  });
});

describe('useTopologyEditorWireCommit — wire labels', () => {
  function commitWarehouseWire(option: typeof pairStock | typeof pairTransfer, targetVariant: number, wires: TopologyWireData[] = [], tierAllowed = true) {
    const picker: TopologyPickerState = {
      fromNodeId: 'pos-1', fromPort: 'right', fromVariantIndex: option === pairStock ? 0 : 1,
      toNodeId: 'wh-1', toPort: 'left', toVariantIndex: targetVariant, options: [option],
    };
    const built = buildDeps({ relationshipPicker: picker, warehouseTierAllowed: tierAllowed });
    built.wiresBox.current = wires;
    built.stateBox.wires = wires;
    const { result } = renderHook(() => useTopologyEditorWireCommit(built.deps));
    result.current.commitPickerOption(option as never);
    return built;
  }

  it('labels the first stock wire as the primary deduction', () => {
    const { stateBox } = commitWarehouseWire(pairStock, 2);
    expect(stateBox.wires[0]!.label).toBe('topology-wire-label-stock-deduct#1');
    expect(getString).toHaveBeenCalledWith('topology-wire-label-stock-deduct', { priority: 1 });
  });

  it('labels a later stock wire as the fallback, numbered', () => {
    const existing: TopologyWireData = {
      id: 'wire-a', fromNodeId: 'pos-1', fromPort: 'right', toNodeId: 'wh-2', toPort: 'left',
      direction: 'one-way', label: 'Stock', relationshipType: 'stock-routing', toPortId: 'stock-in',
    };
    const { stateBox } = commitWarehouseWire(pairStock, 2, [existing]);
    expect(stateBox.wires).toHaveLength(2);
    expect(stateBox.wires[1]!.label).toBe('topology-wire-label-fallback#2');
    expect(getString).toHaveBeenCalledWith('topology-wire-label-fallback', { priority: 2 });
  });

  it('labels a transfer as a transfer even with a stock wire present', () => {
    const existing: TopologyWireData = {
      id: 'wire-a', fromNodeId: 'pos-1', fromPort: 'right', toNodeId: 'wh-2', toPort: 'left',
      direction: 'one-way', label: 'Stock', relationshipType: 'stock-routing', toPortId: 'stock-in',
    };
    const { stateBox } = commitWarehouseWire(pairTransfer, 3, [existing]);
    expect(stateBox.wires[1]!.label).toBe('topology-wire-label-transfer');
  });

  it('labels a ticket-routing wire through its own copy', () => {
    const picker: TopologyPickerState = {
      fromNodeId: 'kds-1', fromPort: 'right', fromVariantIndex: 0,
      toNodeId: 'printer-1', toPort: 'left', toVariantIndex: 1, options: [pairTicket],
    };
    const { deps, stateBox } = buildDeps({ relationshipPicker: picker });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.commitPickerOption(pairTicket);

    expect(stateBox.wires[0]!.label).toBe('topology-wire-label-ticket');
  });
});

describe('useTopologyEditorWireCommit — port clicks', () => {
  it('refuses to arm a connection from an input port', () => {
    const { deps } = buildDeps();
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.handlePortClick(mouseEvent(), 'pos-1', 'left');

    expect(deps.addToast).toHaveBeenCalledWith({ message: 'topology-port-input-only', type: 'info' });
    expect(deps.beginConnection).not.toHaveBeenCalled();
  });

  it('arms a connection from an output port and clears the ghost cursor', () => {
    const { deps } = buildDeps();
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.handlePortClick(mouseEvent(), 'store-1', 'right', 1);

    expect(deps.beginConnection).toHaveBeenCalledWith('store-1', 'right', 1);
    expect(deps.setPreviewCursor).toHaveBeenCalledWith(null);
  });

  it('drops the gesture when the same node is clicked again', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.handlePortClick(mouseEvent(), 'store-1', 'right');

    expect(deps.cancelConnection).toHaveBeenCalledTimes(1);
    expect(deps.addToast).not.toHaveBeenCalled();
  });

  it('refuses an incompatible target and drops the gesture', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.handlePortClick(mouseEvent(), 'store-2', 'left');

    expect(deps.addToast).toHaveBeenCalledWith({ message: 'topology-wire-incompatible', type: 'warning' });
    expect(deps.cancelConnection).toHaveBeenCalledTimes(1);
    expect(deps.setWires).not.toHaveBeenCalled();
  });

  it('commits a compatible drop straight through, without opening the picker', () => {
    const { deps, stateBox, pushHistory } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    result.current.handlePortClick(mouseEvent(), 'pos-1', 'left');

    expect(deps.openPicker).not.toHaveBeenCalled();
    expect(pushHistory).toHaveBeenCalledTimes(1);
    expect(stateBox.wires).toHaveLength(1);
    expect(stateBox.wires[0]).toMatchObject({ fromNodeId: 'store-1', toNodeId: 'pos-1', relationshipType: 'location' });
  });
});

describe('useTopologyEditorWireCommit — isPortCompatible', () => {
  it('is false without an armed connection', () => {
    const { deps } = buildDeps();
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    expect(result.current.isPortCompatible('pos-1', 'left')).toBe(false);
  });

  it('is false for the source node itself', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    expect(result.current.isPortCompatible('store-1', 'left')).toBe(false);
  });

  it('is false for an output port', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    expect(result.current.isPortCompatible('pos-1', 'right')).toBe(false);
  });

  it('is false when the armed source is no longer in the node map', () => {
    // A node deleted mid-gesture: the connection reducer still names it, but
    // the map has dropped it. The guard must answer false, not throw.
    const { deps } = buildDeps({ connectingFromNodeId: 'vanished', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    expect(result.current.isPortCompatible('pos-1', 'left')).toBe(false);
  });

  it('is true for a pair the semantics table admits, false otherwise', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'store-1', connectingFromPort: 'right' });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    expect(result.current.isPortCompatible('pos-1', 'left')).toBe(true);
    expect(result.current.isPortCompatible('second-store-not-in-map', 'left')).toBe(false);
    expect(result.current.isPortCompatible('warehouse-not-in-map', 'left')).toBe(false);
  });

  it('resolves the STACKED warehouse row named by the variant index', () => {
    const { deps } = buildDeps({ connectingFromNodeId: 'pos-1', connectingFromPort: 'right', connectingFromVariantIndex: 0 });
    const { result } = renderHook(() => useTopologyEditorWireCommit(deps));

    // store-pos right[0] is stock-out, which pairs with warehouse left[2] stock-in only.
    expect(result.current.isPortCompatible('wh-1', 'left', 0)).toBe(false);
    expect(result.current.isPortCompatible('wh-1', 'left', 2)).toBe(true);
  });
});

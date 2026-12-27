import { describe, expect, it, vi, beforeEach } from 'vitest';
import { renderHook } from '@testing-library/react';
import { useTopologyEditorKeyboard, type TopologyKeyboardDeps } from '@/features/locations/nodeTopologyEditorKeyboard';
import type { TopologyNodeData } from '@/features/locations/nodeTopologyEditorTypes';

// ── Driving the canvas keyboard controller directly ────────────────
// The editor suites drive this hook through the whole component, which
// means the arms whose deps are always falsy there (an open relationship
// picker, an open migration dialog, a finder overlay, a Branch-Location-only
// selection, a batch delete) never run. Staging the deps IS the seam: the
// hook takes every piece of state as an argument, so a case can hand it the
// state that used to be unreachable.

const node = (id: string, x: number, y: number): TopologyNodeData => ({
  id,
  type: 'workspace',
  name: id,
  x,
  y,
});

interface Harness {
  deps: TopologyKeyboardDeps;
  rerenderWith(over: Partial<TopologyKeyboardDeps>): void;
}

function makeHarness(over: Partial<TopologyKeyboardDeps> = {}): Harness {
  let deps = baseDeps(over);
  const view = renderHook(() => useTopologyEditorKeyboard(deps), {
    initialProps: undefined,
  });
  return {
    get deps() {
      return deps;
    },
    rerenderWith(next: Partial<TopologyKeyboardDeps>) {
      deps = { ...deps, ...next };
      view.rerender(undefined);
    },
  };
}

function baseDeps(over: Partial<TopologyKeyboardDeps> = {}): TopologyKeyboardDeps {
  const canvas = document.createElement('div');
  Object.defineProperty(canvas, 'clientWidth', { value: 2000, configurable: true });
  Object.defineProperty(canvas, 'clientHeight', { value: 1200, configurable: true });
  return {
    selectedNodeIds: new Set<string>(),
    selectedWireId: null,
    wires: [],
    pushHistory: vi.fn(),
    popUndo: vi.fn(),
    popRedo: vi.fn(),
    confirmDelete: null,
    confirmDeleteMany: null,
    pan: { x: 0, y: 0 },
    zoom: 1,
    deleteNodes: vi.fn(),
    relationshipPicker: null,
    cancelRelationshipPicker: vi.fn(),
    selectAllNodes: vi.fn(),
    duplicateSelection: vi.fn(),
    copySelection: vi.fn(),
    pasteClipboard: vi.fn(),
    nodes: [],
    startNodeRename: vi.fn(),
    zoomToFit: vi.fn(),
    zoomBy: vi.fn(),
    resetView: vi.fn(),
    snapEnabled: false,
    cancelDuplicateDrag: vi.fn(),
    cancelNodeMove: vi.fn(),
    convertDragToDuplicate: vi.fn(),
    cancelBendDrag: vi.fn(),
    finderOpen: false,
    clearSelection: vi.fn(),
    setNodes: vi.fn(),
    migrationOpen: false,
    cancelConnection: vi.fn(),
    cancelMarquee: vi.fn(),
    clearAll: vi.fn(),
    userInteractedRef: { current: false },
    migrationDismissedRef: { current: false },
    handleAddNodeRef: { current: null },
    dragStartRef: { current: new Map() },
    duplicateDragRef: { current: false },
    bendDragRef: { current: null },
    dragHasMovedRef: { current: false },
    marqueeStartRef: { current: null },
    nudgeSessionRef: { current: null },
    canvasRef: { current: canvas },
    setFinderOpen: vi.fn(),
    setMigrationOpen: vi.fn(),
    setConfirmDelete: vi.fn(),
    setConfirmDeleteMany: vi.fn(),
    setAlignmentGuide: vi.fn(),
    GRID_SIZE: 24,
    NUDGE_COALESCE_MS: 1500,
    snap: (v: number) => Math.round(v / 24) * 24,
    isBranchLocation: () => false,
    ...over,
  };
}

function press(init: KeyboardEventInit) {
  document.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...init }));
}

describe('useTopologyEditorKeyboard — the dialog, finder and nudge seams (round 157)', () => {
  beforeEach(() => {
    document.body.innerHTML = '';
  });

  it('lets the relationship picker own the keyboard while it is open', () => {
    const cancelRelationshipPicker = vi.fn();
    const h = makeHarness({ relationshipPicker: {} as TopologyKeyboardDeps['relationshipPicker'], cancelRelationshipPicker });

    press({ key: 'Escape' });
    expect(cancelRelationshipPicker).toHaveBeenCalledTimes(1);

    press({ key: 'Delete' });
    press({ key: 'ArrowDown' });
    expect(h.deps.deleteNodes).not.toHaveBeenCalled();
    expect(h.deps.setConfirmDelete).not.toHaveBeenCalled();
    expect(h.deps.pushHistory).not.toHaveBeenCalled();
  });

  it('dismisses the legacy migration dialog on Escape and swallows everything else', () => {
    const h = makeHarness({ migrationOpen: true });

    press({ key: 'Delete' });
    expect(h.deps.setMigrationOpen).not.toHaveBeenCalled();

    press({ key: 'Escape' });
    expect(h.deps.migrationDismissedRef.current).toBe(true);
    expect(h.deps.setMigrationOpen).toHaveBeenCalledWith(false);
  });

  it('closes the finder overlay on Escape before clearing the selection', () => {
    const setFinderOpen = vi.fn();
    const h = makeHarness({ finderOpen: true, setFinderOpen });

    press({ key: 'Escape' });
    expect(setFinderOpen).toHaveBeenCalledWith(false);
    expect(h.deps.clearSelection).not.toHaveBeenCalled();
    expect(h.deps.clearAll).not.toHaveBeenCalled();
  });

  it('refuses a delete when every selected node is a Branch Location anchor', () => {
    const h = makeHarness({
      selectedNodeIds: new Set(['store-1']),
      isBranchLocation: (id: string) => id === 'store-1',
    });

    press({ key: 'Delete' });
    expect(h.deps.deleteNodes).not.toHaveBeenCalled();
    expect(h.deps.setConfirmDelete).not.toHaveBeenCalled();
    expect(h.deps.setConfirmDeleteMany).not.toHaveBeenCalled();
  });

  it('routes two wired delete targets to the batch confirmation', () => {
    const h = makeHarness({
      selectedNodeIds: new Set(['a', 'b']),
      nodes: [node('a', 0, 0), node('b', 400, 0)],
      wires: [
        { id: 'w1', fromNodeId: 'a', toNodeId: 'b', direction: 'one-way' },
      ],
    });

    press({ key: 'Delete' });
    expect(h.deps.setConfirmDeleteMany).toHaveBeenCalledWith(['a', 'b']);
    expect(h.deps.setConfirmDelete).not.toHaveBeenCalled();
    expect(h.deps.deleteNodes).not.toHaveBeenCalled();
  });

  it('maps Ctrl+Shift+Z to redo and Ctrl+Z to undo', () => {
    const h = makeHarness();

    press({ key: 'z', ctrlKey: true, shiftKey: true });
    expect(h.deps.popRedo).toHaveBeenCalledTimes(1);
    expect(h.deps.popUndo).not.toHaveBeenCalled();

    press({ key: 'z', ctrlKey: true });
    expect(h.deps.popUndo).toHaveBeenCalledTimes(1);
  });

  it('focuses the first inspector input on Ctrl+I when a node is selected', () => {
    const panel = document.createElement('div');
    panel.className = 'inspector-content';
    const input = document.createElement('input');
    panel.appendChild(input);
    document.body.appendChild(panel);
    const h = makeHarness({ selectedNodeIds: new Set(['a']), nodes: [node('a', 0, 0)] });

    press({ key: 'i', ctrlKey: true });
    expect(document.activeElement).toBe(input);
    expect(h.deps.pushHistory).not.toHaveBeenCalled();
  });

  it('shares one undo entry across a nudge burst on the same selection', () => {
    const pushHistory = vi.fn();
    const h = makeHarness({
      selectedNodeIds: new Set(['a']),
      nodes: [node('a', 100, 100)],
      pushHistory,
      snapEnabled: false,
    });

    press({ key: 'ArrowRight' });
    expect(pushHistory).toHaveBeenCalledTimes(1);
    const session = h.deps.nudgeSessionRef.current;
    expect(session).not.toBeNull();
    const firstAt = session!.lastNudgeAt;

    press({ key: 'ArrowRight' });
    expect(pushHistory).toHaveBeenCalledTimes(1);
    expect(h.deps.nudgeSessionRef.current!.lastNudgeAt).toBeGreaterThanOrEqual(firstAt);

    // A different selection ends the burst: the next press pushes its own entry.
    h.rerenderWith({ selectedNodeIds: new Set(['b']), nodes: [node('a', 100, 100), node('b', 1000, 100)] });
    press({ key: 'ArrowRight' });
    expect(pushHistory).toHaveBeenCalledTimes(2);
  });

  it('snaps a fine nudge that CROSSES into the alignment band, and only on entry', () => {
    // 240px nodes: A at y=3 has its bottom edge 7px above B's top (250) —
    // outside the 6px band. One Shift+ArrowDown puts it at 244, 6px away:
    // entry, so the nudge is corrected flush and the guide is published.
    const setAlignmentGuide = vi.fn();
    const setNodes = vi.fn();
    const h = makeHarness({
      selectedNodeIds: new Set(['a']),
      nodes: [node('a', 0, 3), node('b', 0, 250)],
      setAlignmentGuide,
      setNodes,
    });

    press({ key: 'ArrowDown', shiftKey: true });
    expect(setAlignmentGuide).toHaveBeenCalledWith({ x: 0, y: 250 });

    const updater = setNodes.mock.calls[0]![0] as (prev: TopologyNodeData[]) => TopologyNodeData[];
    const next = updater([node('a', 0, 3), node('b', 0, 250)]);
    // Raw nudge would be y=4; the entry-only snap lands the box flush (y=10).
    expect(next.find((n) => n.id === 'a')!.y).toBe(10);
    expect(next.find((n) => n.id === 'b')!.y).toBe(250);
    expect(h.deps.nudgeSessionRef.current).not.toBeNull();
  });
});

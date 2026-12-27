import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import {
  useTopologyEditorViewport,
  useTopologyEditorViewPrefs,
} from '@/features/locations/nodeTopologyEditorViewport';
import type { TopologyViewportDeps } from '@/features/locations/nodeTopologyEditorViewport';
import { NODE_WIDTH } from '@/features/locations/nodeTopologyClamp';
import { nodeHeight } from '@/features/locations/topologyMetrics';

type Node = TopologyViewportDeps['nodes'][number];

function node(over: Record<string, unknown> = {}): Node {
  return { id: 'n-1', type: 'workspace', x: 100, y: 100, name: 'WS', ...over } as unknown as Node;
}

function makeDeps(over: Partial<TopologyViewportDeps> = {}): TopologyViewportDeps {
  const canvas = { clientWidth: 800, clientHeight: 600 } as HTMLDivElement;
  return {
    branchId: 'b-1',
    viewKey: 'oz-topology-view:b-1',
    zoom: 1,
    pan: { x: 0, y: 0 },
    setZoom: vi.fn(),
    setPan: vi.fn(),
    canvasRef: { current: canvas },
    nodes: [],
    selectedNodeIds: new Set<string>(),
    ...over,
  };
}

/** Apply the functional updater a clamp case handed to the setter. */
function applyUpdater<T>(fn: (prev: T) => T, prev: T): T {
  return fn(prev);
}

// localStorage carries its methods as OWN properties on this host (round 88), so a
// stub must restore the captured original rather than delete the key — deleting
// leaves the object without the method and later writes vanish into the hook's catch.
type StorageName = 'getItem' | 'setItem';
const originals: Partial<Record<StorageName, unknown>> = {};
function stubStorage(name: StorageName, impl: (key: string) => unknown) {
  const store = localStorage as unknown as Record<string, unknown>;
  originals[name] ??= store[name];
  store[name] = impl;
}
function restoreStorage() {
  const store = localStorage as unknown as Record<string, unknown>;
  for (const name of Object.keys(originals) as StorageName[]) {
    store[name] = originals[name];
    delete originals[name];
  }
}

describe('useTopologyEditorViewport', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    localStorage.clear();
  });
  afterEach(() => {
    vi.useRealTimers();
    restoreStorage();
  });

  it('writes the viewport only after the 250ms trailing window', () => {
    const deps = makeDeps();
    renderHook(() => useTopologyEditorViewport(deps));
    expect(localStorage.getItem('oz-topology-view:b-1')).toBeNull();
    act(() => { vi.advanceTimersByTime(249); });
    expect(localStorage.getItem('oz-topology-view:b-1')).toBeNull();
    act(() => { vi.advanceTimersByTime(1); });
    expect(JSON.parse(localStorage.getItem('oz-topology-view:b-1') as string)).toEqual({
      zoom: 1,
      pan: { x: 0, y: 0 },
    });
  });

  it('pushes the debounce back on every change and stores the LATEST value', () => {
    const deps = makeDeps();
    const view = renderHook((p: TopologyViewportDeps) => useTopologyEditorViewport(p), {
      initialProps: deps,
    });
    act(() => { vi.advanceTimersByTime(200); });
    view.rerender({ ...deps, zoom: 2, pan: { x: 50, y: 60 } });
    act(() => { vi.advanceTimersByTime(249); });
    expect(localStorage.getItem('oz-topology-view:b-1')).toBeNull();
    act(() => { vi.advanceTimersByTime(1); });
    expect(JSON.parse(localStorage.getItem('oz-topology-view:b-1') as string)).toEqual({
      zoom: 2,
      pan: { x: 50, y: 60 },
    });
  });

  it('flushes the pending viewport on unmount', () => {
    const deps = makeDeps({ zoom: 1.75, pan: { x: -40, y: 12 } });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => { vi.advanceTimersByTime(100); });
    view.unmount();
    expect(JSON.parse(localStorage.getItem('oz-topology-view:b-1') as string)).toEqual({
      zoom: 1.75,
      pan: { x: -40, y: 12 },
    });
  });

  it('survives a storage layer that refuses the write', () => {
    stubStorage('setItem', () => { throw new Error('private mode'); });
    const deps = makeDeps();
    renderHook(() => useTopologyEditorViewport(deps));
    expect(() => act(() => { vi.advanceTimersByTime(300); })).not.toThrow();
  });

  it('defaults the minimap to visible and hides it per diagram', () => {
    const deps = makeDeps();
    const first = renderHook(() => useTopologyEditorViewport(deps));
    expect(first.result.current.minimapVisible).toBe(true);
    act(() => first.result.current.setMinimapVisible(false));
    expect(localStorage.getItem('oz-topology-view-minimap:b-1')).toBe('0');
    first.unmount();

    const second = renderHook(() => useTopologyEditorViewport(deps));
    expect(second.result.current.minimapVisible).toBe(false);
  });

  it('keys the minimap preference to unassigned when no branch is selected', () => {
    const deps = makeDeps({ branchId: undefined });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.setMinimapVisible(false));
    expect(localStorage.getItem('oz-topology-view-minimap:unassigned')).toBe('0');
  });

  it('shows the minimap when the stored read throws', () => {
    stubStorage('getItem', () => { throw new Error('denied'); });
    const view = renderHook(() => useTopologyEditorViewport(makeDeps()));
    expect(view.result.current.minimapVisible).toBe(true);
  });

  it('centres a canvas point using the live canvas size and zoom', () => {
    const deps = makeDeps({ zoom: 2 });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.centerViewportOn(100, 50));
    expect(deps.setPan).toHaveBeenCalledWith({ x: 400 - 200, y: 300 - 100 });
  });

  it('centres against a zero-size canvas when the ref is empty', () => {
    const deps = makeDeps({ zoom: 1, canvasRef: { current: null } });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.centerViewportOn(10, 20));
    expect(deps.setPan).toHaveBeenCalledWith({ x: -10, y: -20 });
  });

  it('nudges through the functional updater', () => {
    const deps = makeDeps();
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.nudgeViewport(15, -25));
    const updater = vi.mocked(deps.setPan).mock.calls[0]![0] as (p: { x: number; y: number }) => { x: number; y: number };
    expect(applyUpdater(updater, { x: 100, y: 100 })).toEqual({ x: 115, y: 75 });
  });

  it('does nothing when fit-to-diagram has no nodes', () => {
    const deps = makeDeps();
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToFit());
    expect(deps.setZoom).not.toHaveBeenCalled();
    expect(deps.setPan).not.toHaveBeenCalled();
  });

  it('refuses to fit a diagram whose bounds are not finite', () => {
    const deps = makeDeps({ nodes: [node({ x: Number.NaN })] });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToFit());
    expect(deps.setZoom).not.toHaveBeenCalled();
  });

  it('fits a large diagram at the 40% floor and pans at the APPLIED zoom', () => {
    const deps = makeDeps({
      canvasRef: { current: { clientWidth: 400, clientHeight: 300 } as HTMLDivElement },
      nodes: [node({ id: 'a', x: 0, y: 0 }), node({ id: 'b', x: 4000, y: 3000 })],
    });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToFit());
    expect(deps.setZoom).toHaveBeenCalledWith(0.4);
    expect(deps.setPan).toHaveBeenCalledWith({ x: 60, y: 60 });
  });

  it('caps a tiny diagram at 150% and falls back to 800x600 without a canvas', () => {
    const deps = makeDeps({
      canvasRef: { current: null },
      nodes: [node({ id: 'a', x: 0, y: 0 })],
    });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToFit());
    expect(deps.setZoom).toHaveBeenCalledWith(1.5);
    expect(deps.setPan).toHaveBeenCalledWith({ x: 60, y: 60 });
  });

  it('fits only the selected nodes', () => {
    const deps = makeDeps({
      nodes: [node({ id: 'a', x: 0, y: 0 }), node({ id: 'b', x: 900, y: 700 })],
      selectedNodeIds: new Set(['b']),
    });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToSelection());
    // One selected node of NODE_WIDTH x its height fits at the 150% cap.
    expect(deps.setZoom).toHaveBeenCalledWith(1.5);
    expect(deps.setPan).toHaveBeenCalledWith({
      x: 60 - 900 * 1.5,
      y: 60 - 700 * 1.5,
    });
  });

  it('fits a selection against the 800x600 default when there is no canvas', () => {
    const deps = makeDeps({
      canvasRef: { current: null },
      nodes: [node({ id: 'a', x: 0, y: 0 }), node({ id: 'b', x: 400, y: 300 })],
      selectedNodeIds: new Set(['a', 'b']),
    });
    const view = renderHook(() => useTopologyEditorViewport(deps));
    act(() => view.result.current.zoomToSelection());
    const zoom = vi.mocked(deps.setZoom).mock.calls[0]![0] as number;
    // (800 - 120) / (400 + NODE_WIDTH) dominates; it is above the 40% floor.
    expect(zoom).toBeGreaterThan(0.4);
    expect(vi.mocked(deps.setPan).mock.calls[0]![0]).toMatchObject({ x: 60 });
  });

  it('does nothing when the selection is empty or names no live node', () => {
    const empty = makeDeps();
    const first = renderHook(() => useTopologyEditorViewport(empty));
    act(() => first.result.current.zoomToSelection());
    expect(empty.setZoom).not.toHaveBeenCalled();

    const stale = makeDeps({ selectedNodeIds: new Set(['gone']) });
    const second = renderHook(() => useTopologyEditorViewport(stale));
    act(() => second.result.current.zoomToSelection());
    expect(stale.setZoom).not.toHaveBeenCalled();
  });

  it('refuses a selection whose bounds are not finite', () => {
    // NaN min/max: the reducer's Infinity seeds survive either side.
    const nanBoth = makeDeps({
      nodes: [node({ id: 'a', x: Number.NaN, y: Number.NaN })],
      selectedNodeIds: new Set(['a']),
    });
    const first = renderHook(() => useTopologyEditorViewport(nanBoth));
    act(() => first.result.current.zoomToSelection());
    expect(nanBoth.setZoom).not.toHaveBeenCalled();

    // A finite minimum with an infinite maximum takes the SECOND operand, not the first.
    const infiniteRight = makeDeps({
      nodes: [node({ id: 'a', x: 0, y: 0 }), node({ id: 'b', x: Number.POSITIVE_INFINITY, y: 10 })],
      selectedNodeIds: new Set(['a', 'b']),
    });
    const second = renderHook(() => useTopologyEditorViewport(infiniteRight));
    act(() => second.result.current.zoomToSelection());
    expect(infiniteRight.setZoom).not.toHaveBeenCalled();
  });

  it('steps the zoom inside the 40%..200% range', () => {
    const deps = makeDeps();
    const view = renderHook(() => useTopologyEditorViewport(deps));
    const step = (prev: number) => {
      act(() => view.result.current.zoomBy(2));
      const updater = vi.mocked(deps.setZoom).mock.calls.at(-1)?.[0] as (p: number) => number;
      return applyUpdater(updater, prev);
    };
    expect(step(1)).toBe(2);
    expect(step(1.5)).toBe(2);
    expect(step(0.5)).toBe(1);
    expect(step(0.1)).toBe(0.4);
  });

  it('resets to the Branch Location anchor, or identity without one', () => {
    const withStore = makeDeps({ nodes: [node({ id: 's', type: 'store', x: 250, y: 400 })] });
    const first = renderHook(() => useTopologyEditorViewport(withStore));
    act(() => first.result.current.resetView());
    expect(withStore.setZoom).toHaveBeenCalledWith(1);
    expect(withStore.setPan).toHaveBeenCalledWith({ x: 60 - 250, y: 60 - 400 });

    const without = makeDeps({ nodes: [node()] });
    const second = renderHook(() => useTopologyEditorViewport(without));
    act(() => second.result.current.resetView());
    expect(without.setPan).toHaveBeenCalledWith({ x: 0, y: 0 });
  });

  it('exports the node width helper the fit math depends on', () => {
    expect(NODE_WIDTH).toBeGreaterThan(0);
    expect(nodeHeight(node())).toBeGreaterThan(0);
  });
});

describe('useTopologyEditorViewPrefs', () => {
  beforeEach(() => { localStorage.clear(); });
  afterEach(() => { restoreStorage(); });

  it('defaults routing to curved, snap on and labels off', () => {
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: 'b-1' }));
    expect(view.result.current.wireRouting).toBe('curved');
    expect(view.result.current.snapEnabled).toBe(true);
    expect(view.result.current.wireLabelsVisible).toBe(false);
  });

  it('reads the per-branch values and writes each change back', () => {
    localStorage.setItem('oz-topology-view-routing:b-1', 'elbow');
    localStorage.setItem('oz-topology-view-snap:b-1', '0');
    localStorage.setItem('oz-topology-view-wire-labels:b-1', '1');
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: 'b-1' }));
    expect(view.result.current.wireRouting).toBe('elbow');
    expect(view.result.current.snapEnabled).toBe(false);
    expect(view.result.current.wireLabelsVisible).toBe(true);

    act(() => view.result.current.setWireRouting('curved'));
    act(() => view.result.current.setSnapEnabled(true));
    act(() => view.result.current.setWireLabelsVisible(false));
    expect(localStorage.getItem('oz-topology-view-routing:b-1')).toBe('curved');
    expect(localStorage.getItem('oz-topology-view-snap:b-1')).toBe('1');
    expect(localStorage.getItem('oz-topology-view-wire-labels:b-1')).toBe('0');
  });

  it('inherits the legacy per-install value once when the diagram has none', () => {
    localStorage.setItem('oz-topology-view-routing', 'elbow');
    localStorage.setItem('oz-topology-view-snap', '0');
    localStorage.setItem('oz-topology-view-wire-labels', '1');
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: 'b-9' }));
    expect(view.result.current.wireRouting).toBe('elbow');
    expect(view.result.current.snapEnabled).toBe(false);
    expect(view.result.current.wireLabelsVisible).toBe(true);
    // The write-back then migrates the choice onto the per-branch key.
    expect(localStorage.getItem('oz-topology-view-routing:b-9')).toBe('elbow');
    expect(localStorage.getItem('oz-topology-view-snap:b-9')).toBe('0');
    expect(localStorage.getItem('oz-topology-view-wire-labels:b-9')).toBe('1');
  });

  it('falls back to the defaults when the stored read throws', () => {
    stubStorage('getItem', () => { throw new Error('denied'); });
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: undefined }));
    expect(view.result.current.wireRouting).toBe('curved');
    expect(view.result.current.snapEnabled).toBe(true);
    expect(view.result.current.wireLabelsVisible).toBe(false);
  });

  it('treats an unexpected routing value as curved', () => {
    localStorage.setItem('oz-topology-view-routing:b-1', 'wavy');
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: 'b-1' }));
    expect(view.result.current.wireRouting).toBe('curved');
  });

  it('keys all three preferences to unassigned without a branch', () => {
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: undefined }));
    act(() => view.result.current.setWireLabelsVisible(true));
    expect(localStorage.getItem('oz-topology-view-wire-labels:unassigned')).toBe('1');
    expect(localStorage.getItem('oz-topology-view-routing:unassigned')).toBe('curved');
    expect(localStorage.getItem('oz-topology-view-snap:unassigned')).toBe('1');
  });

  it('survives a storage layer that refuses every write', () => {
    stubStorage('setItem', () => { throw new Error('private mode'); });
    const view = renderHook(() => useTopologyEditorViewPrefs({ branchId: 'b-1' }));
    expect(() => {
      act(() => view.result.current.setWireRouting('elbow'));
      act(() => view.result.current.setSnapEnabled(false));
      act(() => view.result.current.setWireLabelsVisible(true));
    }).not.toThrow();
  });
});

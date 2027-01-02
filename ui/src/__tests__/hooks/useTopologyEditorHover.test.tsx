import { describe, it, expect, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';
import {
  useTopologyEditorHover,
  topologyHoverReducer,
  initialTopologyHoverState,
  type TopologyHoverState,
} from '@/features/locations/nodeTopologyEditorHoverState';

describe('useTopologyEditorHover', () => {
  let hook: { result: { current: ReturnType<typeof useTopologyEditorHover> } };

  beforeEach(() => {
    hook = renderHook(() => useTopologyEditorHover());
  });

  it('initializes with no hover', () => {
    expect(hook.result.current.nodeId).toBeNull();
    expect(hook.result.current.wireId).toBeNull();
  });

  it('hoverNode with id sets node hover and clears wire hover', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
    });

    expect(hook.result.current.nodeId).toBe('n1');
    expect(hook.result.current.wireId).toBeNull();
  });

  it('hoverNode with null clears node hover but keeps wire hover', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.hoverNode(null);
    });

    expect(hook.result.current.nodeId).toBeNull();
    expect(hook.result.current.wireId).toBe('w1');
  });

  it('hoverWire with id sets wire hover and clears node hover', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
    });

    expect(hook.result.current.wireId).toBe('w1');
    expect(hook.result.current.nodeId).toBeNull();
  });

  it('hoverWire with null clears wire hover but keeps node hover', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
    });

    act(() => {
      hook.result.current.hoverWire(null);
    });

    expect(hook.result.current.wireId).toBeNull();
    expect(hook.result.current.nodeId).toBe('n1');
  });

  it('clearHover clears both', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.clearHover();
    });

    expect(hook.result.current.nodeId).toBeNull();
    expect(hook.result.current.wireId).toBeNull();
  });

  it('pruneHover removes the dangling node id', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
    });

    act(() => {
      hook.result.current.pruneHover('n1', null);
    });

    expect(hook.result.current.nodeId).toBeNull();
    expect(hook.result.current.wireId).toBeNull();
  });

  it('pruneHover keeps a node id that is not dangling', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
    });

    act(() => {
      hook.result.current.pruneHover('n-gone', null);
    });

    expect(hook.result.current.nodeId).toBe('n1');
  });

  it('pruneHover removes the dangling wire id', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.pruneHover(null, 'w1');
    });

    expect(hook.result.current.wireId).toBeNull();
  });

  it('pruneHover keeps a wire id that is not dangling', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.pruneHover(null, 'w-gone');
    });

    expect(hook.result.current.wireId).toBe('w1');
  });

  it('pruneHover removes the dangling wire after the node hover was replaced', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.pruneHover('n1', 'w1');
    });

    expect(hook.result.current.nodeId).toBeNull();
    expect(hook.result.current.wireId).toBeNull();
  });

  it('a stale pruneHover cannot clear a hover made after its snapshot', () => {
    act(() => {
      hook.result.current.hoverWire('w-fresh');
    });
    act(() => {
      hook.result.current.pruneHover('n-gone', 'w-gone');
    });
    expect(hook.result.current.wireId).toBe('w-fresh');
  });

  it('hoverNode replaces existing node hover', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
      hook.result.current.hoverNode('n2');
    });

    expect(hook.result.current.nodeId).toBe('n2');
    expect(hook.result.current.wireId).toBeNull();
  });

  it('hoverWire replaces existing wire hover', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
      hook.result.current.hoverWire('w2');
    });

    expect(hook.result.current.wireId).toBe('w2');
    expect(hook.result.current.nodeId).toBeNull();
  });

  it('functional updater for hoverNode receives current value', () => {
    act(() => {
      hook.result.current.hoverNode('n1');
    });

    act(() => {
      hook.result.current.hoverNode((prev: string | null) => (prev === 'n1' ? 'n2' : prev));
    });

    expect(hook.result.current.nodeId).toBe('n2');
  });

  it('functional updater for hoverWire receives current value', () => {
    act(() => {
      hook.result.current.hoverWire('w1');
    });

    act(() => {
      hook.result.current.hoverWire((prev: string | null) => (prev === 'w1' ? 'w2' : prev));
    });

    expect(hook.result.current.wireId).toBe('w2');
  });
});

describe('topologyHoverReducer (unit)', () => {
  it('hover-node with id sets node and clears wire', () => {
    const state = topologyHoverReducer(initialTopologyHoverState, { type: 'hover-node', id: 'n1' });
    expect(state).toEqual({ nodeId: 'n1', wireId: null });
  });

  it('hover-node with null clears node and keeps wire', () => {
    const withWire: TopologyHoverState = { nodeId: null, wireId: 'w1' };
    const state = topologyHoverReducer(withWire, { type: 'hover-node', id: null });
    expect(state).toEqual({ nodeId: null, wireId: 'w1' });
  });

  it('hover-wire with id sets wire and clears node', () => {
    const state = topologyHoverReducer(initialTopologyHoverState, { type: 'hover-wire', id: 'w1' });
    expect(state).toEqual({ nodeId: null, wireId: 'w1' });
  });

  it('hover-wire with null clears wire and keeps node', () => {
    const withNode: TopologyHoverState = { nodeId: 'n1', wireId: null };
    const state = topologyHoverReducer(withNode, { type: 'hover-wire', id: null });
    expect(state).toEqual({ nodeId: 'n1', wireId: null });
  });

  it('clear-hover clears both', () => {
    const withBoth: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withBoth, { type: 'clear-hover' });
    expect(state).toEqual({ nodeId: null, wireId: null });
  });

  it('prune keeps a node and wire that are not dangling', () => {
    const withBoth: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withBoth, {
      type: 'prune',
      danglingNodeId: null,
      danglingWireId: null,
    });
    expect(state).toEqual({ nodeId: 'n1', wireId: 'w1' });
  });

  it('prune removes the dangling node only', () => {
    const withNode: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withNode, {
      type: 'prune',
      danglingNodeId: 'n1',
      danglingWireId: null,
    });
    expect(state).toEqual({ nodeId: null, wireId: 'w1' });
  });

  it('prune removes the dangling wire only', () => {
    const withBoth: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withBoth, {
      type: 'prune',
      danglingNodeId: null,
      danglingWireId: 'w1',
    });
    expect(state).toEqual({ nodeId: 'n1', wireId: null });
  });

  it('prune removes both when both are dangling', () => {
    const withBoth: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withBoth, {
      type: 'prune',
      danglingNodeId: 'n1',
      danglingWireId: 'w1',
    });
    expect(state).toEqual({ nodeId: null, wireId: null });
  });

  it('prune returns same state if nothing it names is hovered', () => {
    const withBoth: TopologyHoverState = { nodeId: 'n1', wireId: 'w1' };
    const state = topologyHoverReducer(withBoth, {
      type: 'prune',
      danglingNodeId: 'n-gone',
      danglingWireId: 'w-gone',
    });
    expect(state).toBe(withBoth);
  });
});
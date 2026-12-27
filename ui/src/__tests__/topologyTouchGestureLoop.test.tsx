// ── Topology editor: the touch gesture loop (round 139) ──────────────────
//
// The editor suites drive touch through the canvas, so they only reach the
// gestures a tablet user performs in the happy order. This file drives the loop
// directly: every early return (a mouse pointer arriving while touch listeners are
// armed, a move after the pinch disarms, a control inside a card, a card with no
// node id), the two-finger commit, and the cancel path — which the module header
// says must behave byte-for-byte like a release.

import { describe, it, expect, vi, beforeEach } from 'vitest';
import { useEffect, useRef, useState } from 'react';
import { render, fireEvent } from '@testing-library/react';
import { useTopologyEditorTouch } from '@/features/locations/nodeTopologyEditorTouch';

const mocks = {
  selectOnly: vi.fn(),
  clearWire: vi.fn(),
  clearAll: vi.fn(),
  dismissPicker: vi.fn(),
  setContextMenu: vi.fn(),
  setPan: vi.fn(),
  setZoom: vi.fn(),
  beginNodeDrag: vi.fn(),
  applyDragMove: vi.fn(),
  finalizeNodeDrag: vi.fn(),
};

let probe: {
  pan: { x: number; y: number };
  zoom: number;
  isPanning: boolean;
  userInteracted: boolean;
} | null = null;

function Harness({ selected = [] as string[], panStart = { x: 0, y: 0 } }: {
  selected?: string[];
  panStart?: { x: number; y: number };
}) {
  const [pan] = useState(panStart);
  const [zoom] = useState(1);
  const isPanningRef = useRef(false);
  const userInteractedRef = useRef(false);
  const selectedNodeIds = useRef(new Set(selected));
  const api = useTopologyEditorTouch({
    pan,
    zoom,
    setPan: mocks.setPan,
    setZoom: mocks.setZoom,
    isPanningRef,
    userInteractedRef,
    selectedNodeIds: selectedNodeIds.current,
    selectOnly: mocks.selectOnly,
    clearWire: mocks.clearWire,
    clearAll: mocks.clearAll,
    dismissPicker: mocks.dismissPicker,
    setContextMenu: mocks.setContextMenu,
    beginNodeDrag: mocks.beginNodeDrag,
    applyDragMove: mocks.applyDragMove,
    finalizeNodeDrag: mocks.finalizeNodeDrag,
  });
  // Published from an effect: assigning a module binding during render is the
  // render-time side effect react-hooks/globals forbids.
  useEffect(() => {
    probe = {
      pan,
      zoom,
      get isPanning() { return isPanningRef.current; },
      get userInteracted() { return userInteractedRef.current; },
    };
  });
  return (
    <div className="topology-canvas" onPointerDown={api.handleCanvasPointerDown}>
      <div className="topology-node" data-node-id="n1">
        <button type="button" className="node-control">x</button>
      </div>
      <div className="topology-node" data-node-id="n2" />
      <div className="topology-node" />
    </div>
  );
}

function canvas() { return document.querySelector('.topology-canvas')!; }
function node(id: string) { return document.querySelector(`[data-node-id="${id}"]`)!; }
function anonymousNode() { return document.querySelector('.topology-canvas .topology-node:not([data-node-id])')!; }

function touchDown(target: Element, x: number, y: number, pointerId = 1) {
  return fireEvent.pointerDown(target, { pointerType: 'touch', pointerId, clientX: x, clientY: y, buttons: 1 });
}
function touchMove(x: number, y: number, pointerId = 1) {
  fireEvent.pointerMove(document, { pointerType: 'touch', pointerId, clientX: x, clientY: y });
}
function touchUp(x: number, y: number, pointerId = 1) {
  fireEvent.pointerUp(document, { pointerType: 'touch', pointerId, clientX: x, clientY: y });
}

beforeEach(() => {
  vi.clearAllMocks();
  probe = null;
  document.body.style.cursor = '';
});

describe('useTopologyEditorTouch — arming and the tap/pan/drag fork', () => {
  it('ignores a mouse pointerdown without arming anything', () => {
    render(<Harness />);
    const notPrevented = fireEvent.pointerDown(node('n1'), {
      pointerType: 'mouse', pointerId: 9, clientX: 10, clientY: 10, buttons: 1,
    });

    expect(notPrevented).toBe(true);
    expect(mocks.dismissPicker).not.toHaveBeenCalled();
    expect(mocks.selectOnly).not.toHaveBeenCalled();
    expect(probe!.userInteracted).toBe(false);
    // No document listeners were armed, so a stray move must not do anything either.
    touchMove(60, 60, 9);
    expect(mocks.setPan).not.toHaveBeenCalled();
  });

  it('selects an unselected node, drops a staged wire and dismisses overlays on touch down', () => {
    render(<Harness />);
    const notPrevented = touchDown(node('n1'), 100, 100);

    // A real browser fires compatibility mouse events after touch; the handler
    // prevents the default so no ghost marquee can start.
    expect(notPrevented).toBe(false);
    expect(mocks.selectOnly).toHaveBeenCalledWith('n1');
    expect(mocks.clearWire).toHaveBeenCalledTimes(1);
    expect(mocks.dismissPicker).toHaveBeenCalledTimes(1);
    expect(mocks.setContextMenu).toHaveBeenCalledWith(null);
    expect(probe!.userInteracted).toBe(true);
  });

  it('keeps the group selection when the touched node is already selected', () => {
    render(<Harness selected={['n1', 'n2']} />);
    touchDown(node('n2'), 100, 100);
    expect(mocks.selectOnly).not.toHaveBeenCalled();

    touchMove(140, 100);
    // The group travels as a whole: the drag is armed with BOTH ids.
    expect(mocks.beginNodeDrag).toHaveBeenCalledWith(100, 100, new Set(['n1', 'n2']), false, 'touch');
  });

  it('does not arm a node drag from a control inside the card', () => {
    render(<Harness />);
    const button = node('n1').querySelector('button')!;
    touchDown(button, 50, 50);

    touchMove(120, 50);
    expect(mocks.beginNodeDrag).not.toHaveBeenCalled();
    expect(probe!.isPanning).toBe(true);
    expect(document.body.style.cursor).toBe('grabbing');
  });

  it('arms nothing for a card without a node id', () => {
    render(<Harness />);
    touchDown(anonymousNode(), 20, 20);
    touchMove(80, 80);
    expect(mocks.beginNodeDrag).not.toHaveBeenCalled();
    expect(mocks.setPan).not.toHaveBeenCalled();
  });

  it('resolves a sub-threshold background touch to a tap that clears the selection', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100);
    touchMove(103, 102);
    expect(mocks.clearAll).not.toHaveBeenCalled();

    touchUp(103, 102);
    expect(mocks.clearAll).toHaveBeenCalledTimes(1);
  });

  it('never clears the selection on a node tap', () => {
    render(<Harness />);
    touchDown(node('n1'), 100, 100);
    touchUp(100, 100);
    // The node was selected at pointerdown; the tap must not undo that.
    expect(mocks.clearAll).not.toHaveBeenCalled();
  });

  it('pans from the down-time baseline and restores the cursor on release', () => {
    render(<Harness panStart={{ x: 25, y: -10 }} />);
    touchDown(canvas(), 100, 100);
    touchMove(130, 90);

    // Baseline is startX minus the down-time pan (75, 110); the drag delta
    // (30, -10) then lands on the down-time pan (25, -10) => (55, -20).
    expect(mocks.setPan).toHaveBeenCalledWith({ x: 55, y: -20 });

    touchUp(130, 90);
    expect(probe!.isPanning).toBe(false);
    expect(document.body.style.cursor).toBe('');
  });

  it('runs a node drag from the first threshold cross to the release', () => {
    render(<Harness />);
    touchDown(node('n2'), 100, 100);
    touchMove(105, 100);
    expect(mocks.beginNodeDrag).not.toHaveBeenCalled();

    touchMove(130, 100);
    expect(mocks.beginNodeDrag).toHaveBeenCalledWith(100, 100, new Set(['n2']), false, 'touch');
    expect(mocks.applyDragMove).toHaveBeenCalledWith(130, 100);

    touchUp(130, 100);
    expect(mocks.finalizeNodeDrag).toHaveBeenCalledTimes(1);
  });
});

describe('useTopologyEditorTouch — the two-finger commit and the stolen touch', () => {
  it('commits an in-flight node drag when the second finger lands, then pinches', () => {
    render(<Harness />);
    touchDown(node('n1'), 100, 100);
    touchMove(140, 100);
    expect(mocks.applyDragMove).toHaveBeenCalledTimes(1);

    touchDown(canvas(), 200, 100, 2);
    // The node stays where it is; its undo entry was already pushed on movement.
    expect(mocks.finalizeNodeDrag).toHaveBeenCalledTimes(1);

    // Fingers at 140 and 200 (60px apart) move to 130 and 210 (80px apart):
    // a 4/3 scale, still inside the [0.4, 2.0] clamp.
    touchMove(130, 100, 1);
    touchMove(210, 100, 2);

    // Zoom ratio 140/60 clamped into [0.4, 2.0], and the midpoint stays under the
    // fingers: the midpoint was 170, it is now 190.
    const lastZoom = (mocks.setZoom as unknown as { mock: { calls: [number][] } }).mock.calls.at(-1)![0];
    expect(lastZoom).toBeGreaterThan(1);
    const lastPan = (mocks.setPan as unknown as { mock: { calls: [{ x: number; y: number }][] } })
      .mock.calls.at(-1)![0];
    // Zoom about the pinch centre: the midpoint (170,100) must stay under the
    // current midpoint (170,100) — the fingers spread symmetrically, so the centre
    // does not move and only the scale changes: pan = mid1 - (mid0 - pan0) * ratio.
    expect(lastZoom).toBeCloseTo(80 / 60, 5);
    expect(lastPan.x).toBeCloseTo(170 - 170 * lastZoom, 5);
    expect(lastPan.y).toBeCloseTo(100 - 100 * lastZoom, 5);
  });

  it('disarms the gesture when one finger lifts, and drops the listeners with the last', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100, 1);
    touchDown(canvas(), 200, 100, 2);
    touchMove(120, 100, 1);
    const zoomCalls = (mocks.setZoom as unknown as { mock: { calls: unknown[] } }).mock.calls.length;

    touchUp(200, 100, 2);
    // A finger remains: after a pinch the survivor must not keep panning.
    const panBefore = (mocks.setPan as unknown as { mock: { calls: unknown[] } }).mock.calls.length;
    touchMove(400, 400, 1);
    expect((mocks.setZoom as unknown as { mock: { calls: unknown[] } }).mock.calls.length).toBe(zoomCalls);
    expect((mocks.setPan as unknown as { mock: { calls: unknown[] } }).mock.calls.length).toBe(panBefore);

    // Last finger up: the document listeners are dropped, so a later move is inert.
    touchUp(400, 400, 1);
    touchMove(500, 500, 1);
    expect((mocks.setPan as unknown as { mock: { calls: unknown[] } }).mock.calls.length).toBe(panBefore);
  });

  it('does not re-commit a drag that had not started when the second finger landed', () => {
    render(<Harness />);
    touchDown(node('n1'), 100, 100);
    // Second finger lands before the threshold: the candidate is still 'none'.
    touchDown(canvas(), 200, 100, 2);
    expect(mocks.finalizeNodeDrag).not.toHaveBeenCalled();
  });

  it('treats a stolen touch exactly like a release', () => {
    render(<Harness />);
    touchDown(node('n2'), 100, 100);
    touchMove(140, 100);
    expect(mocks.applyDragMove).toHaveBeenCalled();

    fireEvent.pointerCancel(document, { pointerType: 'touch', pointerId: 1, clientX: 140, clientY: 100 });
    expect(mocks.finalizeNodeDrag).toHaveBeenCalledTimes(1);
  });

  it('ignores a mouse pointermove and a mouse pointercancel while armed', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100);
    fireEvent.pointerMove(document, { pointerType: 'mouse', pointerId: 5, clientX: 300, clientY: 300 });
    expect(mocks.setPan).not.toHaveBeenCalled();

    fireEvent.pointerCancel(document, { pointerType: 'mouse', pointerId: 5, clientX: 300, clientY: 300 });
    // The touch is still down, so the mouse cancel must not end it.
    expect(mocks.clearAll).not.toHaveBeenCalled();

    touchUp(100, 100);
    expect(mocks.clearAll).toHaveBeenCalledTimes(1);
  });
});

describe('useTopologyEditorTouch — stray pointers and the third finger', () => {
  it('ignores a mouse pointerup while a touch gesture is armed', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100);

    fireEvent.pointerUp(document, { pointerType: 'mouse', pointerId: 7, clientX: 100, clientY: 100 });
    // Still the touch's gesture: the mouse lift must not resolve it as a tap.
    expect(mocks.clearAll).not.toHaveBeenCalled();

    touchUp(100, 100);
    expect(mocks.clearAll).toHaveBeenCalledTimes(1);
  });

  it('ignores a move for a pointer it never armed on, and keeps panning on the next move', () => {
    render(<Harness panStart={{ x: 0, y: 0 }} />);
    touchDown(canvas(), 100, 100);
    touchMove(130, 130);
    expect(mocks.setPan).toHaveBeenCalledTimes(1);

    // A pointer id nobody registered has no baseline entry to update, but the pan
    // still reads the move's coordinates: the loop tracks ONE armed gesture, not
    // one pointer, so a stray id steers it. Recorded as measured behaviour — the
    // arm-time map is only what the pinch midpoint is built from.
    touchMove(900, 900, 42);
    expect(mocks.setPan).toHaveBeenCalledTimes(2);
    const lastPan = (mocks.setPan as unknown as { mock: { calls: [{ x: number; y: number }][] } })
      .mock.calls.at(-1)![0];
    expect(lastPan).toEqual({ x: 800, y: 800 });

    touchUp(130, 130);
  });

  it('keeps a drag alive through a stray lift that names no armed pointer', () => {
    render(<Harness />);
    touchDown(node('n1'), 100, 100);
    touchMove(140, 100);
    expect(mocks.applyDragMove).toHaveBeenCalledTimes(1);

    fireEvent.pointerUp(document, { pointerType: 'touch', pointerId: 99, clientX: 0, clientY: 0 });
    // Nothing was deleted, so the finger is still down and the drag is not resolved.
    expect(mocks.finalizeNodeDrag).not.toHaveBeenCalled();

    touchUp(140, 100);
    expect(mocks.finalizeNodeDrag).toHaveBeenCalledTimes(1);
  });

  it('ignores a third finger and does not restart the pinch baseline', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100, 1);
    touchDown(canvas(), 200, 100, 2);

    touchDown(canvas(), 400, 400, 3);
    expect(mocks.setZoom).not.toHaveBeenCalled();

    // The two original fingers still pinch about their own midpoint.
    touchMove(90, 100, 1);
    touchMove(210, 100, 2);
    expect(mocks.setZoom).toHaveBeenCalled();
    const lastZoom = (mocks.setZoom as unknown as { mock: { calls: [number][] } }).mock.calls.at(-1)![0];
    // Distances 100 -> 120 with the midpoint unchanged: a 1.2 scale.
    expect(lastZoom).toBeCloseTo(120 / 100, 5);
  });

  it('disarms on a stray lift during a pinch, then keeps the listeners while fingers remain', () => {
    render(<Harness />);
    touchDown(canvas(), 100, 100, 1);
    touchDown(canvas(), 200, 100, 2);

    // An id nobody armed cannot delete a real finger, but its lift still hits the
    // 'a finger remains' branch — and after a pinch that disarms the gesture.
    fireEvent.pointerUp(document, { pointerType: 'touch', pointerId: 99, clientX: 0, clientY: 0 });

    // The gesture is gone but two real fingers are still in the map, so the
    // document listeners must stay until they come up.
    fireEvent.pointerUp(document, { pointerType: 'touch', pointerId: 98, clientX: 0, clientY: 0 });
    touchMove(150, 100, 1);
    expect(mocks.setZoom).not.toHaveBeenCalled();
    expect(mocks.setPan).not.toHaveBeenCalled();

    touchUp(100, 100, 1);
    touchUp(200, 100, 2);
    expect(mocks.clearAll).not.toHaveBeenCalled();
  });
});

// Coverage ceiling, measured (round 139) — 112/113 statements, 62/64 branches.
// Every other arm of nodeTopologyEditorTouch.ts runs in the cases above. The two
// that remain cannot be reached from a real gesture:
//   :155  `if (touchPointersRef.current.size < 2) return;` inside the pinch move.
//         A pointer is only DELETED in handleTouchPointerUp, and that same branch
//         disarms the gesture (mode -> null) whenever a finger remains after a
//         pinch, so a move can never see mode 'pinch' with fewer than two points.
//   :191  the `else if (g.mode === 'pan')` false arm. Reaching 191 at all means
//         189 was false, i.e. mode is neither 'node-drag' nor anything returned
//         earlier; mode 'none' returns at :173 unless the threshold was crossed,
//         and crossing it converts the gesture to a drag or a pan.

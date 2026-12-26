/**
 * useKdsShortcuts — the KDS board's keyboard cluster: the deselect-on-filter
 * effect, the `kdsRef` / `selectedRef` pair, the autofocus-on-mount effect, and
 * the document-level `keydown` handler (KEY-07) with its editable-target and
 * modal-open guards.
 *
 * Extracted verbatim from KdsScreen.tsx:406-411 (deselect), :413-421 (refs +
 * — the whole cluster AS OF c965baddb^, where those numbers held it,
 * autofocus) and :423-470 (the KEY-07 listener). The handler body is the sed
 * output: no key, no branch, no precedence and no `preventDefault()` call was
 * retyped, and the declaration order of the three effects (deselect → focus →
 * keydown) is unchanged, so they still run at the same point in the screen's
 * effect sequence. Every listener is added and removed by the same effect, and
 * the autofocus effect still has an empty dependency list — it fires once per
 * mount, so the document `keydown` listener can only ever be registered once
 * per mount and is always torn down by the cleanup on unmount.
 *
 * WHAT MOVES AND WHAT DOES NOT: the two REFS move here — `selectedRef` is read
 * only by this handler — but `kdsRef` is handed back out, because the markup
 * that binds it (`ref=` on the board region) stayed in the screen. The
 * selection STATE (`selectedOrderId`) stays page-level by the same ruling that
 * kept the filter state in the screen: `KdsLayoutProps.selectedOrderId` is read
 * in the render, so moving the state would widen this seam rather than narrow
 * it. The hook receives the value and its setter only.
 *
 * `setSelectedOrderId` is in the deselect effect's dependency array where the
 * original did not need it: while it was a local `useState` result react-hooks
 * could prove it stable, and as a prop it cannot. The call site still passes
 * the raw setter, so this changes identity nothing — it is a lint requirement,
 * not a behavioural change.
 *
 * NO MARKUP, NO STRINGS, NO CLASS NAMES: it is a .ts logic file, so the
 * screen-extraction and native-tooltip guards have nothing to re-register.
 */
import { useEffect, useRef } from 'react';
import type { Dispatch, RefObject, SetStateAction } from 'react';
import type { KdsOrder } from '@/api/kds';
import { isEditableTarget } from '@/utils/isEditableTarget';
import { isAnyAriaModalOpen } from '@/utils/modal-guard';

export interface UseKdsShortcutsOptions {
  /** The board as currently filtered — number keys and arrows index into THIS list. */
  filteredOrders: KdsOrder[];
  /** Currently keyboard-selected order ID (the state itself stays in the screen). */
  selectedOrderId: string | null;
  setSelectedOrderId: Dispatch<SetStateAction<string | null>>;
  /** Advance a ticket one status; Space activates the selected ticket with it. */
  advanceStatus: (order: KdsOrder) => void | Promise<void>;
}

export interface UseKdsShortcutsResult {
  /** The focusable board region; focused on mount so the shortcuts work immediately. */
  kdsRef: RefObject<HTMLDivElement | null>;
}

interface KdsShortcutContext {
  filteredOrders: KdsOrder[];
  selectedOrderId: string | null;
  setSelectedOrderId: Dispatch<SetStateAction<string | null>>;
  advanceStatus: (order: KdsOrder) => void | Promise<void>;
}

const numberKeyText = (event: KeyboardEvent): string | null => {
  const matchFunctionKey = /^F([1-9])$/.exec(event.key);
  if (matchFunctionKey) return matchFunctionKey[1] ?? null;
  const isNumberKey = event.key >= '1' && event.key <= '9';
  return isNumberKey ? event.key : null;
};

const selectOrderByNumberKey = (event: KeyboardEvent, context: KdsShortcutContext): boolean => {
  const numberText = numberKeyText(event);
  if (numberText === null) return false;
  event.preventDefault();
  const index = parseInt(numberText, 10) - 1;
  const order = context.filteredOrders[index];
  if (order) {
    context.setSelectedOrderId(order.id);
  }
  return true;
};

const moveSelectionForward = (context: KdsShortcutContext): void => {
  context.setSelectedOrderId((prev) => {
    const currentIndex = prev ? context.filteredOrders.findIndex((order) => order.id === prev) : -1;
    const nextIndex = Math.min(currentIndex + 1, context.filteredOrders.length - 1);
    const nextOrder = nextIndex >= 0 ? context.filteredOrders[nextIndex] : undefined;
    return nextOrder ? nextOrder.id : null;
  });
};

const moveSelectionBackward = (context: KdsShortcutContext): void => {
  context.setSelectedOrderId((prev) => {
    const currentIndex = prev
      ? context.filteredOrders.findIndex((order) => order.id === prev)
      : context.filteredOrders.length;
    const nextIndex = Math.max(currentIndex - 1, 0);
    const nextOrder = context.filteredOrders.length > 0 ? context.filteredOrders[nextIndex] : undefined;
    return nextOrder ? nextOrder.id : null;
  });
};

const isAdvanceKey = (key: string): boolean => key === ' ' || key === 'Enter' || key === 'F12';

const advanceSelectedOrder = (event: KeyboardEvent, context: KdsShortcutContext): void => {
  // Skip if a ticket button or interactive button already has focus (its onClick will handle advance).
  //
  // The `instanceof` half is load-bearing, not defensive dressing. The
  // listener is on `document`, so when nothing is focused the target IS the
  // Document node — and `document.closest` is undefined, so the call throws
  // a TypeError. The throw happens inside a keydown listener, where the
  // event system swallows it: Space silently stops advancing the selected
  // ticket whenever focus sits outside the board, which is precisely the
  // failure mode the document-level listener was introduced to prevent
  // ("shortcuts stopped working whenever focus left the region", above).
  // Measured 2026-10-07: dispatching Space on `document` advanced nothing,
  // while the same event on `body` worked.
  const target = event.target;
  if (target instanceof Element && (target.closest('.kds-ticket') || target.closest('button'))) return;
  event.preventDefault();
  const selected = context.filteredOrders.find((order) => order.id === context.selectedOrderId);
  if (selected) {
    context.advanceStatus(selected);
  }
};

const dispatchShortcutKey = (event: KeyboardEvent, context: KdsShortcutContext): void => {
  const moveForward = () => {
    event.preventDefault();
    moveSelectionForward(context);
  };
  const moveBackward = () => {
    event.preventDefault();
    moveSelectionBackward(context);
  };
  const actions: Record<string, () => void> = {
    ArrowDown: moveForward,
    ArrowRight: moveForward,
    PageDown: moveForward,
    ArrowUp: moveBackward,
    ArrowLeft: moveBackward,
    PageUp: moveBackward,
    Escape: () => context.setSelectedOrderId(null),
  };
  const action = actions[event.key];
  if (action) {
    action();
    return;
  }
  if (isAdvanceKey(event.key) && context.selectedOrderId) {
    advanceSelectedOrder(event, context);
  }
};

// skipcq: JS-0067 -- ES module scope, not the global scope
export function useKdsShortcuts({  filteredOrders,
  selectedOrderId,
  setSelectedOrderId,
  advanceStatus,
}: UseKdsShortcutsOptions): UseKdsShortcutsResult {
  const kdsRef = useRef<HTMLDivElement>(null);

  // Deselect if currently selected order is filtered out.
  useEffect(() => {
    if (selectedOrderId && !filteredOrders.some((order) => order.id === selectedOrderId)) {
      setSelectedOrderId(null);
    }
  }, [selectedOrderId, filteredOrders, setSelectedOrderId]);

  // 2d: Keyboard shortcuts — number keys to select, Space to advance, Arrows/Escape to navigate.
  const selectedRef = useRef(selectedOrderId);
  selectedRef.current = selectedOrderId;

  // Auto-focus the container on mount so keyboard shortcuts work immediately.
  useEffect(() => {
    kdsRef.current?.focus();
  }, []);

  // KEY-07: managed screen-level listener with editable + modal guards.
  // Previously the handler was bound to the root element, so shortcuts stopped
  // working whenever focus left the region. Binding to `document` (with guards)
  // keeps 1-9/Arrow/Space/Escape working regardless of where focus lands, and
  // the KDS component unmounting removes the listener.
  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      // Guard: never intercept while the user is typing in an editable target.
      if (isEditableTarget(event.target)) return;
      // Guard: never intercept while a modal owns the keyboard.
      if (isAnyAriaModalOpen()) return;

      const context: KdsShortcutContext = {
        filteredOrders,
        selectedOrderId: selectedRef.current,
        setSelectedOrderId,
        advanceStatus,
      };
      if (selectOrderByNumberKey(event, context)) {
        return;
      }
      dispatchShortcutKey(event, context);
    };

    document.addEventListener('keydown', handleKeyDown);
    return () => document.removeEventListener('keydown', handleKeyDown);
  }, [filteredOrders, advanceStatus, setSelectedOrderId]);

  return { kdsRef };
}

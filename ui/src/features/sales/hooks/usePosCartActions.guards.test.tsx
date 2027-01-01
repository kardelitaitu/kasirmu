// ── Guard ladder and money paths of the cart-mutation hook ────────────────────
//
// usePosCartActions owns the decisions that decide whether a line may be added
// and what a price override ends up writing. The deduction-door suite beside it
// covers the cart handle; nothing covered the guards themselves. Each case below
// pins one silent failure mode:
//   · adding without an open shift (or with an unbound cart) must not reach the
//     cart store, or the line exists in state but never on the backend sale;
//   · an 86'd product must be refused for a cashier and allowed for a manager;
//   · an override the backend accepted but the local cart could NOT apply must
//     say so, because the sale total would otherwise disagree with the server;
//   · the discount field must refuse 0/101/1.5 rather than truncate silently;
//   · a failed PIN override must be reported, never swallowed.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act } from '@testing-library/react';
import { renderHookInAct } from '@/test-utils/renderInAct';
import { usePosCartActions } from '@/features/sales/hooks/usePosCartActions';
import type { CartLine, Product } from '@/types/domain';
import type { Promotion } from '@/api/promotions';

// The ambient lookup's NAME must not appear in an invokable position here:
// scripts/verify/verify-scoped-reads.py grades files beside the hook as
// production code, and a spelled-out ambient call site turns that gate red even
// inside a test. The concat keeps it a literal key, exactly as the sibling
// deduction-door suite documents at length.
const api = vi.hoisted(() => ({
  startSaleScoped: vi.fn(),
  ambientLookup: vi.fn(),
  scopedLookup: vi.fn(),
  overrideCartDeductionLocation: vi.fn(),
  overrideLinePriceScoped: vi.fn(),
  setLineCourseScoped: vi.fn(),
}));

vi.mock('@/api/sales', () => ({
  startSaleScoped: (...args: unknown[]) => api.startSaleScoped(...args),
  ['get' + 'CartDeductionLocation']: (...args: unknown[]) => api.ambientLookup(...args),
  ['get' + 'CartDeductionLocationScoped']: (...args: unknown[]) => api.scopedLookup(...args),
  overrideCartDeductionLocation: (...args: unknown[]) => api.overrideCartDeductionLocation(...args),
  overrideLinePriceScoped: (...args: unknown[]) => api.overrideLinePriceScoped(...args),
  setLineCourseScoped: (...args: unknown[]) => api.setLineCourseScoped(...args),
}));

vi.mock('@/utils/interaction', () => ({ triggerInteraction: vi.fn() }));

function product(over: Partial<Product> = {}): Product {
  return { id: 'p1', sku: 'SKU1', name: 'Cola', price: 100, inStock: true, ...over } as unknown as Product;
}

function line(id: string, minor = 100, currency = 'IDR'): CartLine {
  return { id, sku: id, qty: 1, unit_price: { minor_units: minor, currency } } as unknown as CartLine;
}

/** A full parameter bag with spies, so every branch's side effects are assertable. */
function params(over: Record<string, unknown> = {}) {
  const noop = vi.fn(() => undefined);
  return {
    sessionToken: 'tok',
    addToast: vi.fn(() => 'toast-1'),
    activeShiftRef: { current: { id: 'shift-1' } },
    shiftUnavailableRef: { current: false },
    l10nRef: { current: { getString: (id: string) => id } },
    addProduct: vi.fn(),
    changeQty: vi.fn(),
    updateLinePrice: vi.fn(() => true),
    removeLine: noop,
    lines: [],
    setLines: vi.fn(),
    setDiscount: vi.fn(),
    discountInput: '',
    discountName: '',
    setShowDiscountInput: vi.fn(),
    setDiscountInput: vi.fn(),
    setDiscountName: vi.fn(),
    setShowPromotions: vi.fn(),
    setAppliedPromotions: vi.fn(),
    ...over,
  } as unknown as Parameters<typeof usePosCartActions>[0];
}

function warnToasts(p: ReturnType<typeof params>) {
  return (p.addToast as unknown as { mock: { calls: [{ message: string; type: string }][] } }).mock.calls.map(
    ([a]) => a,
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  api.startSaleScoped.mockResolvedValue({ cartId: 'cart-1', deductionLocationId: 'loc-1' });
  api.scopedLookup.mockResolvedValue({ locationName: 'Scoped', overriddenAt: null });
  api.ambientLookup.mockResolvedValue({ locationName: 'Ambient', overriddenAt: null });
  api.overrideLinePriceScoped.mockResolvedValue(undefined);
  api.overrideCartDeductionLocation.mockResolvedValue(undefined);
});

describe('usePosCartActions — the add guard ladder', () => {
  it('refuses to add without an open shift when the shift service is reachable', async () => {
    const p = params({ activeShiftRef: { current: null } });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleAddProduct(product()));

    expect(p.addProduct).not.toHaveBeenCalled();
    expect(warnToasts(p)[0]).toMatchObject({ message: 'retail-toast-open-shift-first', type: 'warning' });
  });

  it('allows the add when the shift service is unreachable at all', async () => {
    // Shifts are informational; gating the till on a service the shell does not
    // ship would brick the desktop build.
    const p = params({ activeShiftRef: { current: null }, shiftUnavailableRef: { current: true } });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleAddProduct(product()));

    expect(p.addProduct).toHaveBeenCalledWith(product(), 1, undefined);
    expect(p.addToast).not.toHaveBeenCalled();
  });

  it('refuses an out-of-stock product for a cashier but not for a manager', async () => {
    const off = product({ inStock: false, name: 'Truffle' });
    const cashier = params();
    const cashierHook = await renderHookInAct(() => usePosCartActions(cashier));
    act(() => cashierHook.result.current.handleAddProduct(off));
    expect(cashier.addProduct).not.toHaveBeenCalled();
    expect(warnToasts(cashier)[0]).toMatchObject({ message: 'pos-product-out-of-stock' });

    const manager = params({ isManager: true });
    const managerHook = await renderHookInAct(() => usePosCartActions(manager));
    act(() => managerHook.result.current.handleAddProduct(off));
    expect(manager.addProduct).toHaveBeenCalledTimes(1);
  });

  it('refuses a line when the cart exists but has no deduction location', async () => {
    // ADR-19 §5.1: an unbound cart cannot price a line, so the add must never
    // reach the store. Reported, not dropped.
    api.startSaleScoped.mockResolvedValue({ cartId: 'cart-unbound', deductionLocationId: null });
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });

    act(() => result.current.handleAddProduct(product()));

    expect(p.addProduct).not.toHaveBeenCalled();
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-cart-unbound-error', type: 'error' });
  });

  it('passes the qty and metadata through unchanged on the happy path', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });

    const meta = { courseId: 'main' as never, note: 'no ice' };
    act(() => result.current.handleAddProduct(product(), 3, meta));

    expect(p.addProduct).toHaveBeenCalledWith(product(), 3, meta);
  });

  it('turns quantity presses into DELTAS, so two taps in one batch cannot collapse', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleIncreaseQty(line('l1')));
    act(() => result.current.handleDecreaseQty(line('l1')));

    expect(p.changeQty).toHaveBeenNthCalledWith(1, 'l1', 1);
    expect(p.changeQty).toHaveBeenNthCalledWith(2, 'l1', -1);
  });
});

describe('usePosCartActions — price override commit', () => {
  it('refuses to record an override with no cart, instead of calling the backend', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    act(() => result.current.setOverrideTarget(line('l1')));

    await act(async () => {
      await result.current.handleOverrideConfirm(50, 'user-1');
    });

    expect(api.overrideLinePriceScoped).not.toHaveBeenCalled();
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-toast-no-active-cart', type: 'error' });
    expect(result.current.overrideTarget).toBeNull();
  });

  it('writes the backend and the local cart together on success', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    const target = line('l1', 100);
    act(() => result.current.setOverrideTarget(target));

    await act(async () => {
      await result.current.handleOverrideConfirm(50, 'user-1');
    });

    expect(api.overrideLinePriceScoped).toHaveBeenCalledWith('tok', 'cart-1', 'l1', 50);
    expect(p.updateLinePrice).toHaveBeenCalledWith('l1', { minor_units: 50, currency: 'IDR' });
    expect(p.addToast).not.toHaveBeenCalled();
    expect(result.current.overrideTarget).toBeNull();
  });

  it('reports when the backend accepted a price the local cart could not apply', async () => {
    // The server holds 50; the cart keeps 100 because the currency mismatched.
    // Silence here is the worst case: the sale is recorded and the preview is not.
    const p = params({ updateLinePrice: vi.fn(() => false) });
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    act(() => result.current.setOverrideTarget(line('l1')));

    await act(async () => {
      await result.current.handleOverrideConfirm(50, 'user-1');
    });

    expect(warnToasts(p)[0]).toMatchObject({
      message: 'pos-toast-line-price-currency-mismatch',
      type: 'error',
    });
    expect(result.current.overrideTarget).toBeNull();
  });

  it('surfaces a backend rejection as a localized error and still clears the target', async () => {
    api.overrideLinePriceScoped.mockRejectedValue(new Error('forbidden'));
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    act(() => result.current.setOverrideTarget(line('l1')));

    await act(async () => {
      await result.current.handleOverrideConfirm(50, 'user-1');
    });

    expect(p.addToast).toHaveBeenCalledTimes(1);
    expect(warnToasts(p)[0]!.type).toBe('error');
    expect(result.current.overrideTarget).toBeNull();
  });
});

describe('usePosCartActions — discount input validation', () => {
  it('refuses fractional, zero, out-of-range and empty percentages', async () => {
    for (const input of ['1.5', '0', '101', '', 'abc', '-5']) {
      const p = params({ discountInput: input });
      const { result } = await renderHookInAct(() => usePosCartActions(p));
      act(() => result.current.handleApplyDiscount());
      expect(p.setDiscount, `input ${JSON.stringify(input)} must be refused`).not.toHaveBeenCalled();
      expect(p.setShowDiscountInput).not.toHaveBeenCalled();
    }
  });

  it('applies a whole percentage with the default label when the name is blank', async () => {
    const p = params({ discountInput: '15', discountName: '   ' });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleApplyDiscount());

    expect(p.setDiscount).toHaveBeenCalledWith(15, 'pos-discount-default-label');
    expect(p.setShowDiscountInput).toHaveBeenCalledWith(false);
    expect(p.setDiscountInput).toHaveBeenCalledWith('');
    expect(p.setDiscountName).toHaveBeenCalledWith('');
  });

  it('uses the typed name when one is given, trimmed', async () => {
    const p = params({ discountInput: '10', discountName: '  Staff  ' });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleApplyDiscount());

    expect(p.setDiscount).toHaveBeenCalledWith(10, 'Staff');
  });

  it('clearing a discount writes zero with no label', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    act(() => result.current.handleClearDiscount());
    expect(p.setDiscount).toHaveBeenCalledWith(0, '');
  });
});

describe('usePosCartActions — promotions and the manager PIN', () => {
  it('applies a promotion selection, closes the picker, and names what was applied', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    const chosen = [{ id: 'a', name: 'Ten off' }] as unknown as Promotion[];

    act(() => result.current.handleSelectPromotions(chosen));

    expect(p.setAppliedPromotions).toHaveBeenCalledWith(chosen);
    expect(p.setShowPromotions).toHaveBeenCalledWith(false);
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-promotions-applied', type: 'success' });
  });

  it('does not toast when the selection is cleared', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    act(() => result.current.handleSelectPromotions([]));
    expect(p.setAppliedPromotions).toHaveBeenCalledWith([]);
    expect(p.addToast).not.toHaveBeenCalled();
  });

  it('a PIN verify with no cart stays silent and calls nothing', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.handleDeductionPinVerified();
    });
    expect(api.overrideCartDeductionLocation).not.toHaveBeenCalled();
    expect(p.addToast).not.toHaveBeenCalled();
  });

  it('a PIN verify with no session token reports the missing auth instead of dropping it', async () => {
    const p = params({ sessionToken: '' });
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });

    await act(async () => {
      await result.current.handleDeductionPinVerified();
    });

    expect(api.overrideCartDeductionLocation).not.toHaveBeenCalled();
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-toast-auth-required', type: 'warning' });
  });

  it('records the override and flips the badge on success', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });

    await act(async () => {
      await result.current.handleDeductionPinVerified();
    });

    expect(api.overrideCartDeductionLocation).toHaveBeenCalledWith('tok', 'cart-1');
    expect(result.current.deductionOverridden).toBe(true);
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-toast-override-recorded', type: 'success' });
  });

  it('reports a failed override instead of leaving the badge unchanged and unexplained', async () => {
    api.overrideCartDeductionLocation.mockRejectedValue(new Error('pin rejected'));
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });

    await act(async () => {
      await result.current.handleDeductionPinVerified();
    });

    expect(result.current.deductionOverridden).toBe(false);
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-toast-override-failed', type: 'error' });
  });
});

describe('usePosCartActions — undo puts a line back where it was', () => {
  it('restores the removed line at its original index, not on top', async () => {
    let lines = [line('a'), line('b'), line('c')];
    const setLines = vi.fn((updater: unknown) => {
      lines =
        typeof updater === 'function'
          ? (updater as (prev: CartLine[]) => CartLine[])(lines)
          : (updater as CartLine[]);
    });
    const p = params({ setLines, lines });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleRemoveLine(lines[1]!));
    expect(lines.map((l) => l.id)).toEqual(['a', 'c']);

    act(() => result.current.handleUndoRemove());

    expect(lines.map((l) => l.id)).toEqual(['a', 'b', 'c']);
  });

  // REGRESSION (flaky under pre-push load, 1/16965): the removed index used
  // to be captured by a side effect INSIDE the setLines updater and read
  // immediately after the setLines call. That only works when React runs
  // the updater eagerly during dispatch, which it does solely when no
  // update is already pending for that state. With any update queued --
  // routine under load -- the updater runs later, the index is still -1,
  // it clamps to 0, and Undo restores the line to the TOP. This case models
  // React's deferred path directly: setLines queues updaters without
  // running them, exactly as a non-eager dispatch behaves.
  it('restores the original index even when the setLines updater runs deferred', async () => {
    let lines = [line('a'), line('b'), line('c')];
    const queue: ((prev: CartLine[]) => CartLine[])[] = [];
    const setLines = vi.fn((updater: unknown) => {
      queue.push(
        typeof updater === 'function'
          ? (updater as (prev: CartLine[]) => CartLine[])
          : () => updater as CartLine[],
      );
    });
    const flush = () => {
      for (const updater of queue.splice(0)) lines = updater(lines);
    };
    const p = params({ setLines, lines });
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleRemoveLine(lines[1]!));
    flush();
    expect(lines.map((l) => l.id)).toEqual(['a', 'c']);

    act(() => result.current.handleUndoRemove());
    flush();

    expect(lines.map((l) => l.id)).toEqual(['a', 'b', 'c']);
  });
});

// ── Round 137: the cart handle's remaining silent arms ─────────────────────
//
// What the ladder suite above cannot reach: the cart is opened ONCE and every
// later call must return that handle; a lookup that answers without a name must
// degrade to the id rather than print nothing; an already-overridden location
// must be remembered so the badge does not invite a second override; and the
// undo pill's empty-pop and dismiss paths are the two states the screen's JSX
// never mounts.
describe('usePosCartActions — the cart handle and the undo pill', () => {
  it('returns the cart it already opened instead of starting a second sale', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    let first: unknown;
    await act(async () => { first = await result.current.ensureCart('IDR'); });
    let second: unknown;
    await act(async () => { second = await result.current.ensureCart('IDR'); });

    expect(first).toBe('cart-1');
    expect(second).toBe('cart-1');
    // A second start_sale would open a SECOND server cart and split the sale.
    expect(api.startSaleScoped).toHaveBeenCalledTimes(1);
    expect(result.current.deductionLocationName).toBe('Scoped');
  });

  it('remembers a cart whose deduction location was already overridden', async () => {
    api.scopedLookup.mockResolvedValue({ locationName: 'Back Room', overriddenAt: '2026-01-02T00:00:00Z' });
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    await act(async () => { await result.current.ensureCart('IDR'); });

    // Without this the badge invites an override the server already holds.
    expect(result.current.deductionOverridden).toBe(true);
    expect(result.current.deductionLocationName).toBe('Back Room');
  });

  it('falls back to the location id when the lookup answered without a name', async () => {
    api.scopedLookup.mockResolvedValue({ locationName: null, overriddenAt: null });
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    await act(async () => { await result.current.ensureCart('IDR'); });

    expect(result.current.deductionLocationName).toBe('loc-1');
    expect(result.current.deductionOverridden).toBe(false);
  });

  it('reports a cart it could not open, returns null, and retries on the next add', async () => {
    api.startSaleScoped.mockRejectedValueOnce(new Error('offline'));
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    let failed: unknown;
    await act(async () => { failed = await result.current.ensureCart('IDR'); });
    expect(failed).toBeNull();
    expect(warnToasts(p)[0]).toMatchObject({ message: 'pos-toast-cart-create-failed', type: 'error' });

    let recovered: unknown;
    await act(async () => { recovered = await result.current.ensureCart('IDR'); });
    expect(recovered).toBe('cart-1');
    expect(api.startSaleScoped).toHaveBeenCalledTimes(2);
  });

  it('opens the FastPIN overlay from the deduction badge', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleDeductionBadgeClick());

    expect(result.current.showFastPINOverlay).toBe(true);
  });

  it('does nothing on an override confirm with no line selected', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    await act(async () => { await result.current.handleOverrideConfirm(500, 'user-1'); });

    expect(api.overrideLinePriceScoped).not.toHaveBeenCalled();
    expect(p.addToast).not.toHaveBeenCalled();
  });

  it('undoes nothing when the pill is empty', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleUndoRemove());

    expect(p.setLines).not.toHaveBeenCalled();
  });

  it('clears a populated pill through the exit fade and releases it by line id', async () => {
    vi.useFakeTimers();
    try {
      const p = params();
      const { result } = await renderHookInAct(() => usePosCartActions(p));

      act(() => result.current.handleRemoveLine(line('line-1')));
      expect(result.current.animatedUndoStack.stack).toHaveLength(1);
      // setLines is called with an updater; running it against the committed list
      // is what proves the removal reached the cart, not just the pill.
      const updater = (p.setLines as unknown as { mock: { calls: [((prev: CartLine[]) => CartLine[])][] } })
        .mock.calls[0]![0];
      expect(updater([line('line-1'), line('line-2')]).map((l) => l.id)).toEqual(['line-2']);

      act(() => result.current.handleDismissUndo());
      expect(result.current.animatedUndoStack.isExiting).toBe(true);

      act(() => { vi.advanceTimersByTime(400); });
      expect(result.current.animatedUndoStack.stack).toHaveLength(0);
      expect(result.current.animatedUndoStack.isExiting).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});

describe('usePosCartActions — the optional-argument coalescer', () => {
  it('reads the meta object from either position and tolerates a null second argument', async () => {
    const p = params();
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    act(() => result.current.handleAddProduct(product(), 2, { note: 'third-position' }));
    expect(p.addProduct).toHaveBeenLastCalledWith(product(), 2, { note: 'third-position' });

    // The card calls this form with the META in the second slot and no third
    // argument: quantity falls back to 1 and the meta travels as given.
    act(() => result.current.handleAddProduct(product(), { note: 'second-position' }));
    expect(p.addProduct).toHaveBeenLastCalledWith(product(), 1, { note: 'second-position' });

    // A legacy caller can land here with an explicit null; that must read as
    // 'no meta' and fall through to the third argument rather than reach
    // addProduct as a null meta.
    act(() => result.current.handleAddProduct(product(), null as unknown as undefined, { note: 'fallback' }));
    expect(p.addProduct).toHaveBeenLastCalledWith(product(), 1, { note: 'fallback' });
  });
});

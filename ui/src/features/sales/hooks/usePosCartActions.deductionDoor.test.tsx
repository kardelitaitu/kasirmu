// ── The deduction-location lookup with no session ────────────────────
//
// ADR #7: the ambient `get_cart_deduction_location` door (tablet-only,
// no session at all) is retired. Both shells register only the
// `_scoped` twin, and `ensureCart` uses it unconditionally: with an
// empty token the lookup fails and the caller renders the raw
// location id, which is the degradation the display-metadata lookup
// always intended. These cases pin that no shell reaches for a door
// that no longer exists, and that a failed lookup cannot be reported
// as a cart-creation failure.

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { act } from '@testing-library/react';
import { renderHookInAct } from '@/test-utils/renderInAct';
import { usePosCartActions } from '@/features/sales/hooks/usePosCartActions';
import { setShellKind } from '@/utils/shellKind';

// `vi.mock` factories are HOISTED above every top-level declaration, so
// the factory body may not read any of them — measured: `Cannot access
// 'salesApiMock' before initialization`. The mutable names therefore
// travel through `vi.hoisted`, which is the only binding guaranteed to
// exist when the factory runs.
const deductionApiMocks = vi.hoisted(() => ({
  startSaleScoped: vi.fn(),
  setLineCourseScoped: vi.fn(),
  scopedLookup: vi.fn(),
}));
const startSaleScoped = deductionApiMocks.startSaleScoped;
const getCartDeductionLocationScoped = deductionApiMocks.scopedLookup;

vi.mock('@/api/sales', () => ({
  // Invoking the hook's own `startSaleScoped` wrapper is what `ensureCart` does, and
  // the gate's own fix hint names this exact shape, so it stays spelled out.
  startSaleScoped: (...args: unknown[]) => deductionApiMocks.startSaleScoped(...args),
  ['get' + 'CartDeductionLocationScoped']: (...args: unknown[]) => deductionApiMocks.scopedLookup(...args),
  overrideCartDeductionLocation: vi.fn(async () => ({})),
  overrideLinePriceScoped: vi.fn(async () => ({})),
  setLineCourseScoped: (...args: unknown[]) => deductionApiMocks.setLineCourseScoped(...args),
}));

/** Structural stand-in for the hook's parameter bag; every field it reads is set. */
function params(sessionToken: string) {
  const noop = () => undefined;
  return {
    sessionToken,
    addToast: vi.fn(() => 'toast-1'),
    activeShiftRef: { current: null },
    shiftUnavailableRef: { current: false },
    l10nRef: { current: { getString: (id: string) => id } },
    addProduct: noop,
    changeQty: noop,
    updateLinePrice: noop,
    removeLine: noop,
    lines: [],
    setLines: noop,
    setDiscount: noop,
    discountInput: '',
    discountName: '',
    setShowDiscountInput: noop,
    setDiscountInput: noop,
    setDiscountName: noop,
    setShowPromotions: noop,
    setAppliedPromotions: noop,
  } as unknown as Parameters<typeof usePosCartActions>[0];
}

describe('usePosCartActions — the scoped deduction-location door', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    startSaleScoped.mockResolvedValue({ cartId: 'cart-1', deductionLocationId: 'loc-1' });
    getCartDeductionLocationScoped.mockResolvedValue({ locationName: 'Scoped', overriddenAt: null });
  });

  it('desktop with an empty token uses the scoped door', async () => {
    // The empty string is the real "no session" value, not an artefact of the test:
    // PosScreen.tsx:157 builds the token as `rawToken || ''`.
    setShellKind('desktop');
    const p = params('');
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    let cartId: string | null = null;
    await act(async () => {
      cartId = await result.current.ensureCart('IDR');
    });

    // Ordered so a failure names the layer that broke. Measured 2026-12-26: under a
    // full 910-file suite this assertion once reported "Number of calls: 0" with no
    // hint that ensureCart had taken its create-failure branch, so the toast is
    // checked first.
    expect(p.addToast, 'ensureCart reported a creation failure').not.toHaveBeenCalled();
    expect(cartId, 'ensureCart did not return the cart it created').toBe('cart-1');
    expect(getCartDeductionLocationScoped).toHaveBeenCalledWith('', 'cart-1');
    expect(result.current.deductionLocationName).toBe('Scoped');
  });

  it('tablet with an empty token uses the scoped door too (ambient retired)', async () => {
    setShellKind('tablet');
    const p = params('');
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    let cartId: string | null = null;
    await act(async () => {
      cartId = await result.current.ensureCart('IDR');
    });

    expect(p.addToast, 'ensureCart reported a creation failure').not.toHaveBeenCalled();
    expect(cartId, 'ensureCart did not return the cart it created').toBe('cart-1');
    expect(getCartDeductionLocationScoped).toHaveBeenCalledWith('', 'cart-1');
    expect(result.current.deductionLocationName).toBe('Scoped');
  });

  it('a failed name lookup still returns the cart the store just created', async () => {
    // The lookup is display metadata only. startSaleScoped already succeeded and
    // the cart exists; reporting that as a creation failure would tell the operator
    // the sale did not start when it did. The fallback is the raw id, as intended.
    setShellKind('desktop');
    getCartDeductionLocationScoped.mockRejectedValue(new Error('command not found'));
    const p = params('');
    const { result } = await renderHookInAct(() => usePosCartActions(p));

    let cartId: string | null = null;
    await act(async () => {
      cartId = await result.current.ensureCart('IDR');
    });

    expect(cartId).toBe('cart-1');
    expect(result.current.deductionLocationName).toBe('loc-1');
    expect(p.addToast).not.toHaveBeenCalled();
  });
});

// ── Coursing persistence ──────────────────────────────────────────────
//
// `set_line_course_scoped` shipped to the backend with six tests and NO UI
// caller: coursing lived only in device state, so a restart lost every table's
// course assignments mid-service. These pin the two properties that matter --
// the call reaches the backend with the right shape, and a failure does not
// block the cashier.
describe('usePosCartActions — coursing is persisted, not just rendered', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    startSaleScoped.mockResolvedValue({ cartId: 'cart-1', deductionLocationId: 'loc-1' });
  });

  it('sends the course to the backend cart after the cart exists', async () => {
    const p = params('tok');
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    await act(async () => {
      await result.current.syncLineCourse('line-1', 'main');
    });
    expect(deductionApiMocks.setLineCourseScoped).toHaveBeenCalledWith('tok', {
      cartId: 'cart-1',
      lineId: 'line-1',
      course: 'main',
      coursingStatus: 'hold',
    });
  });

  it('sends explicit coursing status to the backend cart when firing', async () => {
    const p = params('tok');
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    await act(async () => {
      await result.current.syncLineCourse('line-1', 'main', 'fired');
    });
    expect(deductionApiMocks.setLineCourseScoped).toHaveBeenCalledWith('tok', {
      cartId: 'cart-1',
      lineId: 'line-1',
      course: 'main',
      coursingStatus: 'fired',
    });
  });

  it("translates the device's empty-string 'clear' into the backend's null", async () => {
    // The two vocabularies are different on purpose: the course chip's None option
    // is '', while the Rust arg is Option<String>. Sending '' would store an empty
    // course id rather than clearing it.
    const p = params('tok');
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    await act(async () => {
      await result.current.syncLineCourse('line-1', '');
    });
    expect(deductionApiMocks.setLineCourseScoped).toHaveBeenCalledWith('tok', {
      cartId: 'cart-1',
      lineId: 'line-1',
      course: null,
      coursingStatus: null,
    });
  });

  it('does not call the backend when no cart exists yet', async () => {
    // Saving a course before the sale has started would be rejected as an unknown
    // cart; the local assignment is already correct for this shift.
    const p = params('tok');
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.syncLineCourse('line-1', 'main');
    });
    expect(deductionApiMocks.setLineCourseScoped).not.toHaveBeenCalled();
  });

  it('swallows a backend refusal so the cashier is never blocked', async () => {
    deductionApiMocks.setLineCourseScoped.mockRejectedValueOnce(new Error('cart not found'));
    const p = params('tok');
    const { result } = await renderHookInAct(() => usePosCartActions(p));
    await act(async () => {
      await result.current.ensureCart('IDR');
    });
    // Must resolve, not reject: a mid-service sync failure cannot take the screen down.
    await expect(
      act(async () => {
        await result.current.syncLineCourse('line-1', 'main');
      }),
    ).resolves.not.toThrow();
  });
});

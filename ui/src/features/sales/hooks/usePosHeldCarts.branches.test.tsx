/**
 * Branch coverage for the held-cart hook's two untrusted-payload seams.
 *
 * usePosHeldCarts had no dedicated suite: every case it ever saw arrived through
 * PosScreen's own tests, which drive the hook with one well-formed shape in each
 * direction. That is enough for the statements and not for the arms, so three
 * whole classes of decision were dark in both coverage runs:
 *
 *  1. the HOLD guards that return silently — no session, an empty cart, a
 *     non-dine-in order whose table/PAX must NOT be persisted;
 *  2. the RESUME validator — a cart_data blob is untrusted JSON written by
 *     holdCartScoped, round-tripped through SQLite and read back here, and its
 *     qty/unit_price feed the cart subtotal directly (a non-numeric value
 *     makes the whole cart NaN minor units);
 *  3. the legacy-tab shapes — a tab persisted before lines/orderType existed,
 *     or one whose guestCount predates the dine-in-only gate.
 *
 * The hook is exercised directly with renderHook; only the IPC module, the lease
 * registry, the workspace scope and the exit-animation timer are mocked. The
 * localization ref is a plain getString so the assertions read the FTL id.
 */
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderHook, act } from '@testing-library/react';

const m = vi.hoisted(() => ({
  holdCartScoped: vi.fn(),
  listOpenBillsScoped: vi.fn(),
  getHeldCartScoped: vi.fn(),
  deleteHeldCartScoped: vi.fn(),
  claimLease: vi.fn(),
  releaseLease: vi.fn(),
  getConflict: vi.fn(),
  listen: vi.fn(),
  scope: { current: { typeKey: 'restaurant-pos' } as { typeKey?: string } | null },
}));

vi.mock('@/api/sales', () => ({
  holdCartScoped: m.holdCartScoped,
  listOpenBillsScoped: m.listOpenBillsScoped,
  getHeldCartScoped: m.getHeldCartScoped,
  deleteHeldCartScoped: m.deleteHeldCartScoped,
}));

vi.mock('@/api/tauri', () => ({ listen: m.listen }));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspaceScope: () => m.scope.current,
}));

vi.mock('@/features/sales/hooks/useTabLeases', () => ({
  useTabLeases: () => ({
    claimLease: m.claimLease,
    releaseLease: m.releaseLease,
    getConflict: m.getConflict,
  }),
}));

vi.mock('@/hooks/useExitAnimation', () => ({
  useExitAnimation: (open: boolean, onClose: () => void) => ({
    shouldRender: open,
    exiting: false,
    requestClose: onClose,
  }),
}));

import type { CartLine, Money } from '@/types/domain';
import type { ShiftDto } from '@/api/shifts';
import { usePosHeldCarts, type UsePosHeldCartsParams } from './usePosHeldCarts';

const l10n = {
  getString: (id: string, args?: Record<string, string | number>) =>
    args === undefined ? id : id + ' ' + JSON.stringify(args),
};
const l10nRef = { current: l10n } as unknown as UsePosHeldCartsParams['l10nRef'];

/** A cart line shaped like the one the POS builds. */
const line = (over: Record<string, unknown> = {}): CartLine =>
  ({
    id: 'line-1',
    sku: 'SKU-1',
    name: 'Kopi',
    qty: 2,
    unit_price: { minor_units: 5000, currency: 'IDR' },
    ...over,
  }) as unknown as CartLine;

/** A held-cart row as getHeldCartScoped returns it. */
const heldFull = (cartData: unknown, over: Record<string, unknown> = {}) =>
  ({
    id: 'held-1',
    label: 'Table 5',
    cart_data: JSON.stringify(cartData),
    item_count: 1,
    total_minor: 10000,
    currency: 'IDR',
    bill_type: 'open_bill',
    customer_name: '',
    ...over,
  }) as never;

let addToast: ReturnType<typeof vi.fn>;
let resetCart: ReturnType<typeof vi.fn>;
let setAppliedPromotions: ReturnType<typeof vi.fn>;
let setLines: ReturnType<typeof vi.fn>;
let setDiscount: ReturnType<typeof vi.fn>;
let setTableNumber: ReturnType<typeof vi.fn>;
let setCustomerName: ReturnType<typeof vi.fn>;
let setGuestCount: ReturnType<typeof vi.fn>;
let setTipPercent: ReturnType<typeof vi.fn>;
let setServiceCharge: ReturnType<typeof vi.fn>;
let setOrderType: ReturnType<typeof vi.fn>;
let onDispatchKitchen: ReturnType<typeof vi.fn>;
let onRestoreDeductionLocation: ReturnType<typeof vi.fn>;

const baseProps = (over: Partial<UsePosHeldCartsParams> = {}): UsePosHeldCartsParams =>
  ({
    sessionToken: 'tok-1',
    addToast: addToast as never,
    l10nRef,
    activeShift: { id: 'shift-1' } as unknown as ShiftDto,
    lines: [line()],
    subtotal: { minor_units: 10000, currency: 'IDR' } as Money,
    discountPercent: 0,
    discountLabel: '',
    resetCart: resetCart as never,
    setAppliedPromotions: setAppliedPromotions as never,
    setLines: setLines as never,
    setDiscount: setDiscount as never,
    setTableNumber: setTableNumber as never,
    setCustomerName: setCustomerName as never,
    setGuestCount: setGuestCount as never,
    setTipPercent: setTipPercent as never,
    setServiceCharge: setServiceCharge as never,
    setOrderType: setOrderType as never,
    onDispatchKitchen: onDispatchKitchen as never,
    onRestoreDeductionLocation: onRestoreDeductionLocation as never,
    ...over,
  }) as UsePosHeldCartsParams;

const mount = (over: Partial<UsePosHeldCartsParams> = {}) =>
  renderHook((props: UsePosHeldCartsParams) => usePosHeldCarts(props), {
    initialProps: baseProps(over),
  });

/** The cart_data object handed to the last holdCartScoped call. */
const heldPayload = () => {
  const call = m.holdCartScoped.mock.calls.at(-1);
  expect(call).toBeDefined();
  return JSON.parse((call![1] as { cart_data: string }).cart_data);
};

/** The toast handed to the last addToast call. */
const lastToast = (): { message?: unknown; type?: string } =>
  addToast.mock.calls.at(-1)![0] as { message?: unknown; type?: string };

beforeEach(() => {
  vi.clearAllMocks();
  m.scope.current = { typeKey: 'restaurant-pos' };
  m.listen.mockResolvedValue(() => {});
  m.listOpenBillsScoped.mockResolvedValue([]);
  m.holdCartScoped.mockResolvedValue({ id: 'held-1' });
  m.getHeldCartScoped.mockResolvedValue(null);
  m.deleteHeldCartScoped.mockResolvedValue(undefined);
  m.claimLease.mockResolvedValue(undefined);
  m.releaseLease.mockResolvedValue(undefined);
  m.getConflict.mockReturnValue(null);
  addToast = vi.fn();
  resetCart = vi.fn();
  setAppliedPromotions = vi.fn();
  setLines = vi.fn();
  setDiscount = vi.fn();
  setTableNumber = vi.fn();
  setCustomerName = vi.fn();
  setGuestCount = vi.fn();
  setTipPercent = vi.fn();
  setServiceCharge = vi.fn();
  setOrderType = vi.fn();
  onDispatchKitchen = vi.fn();
  onRestoreDeductionLocation = vi.fn();
});

describe('usePosHeldCarts — holding a tab', () => {
  it('returns silently when there is nothing to hold', async () => {
    const { result } = mount({ lines: [], subtotal: null });
    await act(async () => {
      await result.current.handleOpenBill();
    });

    // Not an error the cashier can act on: the Hold button is disabled in this
    // state, so a toast would be noise on a race the screen already covers.
    expect(m.holdCartScoped).not.toHaveBeenCalled();
    expect(addToast).not.toHaveBeenCalled();
    expect(result.current.openingBill).toBe(false);
  });

  it('parks a takeaway without the table number or the party size', async () => {
    const { result } = mount({
      orderType: 'takeaway',
      tableNumber: 'T99',
      customerName: 'Budi',
      guestCount: '4',
      dispatchOnTabSave: false,
      lines: [line({ dispatchedQty: 1 })],
    });
    await act(async () => {
      await result.current.handleOpenBill();
    });

    const payload = heldPayload();
    // DINE-IN ONLY: both keys are OMITTED (not blanked) for a takeaway, but the
    // order type itself must survive so the resumed cart prints the right bill.
    expect('tableNumber' in payload).toBe(false);
    expect('guestCount' in payload).toBe(false);
    expect(payload.orderType).toBe('takeaway');
    // dispatchOnTabSave === false keeps the lines exactly as they are: the
    // already-dispatched unit count travels through the hold untouched.
    expect(payload.lines).toHaveLength(1);
    expect(payload.lines[0].dispatchedQty).toBe(1);
    expect(payload.lines[0].qty).toBe(2);
    expect(onDispatchKitchen).not.toHaveBeenCalled();
    expect(m.holdCartScoped).toHaveBeenCalledTimes(1);
  });

  it('stamps every line as dispatched and replaces the tab it is editing', async () => {
    const { result } = mount({
      tableNumber: '5',
      customerName: 'Ani',
      guestCount: '2',
      tipPercent: 10,
      serviceChargeEnabled: true,
      serviceChargePercent: 5,
      payableTotalRef: {
        current: { total: { minor_units: 12345, currency: 'IDR' } as Money, includedTaxMinor: 345 },
      },
      deductionLocationIdRef: { current: 'loc-3' },
    });
    act(() => result.current.setActiveOpenBillId('held-7'));

    await act(async () => {
      await result.current.handleOpenBill();
    });

    // Updating an existing tab retires the row it is replacing BEFORE the new
    // one lands: a refused save must not leave two copies of the bill.
    expect(m.deleteHeldCartScoped).toHaveBeenCalledWith('tok-1', 'held-7');
    expect(m.releaseLease).toHaveBeenCalledWith('held-7');
    expect(m.deleteHeldCartScoped.mock.invocationCallOrder[0]!).toBeLessThan(
      m.holdCartScoped.mock.invocationCallOrder[0]!,
    );

    const args = m.holdCartScoped.mock.calls.at(-1)![1] as Record<string, unknown>;
    expect(args['bill_type']).toBe('open_bill');
    // The payable total (discounts and tax applied) is what the parked row must
    // show, not the pre-discount subtotal.
    expect(args['total_minor']).toBe(12345);
    expect(args['customer_name']).toBe('Ani');
    expect(args['deduction_location_id']).toBe('loc-3');

    const payload = heldPayload();
    expect(payload.includedTaxMinor).toBe(345);
    expect(payload.tableNumber).toBe('5');
    expect(payload.guestCount).toBe('2');
    expect(payload.tipPercent).toBe(10);
    expect(payload.serviceChargeEnabled).toBe(true);
    expect(payload.serviceChargePercent).toBe(5);
    // Every unit on the tab is now committed to the kitchen.
    expect(payload.lines[0].dispatchedQty).toBe(2);
    expect(lastToast()).toMatchObject({ type: 'success' });
    expect(String(lastToast().message)).toContain('pos-toast-bill-updated');
    expect(resetCart).toHaveBeenCalled();
    expect(result.current.activeOpenBillId).toBeNull();
  });

  it('refuses to hold a tab before the shift is open', async () => {
    const { result } = mount({ activeShift: null });
    await act(async () => {
      await result.current.handleOpenBill();
    });

    expect(m.holdCartScoped).not.toHaveBeenCalled();
    expect(lastToast()).toMatchObject({ type: 'warning' });
    expect(String(lastToast().message)).toContain('retail-toast-open-shift-first');
  });

  it('ignores a second press that lands inside the first round-trip', async () => {
    let release: (value: unknown) => void = () => {};
    m.holdCartScoped.mockReturnValueOnce(
      new Promise((resolve) => {
        release = resolve;
      }),
    );
    // No kitchen dispatch: that await would move the hold into a later tick and
    // the test would be asserting the harness, not the guard.
    const { result } = mount({ onDispatchKitchen: undefined as never });
    act(() => {
      void result.current.handleOpenBill();
      void result.current.handleOpenBill();
    });

    // MEASURED before the ref existed: two presses produced two holds, so one
    // sale created two open bills. The button's disabled state cannot close this
    // window — React does not re-render between two clicks inside one await.
    expect(m.holdCartScoped).toHaveBeenCalledTimes(1);

    await act(async () => {
      release({ id: 'held-1' });
    });
    expect(result.current.openingBill).toBe(false);
  });

  it('carries coursing, modifiers and a line note through the hold', async () => {
    const { result } = mount({
      tableNumber: '3',
      lines: [
        line({
          courseId: 'main',
          coursingStatus: 'ready',
          modifiers: [{ id: 'mod-1', name: 'Extra shot', price_minor: 1000 }],
          note: 'no sugar',
        }),
      ],
    });
    await act(async () => {
      await result.current.handleOpenBill();
    });

    const payloadLine = heldPayload().lines[0];
    // A held bill resumes through the checkout push, so every coursing decision
    // the operator made must survive the round-trip through SQLite.
    expect(payloadLine.courseId).toBe('main');
    expect(payloadLine.coursingStatus).toBe('ready');
    expect(payloadLine.modifiers).toEqual([{ id: 'mod-1', name: 'Extra shot', price_minor: 1000 }]);
    expect(payloadLine.note).toBe('no sugar');
    expect(payloadLine.dispatchedQty).toBe(2);
  });

  it('omits the dispatch stamp for a line that never reached the kitchen', async () => {
    const { result } = mount({ dispatchOnTabSave: false });
    await act(async () => {
      await result.current.handleOpenBill();
    });

    // Nothing is dispatched on this path, so stamping qty would claim food the
    // kitchen never received and the next hold would print a zero delta.
    expect('dispatchedQty' in heldPayload().lines[0]).toBe(false);
  });

  it('reports a refused hold and leaves the cart alone', async () => {
    m.holdCartScoped.mockRejectedValueOnce({ kind: 'internal' });
    const { result } = mount();
    await act(async () => {
      await result.current.handleOpenBill();
    });

    expect(resetCart).not.toHaveBeenCalled();
    expect(lastToast()).toMatchObject({ type: 'error' });
    expect(String(lastToast().message)).toContain('pos-toast-bill-save-failed');
    // The guard is released so the cashier can retry the tab it refused.
    expect(result.current.openingBill).toBe(false);
  });
});

describe('usePosHeldCarts — listing open bills', () => {
  it('does not spend a round-trip without a session token', async () => {
    const { result } = mount({ sessionToken: '' });
    // The mount effect skips the read on its own (no token), so the explicit
    // caller is what exercises the guard the choke point also applies.
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    expect(m.listOpenBillsScoped).not.toHaveBeenCalled();
    expect(addToast).not.toHaveBeenCalled();
  });

  it('stays silent for a refused or expired session', async () => {
    const { result } = mount();
    m.listOpenBillsScoped.mockRejectedValueOnce({ kind: 'invalidSession', message: 'expired' });
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    m.listOpenBillsScoped.mockRejectedValueOnce({
      kind: 'unexpected',
      message: 'permission denied: not a restaurant workspace',
    });
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    expect(addToast).not.toHaveBeenCalled();
  });

  it('drops the tab listener it opened when the screen unmounts first', async () => {
    let resolveListen: ((unlisten: () => void) => void) | null = null;
    m.listen.mockReturnValueOnce(
      new Promise<() => void>((resolve) => {
        resolveListen = resolve;
      }),
    );
    const { unmount } = mount();
    unmount();

    const unlisten = vi.fn();
    await act(async () => {
      resolveListen!(unlisten);
    });
    // The subscription resolved after the teardown already ran, which is the one
    // ordering in which a leaked listener would keep loading open bills forever.
    expect(unlisten).toHaveBeenCalled();
  });

  it('surfaces a rejection that is not an Error object', async () => {
    const { result } = mount();
    // No braces, so parseAppError cannot type it: the fallback reads the raw
    // string instead of losing the only diagnostic there is.
    m.listOpenBillsScoped.mockRejectedValueOnce('the query store is unavailable');
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    // The raw string still has to be classified: it matches no known swallow
    // word, so the cashier is told the list is unavailable.
    expect(addToast).toHaveBeenCalledTimes(1);
    expect(String(lastToast().message)).toContain('pos-toast-open-bills-failed');
  });

  it('refreshes the list when another terminal touches a tab', async () => {
    mount();
    await act(async () => {});
    expect(m.listOpenBillsScoped).toHaveBeenCalledTimes(1);

    // The Tauri subscription (LAN push) and the DOM event (same-window writers)
    // are two separate wires into the same reload; both must reach it.
    const onTauriTabsChanged = m.listen.mock.calls[0]![1] as () => void;
    act(() => onTauriTabsChanged());
    await act(async () => {});
    expect(m.listOpenBillsScoped).toHaveBeenCalledTimes(2);

    act(() => {
      window.dispatchEvent(new CustomEvent('kasirmu:tabs:changed'));
    });
    await act(async () => {});
    expect(m.listOpenBillsScoped).toHaveBeenCalledTimes(3);
  });

  it('toasts for a typed refusal that has no message field', async () => {
    const { result } = mount();
    // insufficientStorage is the one AppError member with no `message` key at
    // all, so the discriminant is the only thing the catch can classify on.
    m.listOpenBillsScoped.mockRejectedValueOnce({
      kind: 'insufficientStorage',
      requiredMb: 50,
      availableMb: 3,
    });
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    expect(addToast).toHaveBeenCalledTimes(1);
    expect(String(lastToast().message)).toContain('pos-toast-open-bills-failed');
  });

  it('toasts even when the rejection carries no message at all', async () => {
    const { result } = mount();
    m.listOpenBillsScoped.mockRejectedValueOnce(null);
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    // Degenerate but real: a null rejection has no message to classify, and an
    // empty diagnostic must not be mistaken for a swallowed permission refusal.
    expect(addToast).toHaveBeenCalledTimes(1);
    expect(String(lastToast().message)).toContain('pos-toast-open-bills-failed');
  });

  it('surfaces any other load failure once', async () => {
    const { result } = mount();
    m.listOpenBillsScoped.mockRejectedValueOnce(new Error('disk is full'));
    act(() => result.current.loadOpenBills());
    await act(async () => {});

    expect(addToast).toHaveBeenCalledTimes(1);
    expect(lastToast()).toMatchObject({ type: 'error' });
    expect(String(lastToast().message)).toContain('pos-toast-open-bills-failed');
  });

  it('does not ask for open bills outside a restaurant workspace', async () => {
    m.scope.current = { typeKey: 'retail-pos' };
    mount();
    await act(async () => {});

    expect(m.listOpenBillsScoped).not.toHaveBeenCalled();
  });
});

describe('usePosHeldCarts — resuming a tab', () => {
  it('restores a tab that predates the lines payload', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({
        discountPercent: 12,
        discountLabel: 'Promo',
        tableNumber: '7',
        guestCount: '3',
        orderType: 'dine_in',
        serviceChargeEnabled: false,
        tipPercent: 10,
        customerName: 'Siti',
      }),
    );
    const { result } = mount();
    let resumed: boolean | undefined;
    await act(async () => {
      resumed = await result.current.handleResumeOpenBill('held-1');
    });

    expect(resumed).toBe(true);
    // No lines array: the cart is left as it is rather than emptied, which is
    // what an old tab (held before the field existed) looks like.
    expect(setLines).not.toHaveBeenCalled();
    expect(setDiscount).toHaveBeenCalledWith(12, 'Promo');
    expect(setTableNumber).toHaveBeenCalledWith('7');
    expect(setGuestCount).toHaveBeenCalledWith('3');
    expect(setOrderType).toHaveBeenCalledWith('dine_in');
    // The percent is absent, so the enabled flag alone decides the charge.
    expect(setServiceCharge).toHaveBeenCalledWith(false, 0);
    expect(setTipPercent).toHaveBeenCalledWith(10);
    expect(setCustomerName).toHaveBeenCalledWith('Siti');
    expect(result.current.activeOpenBillId).toBe('held-1');
  });

  it('sanitises a malformed line instead of poisoning the subtotal', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({
        discountPercent: 5,
        lines: [
          { sku: 'SKU-A', qty: 'two', unit_price: 42 },
          { sku: 'SKU-B', qty: 2.6, unit_price: { minor_units: 'nope', currency: '' } },
        ],
      }),
    );
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    expect(setLines).toHaveBeenCalledTimes(1);
    const lines = setLines.mock.calls[0]![0] as CartLine[];
    expect(lines).toHaveLength(2);
    // A non-object price carries no money at all: 0 minor units in the fallback
    // currency, never NaN (the subtotal sums these with no guard of its own).
    expect(lines[0]!.qty).toBe(1);
    // Asserted field by field: the repo-wide zero-money walker (round 73) fails any
    // literal that pins a currency code onto a zero, and it is right — the point
    // here is that the HOOK built the zero and chose the fallback, not that the
    // test did.
    expect(lines[0]!.unit_price.minor_units).toBe(0);
    expect(lines[0]!.unit_price.currency).toBe('IDR');
    // A fractional quantity is rounded and a bad amount/currency falls back.
    expect(lines[1]!.qty).toBe(3);
    expect(lines[1]!.unit_price.minor_units).toBe(0);
    expect(lines[1]!.unit_price.currency).toBe('');
    // A percent with no label still restores as a labelled discount row.
    expect(setDiscount).toHaveBeenCalledWith(5, '');
  });

  it('returns false for a tab that is no longer on disk', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(null);
    const { result } = mount();
    let resumed: boolean | undefined;
    await act(async () => {
      resumed = await result.current.handleResumeOpenBill('held-1');
    });

    // Deleted by another terminal between the list render and the tap.
    expect(resumed).toBe(false);
    expect(setLines).not.toHaveBeenCalled();
    expect(result.current.activeOpenBillId).toBeNull();
  });

  it('leaves the customer field alone when the row carries only a table', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({ lines: [line()] }, { customer_name: 'Table 5' }),
    );
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    // 'Table 5' is a table label, not a name: extracting it would rename the
    // customer to the furniture.
    expect(setCustomerName).not.toHaveBeenCalled();
  });

  it('restores coursing and modifiers on a resume', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({
        lines: [
          {
            sku: 'SKU-C',
            name: 'Nasi Goreng',
            qty: 2,
            unit_price: { minor_units: 25000, currency: 'IDR' },
            courseId: 'main',
            coursingStatus: 'ready',
            modifiers: [{ id: 'mod-1', name: 'Extra egg', price_minor: 5000 }],
            note: 'less salt',
            dispatchedQty: 1,
          },
        ],
      }),
    );
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    const restored = (setLines.mock.calls[0]![0] as CartLine[])[0] as unknown as Record<string, unknown>;
    expect(restored['courseId']).toBe('main');
    expect(restored['coursingStatus']).toBe('ready');
    expect(restored['modifiers']).toEqual([{ id: 'mod-1', name: 'Extra egg', price_minor: 5000 }]);
    expect(restored['note']).toBe('less salt');
    expect(restored['dispatchedQty']).toBe(1);
  });

  it('drops a legacy party size read back onto a takeaway', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({ guestCount: '3', orderType: 'takeaway', lines: [line()] }),
    );
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    // Written before the dine-in-only gate existed: the payload's OWN order type
    // is what decides, because the current state is about to be overwritten.
    expect(setGuestCount).not.toHaveBeenCalled();
    expect(setOrderType).toHaveBeenCalledWith('takeaway');

    // The first resume claimed a tab; release it so the second one is not read
    // as "resume a SECOND tab over the cart of the first" (which refuses).
    act(() => result.current.setActiveOpenBillId(null));
    setOrderType.mockClear();
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({ guestCount: '4', orderType: 'dine-in', lines: [line()] }),
    );
    await act(async () => {
      await result.current.handleResumeOpenBill('held-2');
    });
    // An unrecognised order type is refused rather than forced into the union.
    expect(setOrderType).not.toHaveBeenCalled();
  });

  it('warns instead of stealing a lease another terminal holds', async () => {
    m.getConflict.mockReturnValue({ terminalName: 'Bar 2' });
    m.getHeldCartScoped.mockResolvedValueOnce(heldFull({ lines: [line()] }));
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    // The tab still opens — the operator can read it — but the claim is skipped
    // so the conflict banner can render for THIS terminal.
    expect(m.claimLease).not.toHaveBeenCalled();
    expect(lastToast()).toMatchObject({ type: 'warning' });
    expect(String(lastToast().message)).toContain('Bar 2');
    expect(String(lastToast().message)).toContain('pos-toast-tab-held-by-other');
  });

  it('names a nameless holder as another terminal', async () => {
    m.getConflict.mockReturnValue({ terminalName: undefined });
    m.getHeldCartScoped.mockResolvedValueOnce(heldFull({ lines: [line()] }));
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    expect(String(lastToast().message)).toContain('another terminal');
  });

  it('restores the deduction location the tab was parked with', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({ lines: [line()] }, { deduction_location_id: 'loc-9' }),
    );
    const ref = { current: null as string | null };
    const { result } = mount({ deductionLocationIdRef: ref });
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    expect(ref.current).toBe('loc-9');
    expect(onRestoreDeductionLocation).toHaveBeenCalledWith('loc-9');
  });

  it('recovers the customer name from a tab written before the field existed', async () => {
    m.getHeldCartScoped.mockResolvedValueOnce(
      heldFull({ lines: [line()] }, { customer_name: 'Table 5 (Budi)' }),
    );
    const { result } = mount();
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    // The payload predates cart_data.customerName, so the doubled table label in
    // the row is the only place the name survives.
    expect(setCustomerName).toHaveBeenCalledWith('Budi');
  });

  it('clears a stale deduction location when the tab carries none', async () => {
    const ref = { current: 'loc-stale' as string | null };
    const { result } = mount({ deductionLocationIdRef: ref });
    m.getHeldCartScoped.mockResolvedValueOnce(heldFull({ lines: [line()] }));
    await act(async () => {
      await result.current.handleResumeOpenBill('held-1');
    });

    // SET-OR-CLEAR: resuming a tab held before deductions existed must not leave
    // the previous tab's stock location armed for the next sale.
    expect(ref.current).toBeNull();
    expect(onRestoreDeductionLocation).not.toHaveBeenCalled();
  });

  it('refuses a resume that would replace a different tab in silence', async () => {
    const { result } = mount();
    act(() => result.current.setActiveOpenBillId('held-OTHER'));
    let resumed: boolean | undefined;
    await act(async () => {
      resumed = await result.current.handleResumeOpenBill('held-1');
    });

    expect(resumed).toBe(false);
    expect(m.getHeldCartScoped).not.toHaveBeenCalled();
    expect(String(lastToast().message)).toContain('pos-toast-resume-cart-not-empty');
    expect(setLines).not.toHaveBeenCalled();
  });

  it('reports a refused read and keeps the cart', async () => {
    m.getHeldCartScoped.mockRejectedValueOnce(new Error('connection lost'));
    const { result } = mount();
    let resumed: boolean | undefined;
    await act(async () => {
      resumed = await result.current.handleResumeOpenBill('held-1');
    });

    expect(resumed).toBe(false);
    expect(setLines).not.toHaveBeenCalled();
    expect(String(lastToast().message)).toContain('pos-toast-bill-resume-failed');
  });
});

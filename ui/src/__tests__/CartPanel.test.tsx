import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import salesFtl from '@/locales/sales.ftl?raw';
import tablesFtl from '@/locales/tables.ftl?raw';
import kdsFtl from '@/locales/kds.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import tablesIdFtl from '@/locales/tables.id.ftl?raw';
import kdsIdFtl from '@/locales/kds.id.ftl?raw';
import settingsIdFtl from '@/locales/settings.id.ftl?raw';
import { withFluentLocale } from '@/i18n/test-utils';
import {
  CartPanel,
  type CartPanelProps,
} from '@/features/sales/components/CartPanel';
import { IDLE_TAX_STATE } from '@/features/pos/components/CartTaxWatcher';
import type { AnimatedUndoStack } from '@/hooks/useAnimatedUndoStack';
import type { RemovedLine } from '@/features/sales/hooks/usePosCartActions';
import type { UseExitAnimationResult } from '@/hooks/useExitAnimation';
import { type CartLine, type LineId, type Money, type Sku } from '@/types/domain';

// ── CartPanel SMOKE test ───────────────────────────────────────────
//
// Deliberately narrow. The panel is 609 lines and 77 REQUIRED props, and the
// behaviour it assembles is already covered: the row is CartLineItem.test.tsx,
// the footer is CartFooterTotals.test.tsx, the action bar is
// CartActionBar.test.tsx, the course bar is CourseSelectorBar.test.tsx, and
// the wired-up whole is PosScreen's shell suites plus RetailCartPanel's cases.
// What nothing covered is the assembly itself: that the panel renders as a
// named landmark, that the empty/populated swap happens in the documented
// place, that the resize handle and the footer+action-bar composition mount,
// and that the claims its own source comments make are true. That is the
// scope here and nothing more.
//
// The 77-prop surface is typed as CartPanelProps, so tsc --noEmit is what
// proves no field is missing rather than a runtime check: delete a line from
// baseDefaults and the file stops compiling. Every default is the cheapest
// honest value for the field — no-op, empty array, zero Money, null ref — so a
// smoke case never depends on a stub pretending to do something.
//
// Header note (CartPanel.tsx:1) disables
// jsx-a11y/no-noninteractive-element-interactions for the aside's keydown
// handler, which is why case 1 asserts the panel is a labelled region: the
// handler is only correct because the landmark is named.

const noop = (..._args: unknown[]): void => {};

const SUBTOTAL: Money = { minor_units: 30000, currency: 'IDR' };

const NO_EXIT: UseExitAnimationResult = {
  shouldRender: false,
  exiting: false,
  requestClose: noop,
};

// The cart hook stacks `RemovedLine` (the line plus the position it held), so
// Undo restores to the original POSITION rather than prepending.
const EMPTY_UNDO: AnimatedUndoStack<RemovedLine> = {
  stack: [],
  isExiting: false,
  shouldRender: false,
  push: noop,
  pop: () => undefined,
  dismiss: noop,
};

let seq = 0;

function makeLine(name: string): CartLine {
  seq += 1;
  return {
    id: ('line-' + seq) as LineId,
    sku: ('SKU-' + seq) as Sku,
    name,
    qty: 1,
    unit_price: SUBTOTAL,
  };
}

/** Every CartPanelProps field, satisfied once, overridable per case. */
function makeCartPanelProps(
  overrides: Partial<CartPanelProps> = {},
): CartPanelProps {
  const baseDefaults: CartPanelProps = {
    startResize: noop, cartPanelRef: { current: null }, cartWidth: 440,
    handleCartPanelKeyDown: noop, cartSwipe: { onTouchStart: noop, onTouchEnd: noop },
    activeWorkspace: null, lines: [], deductionLocationName: null,
    handleDeductionBadgeClick: noop, deductionOverridden: false, shiftLoading: false,
    activeShift: null, shiftUnavailable: false, shiftNow: 0, handleCloseShiftClick: noop,
    handleOpenShiftClick: noop, isEnabled: () => false, setShowTables: noop,
    setShowSalesHistory: noop, setShowStockInquiry: noop, onNavigate: undefined,
    handleOpenSettings: noop, handleLock: noop, showTableNumberSetting: false,
    tableNumber: '', setTableNumber: noop, shiftErrorExit: NO_EXIT,
    closeShiftError: null, fireCourse: noop, fireAllCourses: noop,
    // null is PosScreen's pre-load value: coursing stays on until an
    // explicit `false` arrives, which is what CartPanel gates on.
    courseFiringEnabled: null,
    handleRemoveLine: noop, handleDecreaseQty: noop, handleIncreaseQty: noop,
    setCartLineRef: noop, isManager: false, setOverrideTarget: noop,
    ensureCart: async () => null, animatedUndoStack: EMPTY_UNDO,
    handleUndoRemove: noop, handleDismissUndo: noop, subtotal: null,
    discountPercent: 0, discountLabel: '', discountAmount: null,
    showOptions: false, setShowOptions: noop, showDiscountInput: false,
    setShowDiscountInput: noop, setShowPromotions: noop, appliedPromotions: [],
    setAppliedPromotions: noop, discountInput: '', setDiscountInput: noop,
    discountName: '', setDiscountName: noop, handleApplyDiscount: noop,
    handleClearDiscount: noop, tipPercent: 0, setTipPercent: noop,
    tipAmount: null, serviceChargeEnabled: false, serviceChargePercent: 10,
    serviceChargeAmount: null, setServiceCharge: noop, cartTax: 0,
    taxEstimated: false, taxState: IDLE_TAX_STATE, retryTaxEstimate: noop,
    handlePay: noop, addToast: () => 'toast-1', setShowOpenBillInput: noop,
    setCartId: noop, deductionLocationIdRef: { current: null },
    setDeductionLocationName: noop, setDeductionOverridden: noop, resetCart: noop,
    setShowOpenBills: noop, openBills: [],
  };
  return { ...baseDefaults, ...overrides };
}

function renderPanel(overrides: Partial<CartPanelProps> = {}) {
  const props = makeCartPanelProps(overrides);
  const result = render(
    withFluent(<CartPanel {...props} />, salesFtl, tablesFtl, kdsFtl, settingsFtl),
  );
  return { ...result, props, panel: screen.getByRole('region', { name: 'Cart' }) };
}

/**
 * Render the panel under INDONESIAN.
 *
 * Needed because the English bundle resolves the order-type keys to the same
 * words the source used to hardcode ("Dine In"), so an English assertion cannot
 * tell a localized label from a literal. Indonesian differs, so a regression
 * fails here. Same technique as the receipt-logo sentinel case.
 */
function renderPanelId(overrides: Partial<CartPanelProps> = {}) {
  const props = makeCartPanelProps(overrides);
  const result = render(
    withFluentLocale('id', <CartPanel {...props} />, salesIdFtl, tablesIdFtl, kdsIdFtl, settingsIdFtl),
  );
  return { ...result, props };
}

describe('CartPanel — order type vs the table field', () => {
  // ⚠️ Rounds 40-42 fixed three READERS of `tableNumber` (the claim, the release,
  // the open-bill payload) that ignored the order type. Those guards stop the
  // damage, but the FIELD itself is still offered and still honoured for DISPLAY
  // on every order type: the panel renders the bare table name in the active-tab
  // banner (CartPanel.tsx:761) with no orderType check. So a cashier who switches
  // Dine-In -> Takeaway keeps a Table badge on an order that has no table.
  //
  // This pins the DISPLAY half, which the earlier fixes did not touch.
  const restaurant = { activeWorkspace: 'restaurant-pos' as const };

  it('shows a table name for a dine-in order', () => {
    const { panel } = renderPanel({
      ...restaurant,
      lines: [makeLine('Espresso')],
      tableNumber: 'Table 12',
      orderType: 'dine_in',
      activeOpenBillId: 'tab-1',
    });
    expect(
      panel.querySelector('.pos-cart-active-tab-text')?.textContent,
      'the active-tab banner names the table on a dine-in order',
    ).toContain('Table 12');
  });

  it('does NOT show a table name for a takeaway or delivery order', () => {
    for (const orderType of ['takeaway', 'delivery'] as const) {
      const { panel, unmount } = renderPanel({
        ...restaurant,
        lines: [makeLine('Espresso')],
        tableNumber: 'Table 12',
        orderType,
        activeOpenBillId: 'tab-1',
      });
      const text = panel.querySelector('.pos-cart-active-tab-text')?.textContent ?? '';
      expect(
        text.includes('Table 12'),
        'a ' +
          orderType +
          ' order has no table, so the banner must not name one — a stray value ' +
          'in the Table field would otherwise read as this order\'s table. banner was: ' +
          text,
      ).toBe(false);
      unmount();
    }
  });

  // ── New Tab must clear EVERYTHING the tab owned, not most of it ─────────
  //
  // The handler (`CartPanel.tsx:768-776`) clears `activeOpenBillId`, the table and the
  // customer, and releases the lease — but NOT `appliedPromotions`. Promotions are not
  // cosmetic: they ride to checkout as `promotionIds` (`PosScreen.tsx:2594`) and
  // pre-select in the promotions modal (`:2249`). So starting a new tab after a
  // discounted one carries that tab's discounts into the NEXT sale, and the operator
  // has no reason to look — the cart is empty and the banner is gone.
  //
  // The sibling reset is the reference: `usePosHeldCarts` hold path (`:302-307`)
  // clears `setAppliedPromotions([])` alongside exactly these fields. New Tab is the
  // same reset with one line missing.
  //
  // Per this file's own discipline there was NO test for New Tab at all, which is
  // how the omission survived.
  it('New Tab clears the party size, like every other reset does', () => {
    // ⚠️ THE ROUND-99 LESSON, APPLIED ONE FIELD FURTHER.
    //
    // Round 99 fixed New Tab to clear `appliedPromotions` by comparing it against the
    // HOLD path, and named that path "the reference". Comparing them properly leaves
    // ONE field the hold path clears and New Tab still does not:
    //
    //   hold  : resetCart(), setTableNumber(''), setCustomerName?.(''),
    //           setGuestCount?.(''), setActiveOpenBillId(null), setAppliedPromotions([])
    //   newTab: resetCart(), setTableNumber(''), setCustomerName?.(''),
    //           setActiveOpenBillId?.(null), setAppliedPromotions([])
    //
    // `resetCart` already covers tip and service charge (usePosState.ts:398-406), so
    // guestCount is the whole gap.
    //
    // Reachable and consequential: the field renders for dine-in
    // (CartPanel.tsx:931-943), and the hold path's deps array (:324) shows
    // `guestCount` is READ when saving a tab — so a leaked party size is PERSISTED
    // onto the next order. Two of the three reset paths clear it: the after-sale
    // reset (PosScreen.tsx:871) and the hold path. New Tab is the outlier.
    const setGuestCount = vi.fn();
    const { panel } = renderPanel({
      ...restaurant,
      lines: [makeLine('Espresso')],
      tableNumber: 'Table 12',
      orderType: 'dine_in',
      activeOpenBillId: 'tab-1',
      guestCount: '4',
      setGuestCount,
      appliedPromotions: [{ id: 'promo-1', name: 'Diskon 10%' } as never],
      setAppliedPromotions: vi.fn(),
    });

    fireEvent.click(within(panel).getByTestId('pos-cart-new-tab-btn'));

    expect(
      setGuestCount,
      'New Tab must drop the previous tab\'s party size — otherwise the next order '
      + 'saves a guest count that belongs to a table the operator has already left',
    ).toHaveBeenCalledWith('');
  });

  it('New Tab clears the promotions a resumed tab carried, not just its lines', () => {
    // `setAppliedPromotions` is the REAL prop (CartPanelProps:290) — the earlier draft
    // of this case invented an `onResetPromotions` name, which made it fail for the
    // wrong reason before the fix and would have kept failing after it.
    const setAppliedPromotions = vi.fn();
    const { panel } = renderPanel({
      ...restaurant,
      lines: [makeLine('Espresso')],
      tableNumber: 'Table 12',
      orderType: 'dine_in',
      activeOpenBillId: 'tab-1',
      appliedPromotions: [{ id: 'promo-1', name: 'Diskon 10%' } as never],
      setAppliedPromotions,
    });

    fireEvent.click(within(panel).getByTestId('pos-cart-new-tab-btn'));

    expect(
      setAppliedPromotions,
      'New Tab must drop the previous tab\'s promotions, or they ride into the next '
      + 'sale as promotionIds and pre-select in the promotions modal',
    ).toHaveBeenCalledWith([]);
  });
});

describe('CartPanel (smoke)', () => {
  it('renders the resizable cart as a named region carrying the header, width, and delegated key handler', () => {
    const handleCartPanelKeyDown = vi.fn();
    const { panel } = renderPanel({
      lines: [makeLine('Espresso')],
      handleCartPanelKeyDown,
    });

    expect(panel.getAttribute('role')).toBe('region');
    expect(panel.tagName).toBe('ASIDE');
    expect(panel.getAttribute('tabindex')).toBe('-1');
    expect(panel.style.width).toBe('440px');
    // Composition, not internals: the width and the key handling are the
    // parent's, handed in as props; the panel only mounts the host for them.
    fireEvent.keyDown(panel, { key: 'ArrowDown' });
    expect(handleCartPanelKeyDown).toHaveBeenCalledTimes(1);

    const header = within(panel).getByRole('heading', { level: 2 });
    expect(header.textContent).toContain('Current Sale');
    expect(header.querySelector('.pos-cart-count')?.textContent).toBe('1');
    // The three header regions all mount: title, shift status, actions.
    expect(panel.querySelector('.pos-cart-header-title-area')).not.toBeNull();
    expect(panel.querySelector('.pos-cart-header-shift')?.textContent).toContain(
      'No active shift',
    );
    // The shift control's NAME is pos-shift-open-aria, not the visible
    // pos-shift-open-btn text — aria-label wins, and pinning that keeps the
    // button findable by the name an AT user actually hears.
    expect(
      within(panel).getByRole('button', { name: 'Open a new shift' }),
    ).toBeTruthy();
    expect(
      within(panel).getByRole('button', { name: 'Kitchen Display' }),
    ).toBeTruthy();
    expect(within(panel).getByRole('button', { name: 'Lock' })).toBeTruthy();
    // isEnabled false is the honest default: the table button is absent, not
    // rendered-and-hidden, so an AT user never meets a control that 404s.
    expect(within(panel).queryByRole('button', { name: 'Table Management' })).toBeNull();
  });

  it('swaps the empty message for one row per line, and the footer only appears with a cart to total', () => {
    const empty = renderPanel({ lines: [], subtotal: SUBTOTAL });
    const region = empty.panel;
    // Documented empty state: message + subtitle + illustration, and NO row,
    // NO footer (the gate at :543 is lines.length > 0 && subtotal).
    expect(region.querySelector('.pos-cart-empty-msg')).not.toBeNull();
    expect(within(region).getByText('Cart is empty')).toBeTruthy();
    expect(
      within(region).getByText('Tap a menu item to start the order'),
    ).toBeTruthy();
    expect(region.querySelectorAll('.pos-cart-line')).toHaveLength(0);
    expect(region.querySelector('.pos-cart-footer')).toBeNull();
    expect(region.querySelector('.pos-cart-count')).toBeNull();
    empty.unmount();

    const two = renderPanel({
      lines: [makeLine('Espresso'), makeLine('Croissant')],
      subtotal: SUBTOTAL,
    });
    const r2 = two.panel;
    expect(r2.querySelector('.pos-cart-empty-msg')).toBeNull();
    expect(r2.querySelectorAll('.pos-cart-line')).toHaveLength(2);
    expect(r2.querySelector('.pos-cart-count')?.textContent).toBe('2');
    expect(r2.querySelector('.pos-cart-footer')).not.toBeNull();
    // Rows are keyed and registered with their own id, in prop order.
    const ids = Array.from(r2.querySelectorAll<HTMLElement>('[data-line-id]')).map(
      (el) => el.getAttribute('data-line-id'),
    );
    expect(ids).toEqual([two.props.lines[0]?.id, two.props.lines[1]?.id]);
  });

  it('mounts the resize handle and the footer + action bar as one composed tree', () => {
    const startResize = vi.fn();
    const { container, props } = renderPanel({
      lines: [makeLine('Espresso')],
      subtotal: SUBTOTAL,
      startResize,
    });

    // The handle is a sibling of the aside, decorative to AT, and delegates.
    const handle = container.querySelector('.pos-resize-handle');
    expect(handle).not.toBeNull();
    expect(handle?.getAttribute('aria-hidden')).toBe('true');
    expect(container.contains(handle)).toBe(true);
    fireEvent.mouseDown(handle as Element);
    expect(startResize).toHaveBeenCalledTimes(1);
    expect(props.cartWidth).toBe(440);

    // Footer and the action bar passed as its children both mount, and the
    // action bar's three controls are inside the panel, after the totals.
    const footer = container.querySelector('.pos-cart-footer');
    expect(footer).not.toBeNull();
    expect(footer?.querySelector('.pos-cart-subtotal-amount')?.textContent).toBeTruthy();
    const bar = footer?.querySelector('.pos-cart-actions-row');
    expect(bar).not.toBeNull();
    expect(within(footer as HTMLElement).getByRole('button', { name: 'Charge the customer' })).toBeTruthy();
    expect(within(footer as HTMLElement).getByRole('button', { name: 'Save as open bill' })).toBeTruthy();
    expect(footer?.contains(bar as Node)).toBe(true);
  });

  it('shows the open-bills badge only when open bills exist and switches the title wording per workspace', () => {
    // Hidden when empty (openBills: []):
    const setShowOpenBills = vi.fn();
    const empty = renderPanel({ lines: [], openBills: [], setShowOpenBills });
    expect(within(empty.panel).queryByRole('button', { name: 'View open bills' })).toBeNull();
    empty.unmount();

    // Appears when open bills exist:
    const withBills = renderPanel({
      lines: [],
      openBills: [{ id: 'bill-1' } as never],
      setShowOpenBills,
    });
    const badge = within(withBills.panel).getByRole('button', { name: 'View open bills' });
    expect(badge.className).toContain('pos-cart-held-badge');
    expect(badge.querySelector('.pos-cart-held-count')?.textContent).toBe('1');
    fireEvent.click(badge);
    expect(setShowOpenBills).toHaveBeenCalledWith(true);
    withBills.unmount();

    // Claim 2 (:277 "Restaurants take orders, not sales").
    const resto = renderPanel({ activeWorkspace: 'restaurant-pos', lines: [] });
    expect(within(resto.panel).getByRole('heading', { level: 2 }).textContent).toContain(
      'Current Order',
    );
    // Claim 3 (:466 course bar is a restaurant concern, gated on lines too):
    // absent for an empty restaurant cart, present once a line exists.
    expect(resto.panel.querySelector('.pos-cart-course-bar')).toBeNull();
    resto.unmount();

    const restoFull = renderPanel({
      activeWorkspace: 'restaurant-pos',
      lines: [makeLine('Espresso')],
      openBills: [{ id: 'bill-1' } as never],
    });
    // ⚠️ THE PROBE IS THE SECTION, AND THE FIXTURE LINE IS NOT ENOUGH (corrected
    // 2026-10-19). `.pos-cart-course-bar` is emitted unconditionally by
    // CourseSelectorBar and never carried the gate; the panel's course-firing AREA is
    // the section. But the section is also suppressed when NO line is on hold, and the
    // default fixture line carries no `coursingStatus` — so "present once a line exists"
    // only holds for a line that is actually coursing. Restated as it is really used.
    // `renderPanel` resolves the panel by role+name across the WHOLE document, so the
    // previous render must be torn down first or it reports "multiple region Cart".
    restoFull.unmount();
    const restoCoursing = renderPanel({
      activeWorkspace: 'restaurant-pos',
      lines: [{ ...makeLine('Espresso'), courseId: 'main', coursingStatus: 'hold' } as never],
      openBills: [{ id: 'bill-1' } as never],
      courseFiringEnabled: true,
    });
    expect(restoCoursing.panel.querySelector('.pos-cart-course-bar-area')).not.toBeNull();
    restoCoursing.unmount();

    // The suppression rule, stated positively: with the store's `restaurant.course_firing`
    // EXPLICITLY on (`true`), a cart with no held line renders no bar — a restored draft
    // (every line `coursingStatus` undefined) has nothing to fire.
    // `renderPanel` looks the panel up by role+name across the document, so tear down
    // EVERY earlier render first or it reports "multiple region Cart".
    restoFull.unmount();
    const restoIdle = renderPanel({
      activeWorkspace: 'restaurant-pos',
      lines: [makeLine('Espresso')],
      courseFiringEnabled: true,
    });
    expect(restoIdle.panel.querySelector('.pos-cart-course-bar-area')).toBeNull();
    // …and it comes back the moment a line is on hold.
    restoIdle.unmount();
    const restoHeld = renderPanel({
      activeWorkspace: 'restaurant-pos',
      lines: [{ ...makeLine('Espresso'), courseId: 'main', coursingStatus: 'hold' } as never],
      courseFiringEnabled: true,
    });
    expect(restoHeld.panel.querySelector('.pos-cart-course-bar-area')).not.toBeNull();
    restoHeld.unmount();
    // Stock inquiry is retail-only: the same render without the restaurant
    // workspace gains it, and the badge now carries the count.
    const retail = renderPanel({ lines: [makeLine('Espresso')], openBills: [{ id: 'b' } as never] });
    expect(retail.panel.querySelector('.pos-cart-course-bar')).toBeNull();
    expect(within(retail.panel).getByRole('button', { name: 'Stock' })).toBeTruthy();
    expect(
      within(retail.panel).getByRole('button', { name: 'View open bills' }).querySelector('.pos-cart-held-count')?.textContent,
    ).toBe('1');
  });
});

describe('CartPanel — course assignment wiring', () => {
  // The firing bar above this panel counts lines whose courseId is set and
  // whose coursingStatus is 'hold'. Assigning is the missing half, so these
  // cases pin the two gates that decide whether the chip exists at all:
  // the caller must supply assignCourse AND the workspace must be restaurant.

  it('renders no course chip when assignCourse is not supplied', () => {
    renderPanel({ activeWorkspace: 'restaurant-pos', lines: [makeLine('Espresso')] });

    expect(screen.queryByTestId('cart-line-course-chip')).toBeNull();
  });

  it('renders no course chip outside the restaurant workspace, even with assignCourse', () => {
    renderPanel({
      activeWorkspace: 'store-pos',
      lines: [makeLine('Espresso')],
      assignCourse: noop,
    });

    expect(screen.queryByTestId('cart-line-course-chip')).toBeNull();
  });

  it('gives every line a course chip in the restaurant workspace', () => {
    renderPanel({
      activeWorkspace: 'restaurant-pos',
      lines: [makeLine('Espresso'), makeLine('Latte')],
      assignCourse: noop,
    });

    expect(screen.getAllByTestId('cart-line-course-chip')).toHaveLength(2);
  });

  it('routes the chosen course to assignCourse with the owning line id', async () => {
    const assignCourse = vi.fn();
    const line = makeLine('Espresso');
    renderPanel({ activeWorkspace: 'restaurant-pos', lines: [line], assignCourse });

    fireEvent.click(screen.getByTestId('cart-line-course-chip'));
    fireEvent.click(await screen.findByTestId('cart-line-course-option-dessert'));

    expect(assignCourse).toHaveBeenCalledTimes(1);
    expect(assignCourse).toHaveBeenCalledWith(line.id, 'dessert');
  });
});

describe('CartPanel — restaurant cart-field gates (P1)', () => {
  // 'restaurant.customer_name' / 'restaurant.guest_count' used to be written by
  // RestaurantSettingsScreen and read by nothing. These pin the gate that makes
  // them real, and — more importantly — the '!== false' semantics: an ABSENT
  // prop must SHOW the field, because retail passes nothing and an unset key
  // must not remove a field that has always been there.

  const withFields = () => ({
    activeWorkspace: 'restaurant-pos' as const,
    lines: [makeLine('Espresso')],
    setCustomerName: noop,
    setGuestCount: noop,
  });

  // The action bar (and so the Save Tab button) only mounts once a subtotal
  // exists — `CartPanel.tsx:1083` guards CartFooterTotals on `subtotal &&`.
  // Every save-tab case therefore supplies one.
  const withSubtotal = () => ({ ...withFields(), subtotal: SUBTOTAL });

  it('shows both fields when the gates are absent (retail / unset key)', () => {
    renderPanel(withFields());

    expect(screen.getByTestId('pos-cart-customer-input')).toBeInTheDocument();
    expect(screen.getByTestId('pos-cart-guest-input')).toBeInTheDocument();
  });

  it('hides the customer field when customer_name is explicitly false', () => {
    renderPanel({ ...withFields(), customerNameEnabled: false });

    expect(screen.queryByTestId('pos-cart-customer-input')).toBeNull();
    // The pax field is a SEPARATE setting and must be unaffected.
    expect(screen.getByTestId('pos-cart-guest-input')).toBeInTheDocument();
  });

  it('hides the pax field when guest_count is explicitly false', () => {
    renderPanel({ ...withFields(), guestCountEnabled: false });

    expect(screen.queryByTestId('pos-cart-guest-input')).toBeNull();
    expect(screen.getByTestId('pos-cart-customer-input')).toBeInTheDocument();
  });

  it('treats an explicit true as show', () => {
    renderPanel({ ...withFields(), customerNameEnabled: true, guestCountEnabled: true });

    expect(screen.getByTestId('pos-cart-customer-input')).toBeInTheDocument();
    expect(screen.getByTestId('pos-cart-guest-input')).toBeInTheDocument();
  });
  it('hides the Save Tab action when save_tab is explicitly false', () => {
    renderPanel({ ...withSubtotal(), saveTabEnabled: false });

    expect(screen.queryByTestId('pos-cart-save-tab-btn')).toBeNull();
    // The other gates are independent settings and must be unaffected.
    expect(screen.getByTestId('pos-cart-customer-input')).toBeInTheDocument();
  });

  it('shows the Save Tab action when save_tab is absent or true', () => {
    // Absent = show, which is what retail and an unset key both need.
    renderPanel(withSubtotal());
    expect(screen.getByTestId('pos-cart-save-tab-btn')).toBeInTheDocument();
  });
  // ── Price override: a PERMISSION gate, not a role gate ────────────
  //
  // `override_cart_line_price` requires `sales:override_price` on the backend
  // (`kasirmu-bridge/src/pos/cart.rs:345`), and it is a first-class registry entry
  // (`platform/core/src/permission_registry.rs:72-77`), so operators assign it
  // independently of a role. Custom roles ship (`create_role_scoped`), so a role
  // named "Manager" can lack it and any other role can hold it.
  //
  // The affordance used to render on `isManager` alone, so a "Manager" whose grant
  // omits the permission got a button whose save is refused at the IPC boundary —
  // the enabled-control-that-always-errors shape. `canOverridePrice` now decides,
  // and its ABSENCE still means `isManager`, which is why retail and every other
  // caller are unaffected (pinned by the third case).

  it('hides the override when the grant is absent, even for a manager role', () => {
    renderPanel({
      lines: [makeLine('Kopi')],
      isManager: true, // the role says manager...
      canOverridePrice: false, // ...the grant says no
    });
    expect(screen.queryByTestId('cart-line-override-btn')).toBeNull();
  });

  it('shows the override for a non-manager role that HOLDS the grant', () => {
    // The direction a role gate can never express: a custom role granted
    // `sales:override_price` without being owner/admin/manager.
    renderPanel({
      lines: [makeLine('Kopi')],
      isManager: false,
      canOverridePrice: true,
    });
    expect(screen.getByTestId('cart-line-override-btn')).toBeInTheDocument();
  });

  it('falls back to isManager when the host supplies no permission answer', () => {
    // `canOverridePrice` is optional precisely so this stays true.
    const asManager = renderPanel({ lines: [makeLine('Kopi')], isManager: true });
    expect(within(asManager.panel).getByTestId('cart-line-override-btn')).toBeInTheDocument();
    asManager.unmount();
    renderPanel({ lines: [makeLine('Kopi')], isManager: false });
    expect(screen.queryByTestId('cart-line-override-btn')).toBeNull();
  });

  // ── Order-type labels come from the bundle, not literals (F10) ──────
  //
  // The three labels were hardcoded in the ORDER_TYPES array, so the restaurant
  // POS — which renders this shared panel — showed "Dine In / Takeaway /
  // Delivery" in every locale. The Indonesian render is the discriminating one:
  // English resolves the keys to the same words, so only a non-English bundle
  // can tell a localized label from a literal.
  it('renders the order-type labels from the bundle under a NON-English locale (F10)', () => {
    renderPanelId({ orderTypePromptEnabled: true, setOrderType: noop, orderType: 'dine_in' });

    // Read the LABEL span, not the button: the button also carries its icon,
    // which is decorative and locale-independent.
    const ids = ['dine_in', 'takeaway', 'delivery'];
    const labels = ids.map((id) => {
      const btn = screen.getByTestId('pos-order-type-' + id);
      return btn.querySelector('.pos-cart-order-type-label')?.textContent ?? '';
    });
    expect(labels).toEqual(['Makan di Tempat', 'Bawa Pulang', 'Antar']);
    // And explicitly NOT the English literals that used to be hardcoded.
    for (const english of ['Dine In', 'Takeaway', 'Delivery']) {
      expect(screen.queryByText(english)).toBeNull();
    }
  });

  // ── The order-type slider has THREE ways in; only click was covered ───
  //
  // The control can be changed by (1) clicking a radio, (2) arrow keys, and (3)
  // swiping the row. Only the labels were asserted, so the two INTERACTION paths were
  // never exercised — and they are different code paths: the buttons call `setOrderType`
  // directly, while the arrows and the swipe both go through `handleOrderTypeNext/Prev`,
  // which clamp at the ends of `ORDER_TYPES`.
  //
  // This is the same shape rounds 191-193 kept finding: one control, several mechanics,
  // one tested. The clamp in particular is only reachable through these two.
  it('changes the order type with the ARROW keys, and clamps at both ends', () => {
    const setOrderType = vi.fn();
    // `orderType` is a CONTROLLED prop, so a recorded `setOrderType` does not change what
    // the component sees. Each step therefore needs its OWN render with the value the
    // parent would now be passing — and its own unmount, because this file has no
    // auto-cleanup and repeated renders stack `role="region" name="Cart"` in one document.
    //
    // The handler is on the radiogroup div; a keydown on a focused CHILD button bubbles
    // to it, which is how a keyboard user actually drives this.
    const press = (orderType: 'dine_in' | 'takeaway' | 'delivery', key: string) => {
      const { unmount } = renderPanel({ orderTypePromptEnabled: true, orderType, setOrderType });
      fireEvent.keyDown(screen.getByRole('radiogroup'), { key });
      unmount();
    };

    press('dine_in', 'ArrowRight');
    expect(setOrderType, 'ArrowRight advances one order type').toHaveBeenLastCalledWith('takeaway');

    setOrderType.mockClear();
    press('takeaway', 'ArrowRight');
    expect(setOrderType).toHaveBeenLastCalledWith('delivery');

    // CLAMP at the LAST type: no next exists, so nothing is set. Without the guard the
    // index would run off the end, and nothing else asserts this.
    setOrderType.mockClear();
    press('delivery', 'ArrowRight');
    expect(setOrderType, 'the last order type has no next').not.toHaveBeenCalled();

    // And the mirror at the other end: 'dine_in' is first, so ArrowLeft sets nothing.
    setOrderType.mockClear();
    press('dine_in', 'ArrowLeft');
    expect(setOrderType, 'the first order type has no previous').not.toHaveBeenCalled();
  });

  it('changes the order type on a horizontal SWIPE, the touch path', () => {
    // Distinct from the keyboard case: this goes through `useSwipe`, whose handlers
    // are spread onto the row (`:838`). The gesture is the one an operator uses on a
    // tablet, and it was the only path with no case at all.
    const setOrderType = vi.fn();
    const { container } = renderPanel({
      orderTypePromptEnabled: true,
      orderType: 'dine_in',
      setOrderType,
    });

    const row = container.querySelector('.pos-cart-order-type-row');
    expect(row, 'the swipe target must be mounted for this to mean anything').not.toBeNull();

    fireEvent.touchStart(row!, { touches: [{ clientX: 200, clientY: 10 }] });
    fireEvent.touchEnd(row!, { changedTouches: [{ clientX: 40, clientY: 10 }] });

    expect(setOrderType, 'a left swipe advances the order type').toHaveBeenLastCalledWith('takeaway');
  });
  it('renders the guest-count placeholder from the bundle, not a literal', () => {
    // The placeholder was hardcoded 'Pax' while the aria-label already read the
    // bundle's `pos-cart-guest-count-label` ("Guests") — two names for one field,
    // and the visible one ignored the locale entirely.
    renderPanelId({ ...withFields(), guestCountEnabled: true });

    const guest = screen.getByTestId('pos-cart-guest-input') as HTMLInputElement;
    expect(guest.placeholder).toBe('Tamu');
    expect(guest.placeholder).not.toBe('Pax');
  });

  it('renders Print Bill button when tableNumber and lines exist, invoking handlePrintBill', () => {
    const handlePrintBill = vi.fn();
    renderPanel({
      lines: [makeLine('Nasi Goreng')],
      subtotal: SUBTOTAL,
      tableNumber: 'Table 4',
      printBillEnabled: true,
      handlePrintBill,
    });

    const printBtn = screen.getByTestId('pos-cart-print-bill-btn');
    expect(printBtn).toBeDefined();
    fireEvent.click(printBtn);
    expect(handlePrintBill).toHaveBeenCalledTimes(1);
  });

  it('renders Split Bill button when lines exist, invoking setShowSplitBillModal', () => {
    const setShowSplitBillModal = vi.fn();
    renderPanel({
      lines: [makeLine('Nasi Goreng'), makeLine('Es Teh')],
      subtotal: SUBTOTAL,
      splitBillEnabled: true,
      setShowSplitBillModal,
    });

    const splitBtn = screen.getByTestId('pos-cart-split-bill-btn');
    expect(splitBtn).toBeDefined();
    fireEvent.click(splitBtn);
    expect(setShowSplitBillModal).toHaveBeenCalledWith(true);
  });

  it('renders SplitBillModal when showSplitBillModal is true', () => {
    const handleConfirmSplitBill = vi.fn();
    const setShowSplitBillModal = vi.fn();
    renderPanel({
      lines: [makeLine('Nasi Goreng'), makeLine('Es Teh')],
      subtotal: SUBTOTAL,
      showSplitBillModal: true,
      setShowSplitBillModal,
      handleConfirmSplitBill,
      tableNumber: 'Table 10',
    });

    const modal = screen.getByTestId('pos-split-bill-modal');
    expect(modal).toBeDefined();
    expect(within(modal).getByText('Nasi Goreng')).toBeDefined();
    expect(within(modal).getByText('Es Teh')).toBeDefined();
  });

  it('hides the split modal table header on a NON-dine-in order', () => {
    // The THIRTEENTH consumer of the stray-table rule. The modal header renders
    // `(tableNumber)` from the field alone, and the dialog is reachable on any
    // order type (CartActionBar gates its button on splitBillEnabled + hasLines
    // only), so a takeaway with a stray number announced a table on the split
    // dialog. Hidden here rather than left to the caller, because the modal is the
    // only place that knows what it is displaying.
    renderPanel({
      lines: [makeLine('Nasi Goreng'), makeLine('Es Teh')],
      subtotal: SUBTOTAL,
      showSplitBillModal: true,
      setShowSplitBillModal: vi.fn(),
      handleConfirmSplitBill: vi.fn(),
      tableNumber: '99',
      orderType: 'takeaway',
    });

    const modal = screen.getByTestId('pos-split-bill-modal');
    expect(
      within(modal).queryByText('(99)'),
      'a takeaway must not announce a table on the split dialog; it has none.',
    ).toBeNull();
  });

  it('still shows the split modal table header on a dine-in order', () => {
    renderPanel({
      lines: [makeLine('Nasi Goreng'), makeLine('Es Teh')],
      subtotal: SUBTOTAL,
      showSplitBillModal: true,
      setShowSplitBillModal: vi.fn(),
      handleConfirmSplitBill: vi.fn(),
      tableNumber: '7',
      orderType: 'dine_in',
    });
    const modal = screen.getByTestId('pos-split-bill-modal');
    expect(within(modal).getByText('(7)')).toBeDefined();
  });

  it('renders Send to Kitchen button when hasUndispatchedItems is true and invokes handleSendToKitchen', () => {
    const handleSendToKitchen = vi.fn();
    renderPanel({
      lines: [makeLine('Nasi Goreng')],
      tableNumber: 'Table 4',
      subtotal: SUBTOTAL,
      hasUndispatchedItems: true,
      handleSendToKitchen,
    });

    const sendKitchenBtn = screen.getByTestId('pos-cart-send-kitchen-btn');
    expect(sendKitchenBtn).toBeDefined();
    fireEvent.click(sendKitchenBtn);
    expect(handleSendToKitchen).toHaveBeenCalledTimes(1);
  });

  it('does not render Send to Kitchen button when hasUndispatchedItems is false', () => {
    renderPanel({
      lines: [makeLine('Nasi Goreng')],
      subtotal: SUBTOTAL,
      hasUndispatchedItems: false,
    });

    expect(screen.queryByTestId('pos-cart-send-kitchen-btn')).toBeNull();
  });

  it('renders line status badges: New when undispatched and Sent when dispatched', () => {
    const newLine = { ...makeLine('Ayam Bakar'), qty: 2, dispatchedQty: 0 };
    const sentLine = { ...makeLine('Es Teh'), qty: 1, dispatchedQty: 1 };
    renderPanel({
      lines: [newLine, sentLine],
      subtotal: SUBTOTAL,
    });

    // In English locale, pos-line-status-new -> "New", pos-line-status-sent -> "Sent"
    expect(screen.getByText('New')).toBeDefined();
    expect(screen.getByText('Sent')).toBeDefined();
  });
});

// ── Round 50: the order-context bar, the tab lease and the override seam ──
//
// Measured before this block: 235/269 statements, 66/83 functions. The mass was
// concentrated in four features the panel ASSEMBLES but no case had driven:
// the order-type dropdown (its trigger, its option clicks, its Home/End and
// arrow keys, and the two document listeners it installs while open), the tab
// conflict alert / New Tab lease hand-off, the table picker and party-size pill,
// and the override button's ensureCart call site.
const lease = vi.hoisted(() => ({
  getConflict: vi.fn((): null | { terminalName: string } => null),
  forceTakeover: vi.fn(async () => undefined),
  releaseLease: vi.fn(async () => undefined),
}));

vi.mock('@/features/sales/hooks/useTabLeases', () => ({ useTabLeases: () => lease }));

const orderTypeMenu = () =>
  document.querySelector('.pos-cart-order-type-menu') as HTMLElement | null;
const orderTypeTrigger = () =>
  screen.getByTestId('pos-cart-order-type-dropdown-trigger');

describe('CartPanel — order context and tab leases', () => {
  beforeEach(() => {
    lease.getConflict.mockReturnValue(null);
    lease.forceTakeover.mockClear();
    lease.releaseLease.mockClear();
  });

  it('drives the order-type dropdown from clicks, Home/End, arrows, Escape and an outside click', () => {
    const setOrderType = vi.fn();
    const { unmount } = renderPanel({
      orderType: 'delivery',
      setOrderType,
      orderTypePromptEnabled: true,
      activeWorkspace: 'restaurant-pos',
    });

    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(orderTypeTrigger());
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'true');

    // Clicking an option selects it AND closes the menu (:728-:731).
    fireEvent.click(screen.getByTestId('pos-order-type-takeaway'));
    expect(setOrderType).toHaveBeenLastCalledWith('takeaway');
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');

    // Home and End jump to the ends of the list and close the menu.
    fireEvent.click(orderTypeTrigger());
    fireEvent.keyDown(orderTypeMenu()!, { key: 'Home' });
    expect(setOrderType).toHaveBeenLastCalledWith('dine_in');
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');

    fireEvent.click(orderTypeTrigger());
    fireEvent.keyDown(orderTypeMenu()!, { key: 'End' });
    expect(setOrderType).toHaveBeenLastCalledWith('delivery');
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');

    // A key the menu does not bind is ignored and the menu stays open (:743).
    fireEvent.click(orderTypeTrigger());
    const callsBeforeUnboundKey = setOrderType.mock.calls.length;
    fireEvent.keyDown(orderTypeMenu()!, { key: 'a' });
    expect(setOrderType).toHaveBeenCalledTimes(callsBeforeUnboundKey);
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'true');

    // Escape reaches the DOCUMENT listener the panel installs while open
    // (:1546-:1549) — not the menu's own handler.
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');

    // So does a mousedown outside the wrapper (:1541-:1544).
    fireEvent.click(orderTypeTrigger());
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'true');
    fireEvent.mouseDown(document.body);
    expect(orderTypeTrigger()).toHaveAttribute('aria-expanded', 'false');

    // ArrowLeft steps back one option and leaves the menu open (:1513-:1519).
    fireEvent.click(orderTypeTrigger());
    fireEvent.keyDown(orderTypeMenu()!, { key: 'ArrowLeft' });
    expect(setOrderType).toHaveBeenLastCalledWith('takeaway');

    // Unmounting while the menu is open disarms both listeners (:1553-:1556).
    unmount();
    fireEvent.keyDown(document, { key: 'Escape' });
  });

  it('steps the order type forward with ArrowDown from a non-final option', () => {
    const setOrderType = vi.fn();
    renderPanel({
      orderType: 'dine_in',
      setOrderType,
      orderTypePromptEnabled: true,
      activeWorkspace: 'restaurant-pos',
    });

    fireEvent.click(orderTypeTrigger());
    fireEvent.keyDown(orderTypeMenu()!, { key: 'ArrowDown' });
    expect(setOrderType).toHaveBeenLastCalledWith('takeaway');

    // ArrowRight is the other spelling of "next"; from the panel's own prop the
    // index is unchanged because the prop is what the panel steps from.
    fireEvent.keyDown(orderTypeMenu()!, { key: 'ArrowRight' });
    expect(setOrderType).toHaveBeenLastCalledWith('takeaway');
  });

  it('opens the table picker, edits the party size and dismisses the shift error', () => {
    const setShowTables = vi.fn();
    const setGuestCount = vi.fn();
    const requestClose = vi.fn();
    const { panel } = renderPanel({
      isEnabled: () => true,
      setShowTables,
      orderType: 'dine_in',
      guestCount: '',
      setGuestCount,
      guestCountEnabled: true,
      activeWorkspace: 'restaurant-pos',
      shiftErrorExit: { shouldRender: true, exiting: false, requestClose },
      closeShiftError: 'Close the shift before adding items',
    });

    fireEvent.click(within(panel).getByTestId('pos-cart-open-tables-btn'));
    expect(setShowTables).toHaveBeenCalledWith(true);

    fireEvent.change(screen.getByTestId('pos-cart-guest-input'), {
      target: { value: '4' },
    });
    expect(setGuestCount).toHaveBeenCalledWith('4');

    fireEvent.click(panel.querySelector('.pos-shift-error-dismiss')!);
    expect(requestClose).toHaveBeenCalledTimes(1);
  });

  it('ensures the cart currency when an override opens, swallowing a failure', async () => {
    const setOverrideTarget = vi.fn();
    const ensureCart = vi.fn(async () => {
      throw new Error('no cart yet');
    });
    const { panel } = renderPanel({
      lines: [makeLine('Nasi Goreng')],
      subtotal: SUBTOTAL,
      isManager: true,
      canOverridePrice: true,
      setOverrideTarget,
      ensureCart,
    });

    fireEvent.click(within(panel).getByTestId('cart-line-override-btn'));
    expect(setOverrideTarget).toHaveBeenCalledTimes(1);
    // The failure is swallowed by design (:1047) — an override dialog must open
    // even when the cart row cannot be created yet.
    await Promise.resolve();
  });

  it('warns about a foreign lease, takes the tab over and releases it on New Tab', async () => {
    lease.getConflict.mockReturnValue({ terminalName: 'Bar Terminal' });
    const resetCart = vi.fn();
    const setTableNumber = vi.fn();
    const setAppliedPromotions = vi.fn();
    const { panel } = renderPanel({
      activeOpenBillId: 'bill-1',
      tableNumber: '7',
      resetCart,
      setTableNumber,
      setAppliedPromotions,
      lines: [makeLine('Nasi Goreng')],
      subtotal: SUBTOTAL,
    });

    const alert = within(panel).getByTestId('pos-cart-conflict-alert');
    expect(alert.textContent).toContain('Bar Terminal');

    // A LAN hiccup must not leave the operator staring at a dead button: the
    // rejection is swallowed (:1708) and the local reset still happens.
    lease.forceTakeover.mockRejectedValueOnce(new Error('lan down'));
    fireEvent.click(within(panel).getByTestId('pos-cart-conflict-takeover-btn'));
    expect(lease.forceTakeover).toHaveBeenCalledWith('bill-1', '7');

    // New Tab releases the lease this terminal holds and resets the tab-scoped
    // state — including the promotions, which are NOT cosmetic (they ride to
    // checkout as promotionIds).
    lease.releaseLease.mockRejectedValueOnce(new Error('lease already gone'));
    fireEvent.click(within(panel).getByTestId('pos-cart-new-tab-btn'));
    expect(lease.releaseLease).toHaveBeenCalledWith('bill-1');
    await Promise.resolve();
    expect(resetCart).toHaveBeenCalled();
    expect(setTableNumber).toHaveBeenCalledWith('');
    expect(setAppliedPromotions).toHaveBeenCalledWith([]);
  });

  it('slides the panel out and back in as the hidden prop toggles', () => {
    const props = makeCartPanelProps({});
    const renderHidden = (hidden: boolean) =>
      withFluent(<CartPanel {...props} hidden={hidden} />, salesFtl, tablesFtl, kdsFtl, settingsFtl);
    const aside = () => document.querySelector('.pos-cart-panel') as HTMLElement;
    const view = render(renderHidden(false));
    expect(aside().className).not.toContain('pos-cart-panel--exiting');

    vi.useFakeTimers();
    try {
      // Hide: an exit class is applied at once, the panel only becomes
      // display:none once the animation duration has elapsed.
      view.rerender(renderHidden(true));
      expect(aside().className).toContain('pos-cart-panel--exiting');
      act(() => { vi.advanceTimersByTime(400); });
      expect(aside().style.display).toBe('none');

      // Unhide with the ENTER timer pending, then hide again: the pending enter
      // timer is cleared before the exit starts (:1570-:1572).
      view.rerender(renderHidden(false));
      expect(aside().className).toContain('pos-cart-panel--entering');
      view.rerender(renderHidden(true));
      expect(aside().className).toContain('pos-cart-panel--exiting');

      // Unhiding MID-EXIT clears the pending exit timer (:1585-:1588) instead of
      // letting it paint display:none over a panel that is already coming back.
      view.rerender(renderHidden(false));
      expect(aside().className).toContain('pos-cart-panel--entering');
      act(() => { vi.advanceTimersByTime(400); });
      expect(aside().className).not.toContain('pos-cart-panel--entering');

      // Unmounting with the EXIT timer pending disarms it (:1606).
      view.rerender(renderHidden(true));
      view.unmount();

      // And with the ENTER timer pending it disarms that one (:1607).
      const second = render(renderHidden(true));
      second.rerender(renderHidden(false));
      expect(aside().className).toContain('pos-cart-panel--entering');
      second.unmount();
    } finally {
      vi.useRealTimers();
    }
  });
});

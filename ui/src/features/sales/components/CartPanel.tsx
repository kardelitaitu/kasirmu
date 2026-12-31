/* eslint-disable jsx-a11y/no-noninteractive-element-interactions */
import { useState, useEffect, useRef } from 'react';
import type { Dispatch, SetStateAction } from 'react';
import { useLocalization } from '@fluent/react';
import { animDuration } from '@/utils/animation';
import { Localized } from '@/components/Localized';
import { requiredLocalized } from '@/components';
import type { Toast } from '@/components/Toast';
import { FEATURES } from '@/hooks/useFeatures';
import { bareTableNumber } from '@/features/sales/utils/tableLabel';
import type { CartTaxCacheState } from '@/hooks/useCartTax';
import type { AnimatedUndoStack } from '@/hooks/useAnimatedUndoStack';
import type { UseExitAnimationResult } from '@/hooks/useExitAnimation';
import type { Promotion } from '@/api/promotions';
import type { ShiftDto } from '@/api/shifts';
import type { HeldCartRow } from '@/api/sales';
import type { CartLine, CartId, CourseId, LineId, Money } from '@/types/domain';
import { useSwipe } from '@/hooks/useSwipe';
import { CartLineItem } from './CartLineItem';
import { CourseSelectorBar } from './CourseSelectorBar';
import { CartFooterTotals } from './CartFooterTotals';
import { CartActionBar } from './CartActionBar';
import { SplitBillModal } from './SplitBillModal';
import { useTabLeases } from '@/features/sales/hooks/useTabLeases';
import type { RemovedLine } from '@/features/sales/hooks/usePosCartActions';

/**
 * The order-type slider's glyph, as an inline MONOCHROME svg.
 *
 * These were emoji (utensils / bag / scooter). Emoji are not monochrome and not
 * themeable: each platform renders its own full-colour artwork, so the glyph read
 * as a different weight from the label beside it, ignored `currentColor` (an
 * inactive row could not dim it), and changed shape between Windows, macOS and
 * Android. Stroked paths inherit the text colour instead, so active/inactive and
 * hover states apply to the icon exactly as they do to the label — which is what
 * every other icon in this codebase does (see VoidOrdersScreen, SalesHistoryScreen).
 *
 * Drawn on the shared 24x24 grid with strokeWidth 2, matching those call sites.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function OrderTypeIcon({ id }: { id: (typeof ORDER_TYPES)[number]['id'] }) {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="16"
      height="16"
      aria-hidden="true"
      focusable="false"
    >
      {id === 'dine_in' && (
        // Fork and knife: a seated meal served on a plate.
        <>
          <path d="M4 3v7a2 2 0 0 0 2 2h1v9" />
          <path d="M4 3v5M7 3v5" />
          <path d="M17 3c-1.7 0-3 1.3-3 3v5a2 2 0 0 0 2 2h1v9" />
          <path d="M17 3v10" />
        </>
      )}
      {id === 'takeaway' && (
        // A bag with handles: food carried away.
        <>
          <path d="M5 8h14l-1 12H6L5 8Z" />
          <path d="M9 8V6a3 3 0 0 1 6 0v2" />
        </>
      )}
      {id === 'delivery' && (
        // A scooter: food ridden to the address.
        <>
          <circle cx="6" cy="18" r="2.5" />
          <circle cx="18" cy="18" r="2.5" />
          <path d="M8.5 18h7M15 4h2l2 14" />
          <path d="M13 4H9l4 8h5" />
        </>
      )}
    </svg>
  );
}

// Each option carries its Fluent KEY rather than a label: the restaurant POS
// renders these on the shared cart panel, so hardcoding them left the order-type
// selector in English under every other locale. Resolved at render, below.
//
// `icon` is gone: the glyph is now <OrderTypeIcon> below, keyed by `id`, so the
// option list stays pure data and the artwork cannot be duplicated per entry.
const ORDER_TYPES = [
  { id: 'dine_in', labelKey: 'pos-cart-order-type-dine-in' },
  { id: 'takeaway', labelKey: 'pos-cart-order-type-takeaway' },
  { id: 'delivery', labelKey: 'pos-cart-order-type-delivery' },
] as const;

/**
 * Split an elapsed duration (ms) into whole hours + minutes, floored.
 * Used for the live shift timer in the cart header.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function elapsedHoursMinutes(sinceMs: number, nowMs: number): { h: number; m: number } {
  const totalMinutes = Math.max(0, Math.floor((nowMs - sinceMs) / 60_000));
  return { h: Math.floor(totalMinutes / 60), m: totalMinutes % 60 };
}

/**
 * Shopping bag icon for the empty-cart illustration.
 * Stroked only — colour comes from `currentColor` so it responds to themes.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function ShoppingBagIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d="M6 2 4 6v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V6l-2-4H6z" />
      <path d="M4 6h16" />
      <path d="M9 10V8a3 3 0 0 1 6 0v2" />
    </svg>
  );
}

/** History / recent-orders icon — same stroke style as the header lock button. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function HistoryIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="18"
      height="18"
      aria-hidden="true"
    >
      <path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8" />
      <path d="M3 3v5h5" />
      <path d="M12 7v5l4 2" />
    </svg>
  );
}

/** Kitchen Display (KDS) icon — a kitchen monitor, same stroke style. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function KitchenDisplayIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="18"
      height="18"
      aria-hidden="true"
    >
      <rect x="2" y="3" width="20" height="14" rx="2" ry="2" />
      <line x1="8" y1="21" x2="16" y2="21" />
      <line x1="12" y1="17" x2="12" y2="21" />
    </svg>
  );
}

/** Table Management / Floor plan icon — table with seating. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function TableChairIcon() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="2"
      strokeLinecap="round"
      strokeLinejoin="round"
      width="16"
      height="16"
      aria-hidden="true"
    >
      <path d="M4 8h16M4 8l1-3h14l1 3M5 8v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8" />
    </svg>
  );
}

export interface CartPanelProps {
  hidden?: boolean;
  startResize: (e: React.MouseEvent | React.TouchEvent | React.PointerEvent) => void;
  cartPanelRef: React.RefObject<HTMLElement | null>;
  cartWidth: number;
  handleCartPanelKeyDown: (e: React.KeyboardEvent<HTMLElement>) => void;
  cartSwipe: { onTouchStart: (e: React.TouchEvent) => void; onTouchEnd: (e: React.TouchEvent) => void };
  activeWorkspace: string | null;
  lines: CartLine[];
  deductionLocationName: string | null;
  handleDeductionBadgeClick: () => void;
  deductionOverridden: boolean;
  shiftLoading: boolean;
  activeShift: ShiftDto | null;
  /** Shifts are informational; true when this shell cannot reach them at all. */
  shiftUnavailable: boolean;
  shiftNow: number;
  handleCloseShiftClick: () => void;
  handleOpenShiftClick: () => void;
  isEnabled: (key: string) => boolean;
  setShowTables: Dispatch<SetStateAction<boolean>>;
  setShowSalesHistory: Dispatch<SetStateAction<boolean>>;
  setShowStockInquiry: Dispatch<SetStateAction<boolean>>;
  onNavigate: ((route: string) => void) | undefined;
  handleOpenSettings: () => void;
  handleLock: () => void;
  onOpenCashDrawer?: () => void;
  showTableNumberSetting: boolean;
  tableNumber: string;
  setTableNumber: Dispatch<SetStateAction<string>>;
  guestCount?: string;
  setGuestCount?: Dispatch<SetStateAction<string>>;
  /**
   * Whether the customer-name field shows. `restaurant.customer_name`, owned by
   * RestaurantSettingsScreen. Absent = show, so retail and every test render are
   * unaffected; only an explicit `false` hides it. Same `!== false` idiom as
   * `courseFiringEnabled`.
   */
  customerNameEnabled?: boolean;
  /** Whether the pax field shows. `restaurant.guest_count`; absent = show. */
  guestCountEnabled?: boolean;
  /** Whether the Save Tab action shows. `restaurant.save_tab`; absent = show. */
  saveTabEnabled?: boolean;
  orderType?: 'dine_in' | 'takeaway' | 'delivery';
  setOrderType?: Dispatch<SetStateAction<'dine_in' | 'takeaway' | 'delivery'>>;
  orderTypePromptEnabled?: boolean;
  shiftErrorExit: UseExitAnimationResult;
  closeShiftError: string | null;
  fireCourse: (courseId: CourseId) => void;
  fireAllCourses: () => void;
  /**
   * Restaurant `course_firing` setting (null = not yet loaded). The firing
   * bar and per-line chip require the restaurant workspace AND (null or
   * true) here — an explicit `false` hides coursing while a slow or failed
   * settings read never does.
   */
  courseFiringEnabled: boolean | null;
  /**
   * Assign a course to a single line (restaurant coursing). Optional: when it
   * is omitted the per-line course chip is not rendered, so the retail path
   * and every caller without coursing are unaffected.
   */
  assignCourse?: (lineId: LineId, courseId: CourseId) => void;
  /** Update or remove the kitchen / special instruction note for a line. */
  updateLineNote?: (lineId: LineId, note: string) => void;
  /** Edit modifiers on an in-cart line item. */
  onEditModifiers?: ((line: CartLine) => void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  handleRemoveLine: (line: CartLine) => void;
  handleDecreaseQty: (line: CartLine) => void;
  handleIncreaseQty: (line: CartLine) => void;
  setCartLineRef: (lineId: LineId, el: HTMLDivElement | null) => void;
  isManager: boolean;
  /**
   * Whether the price-override affordance is available, when it differs from
   * `isManager`.
   *
   * The backend refuses `override_cart_line_price` without
   * `sales:override_price` (`kasirmu-bridge/src/pos/cart.rs:345`), NOT without a
   * manager ROLE — and custom roles ship (`create_role_scoped`), so the two can
   * disagree in either direction. `PosScreen` therefore supplies this from the
   * permission. Optional so the retail panel and every existing caller keep the
   * role behaviour they were written against; absent means "same as isManager".
   */
  canOverridePrice?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  setOverrideTarget: Dispatch<SetStateAction<CartLine | null>>;
  ensureCart: (currency: string) => Promise<CartId | null>;
  /**
   * The undo stack as the cart hook builds it. Only the RENDER flags
   * (`shouldRender`, `isExiting`) are read here — the entries are opened through
   * the Undo button, so the component never inspects a `RemovedLine`.
   */
  animatedUndoStack: AnimatedUndoStack<RemovedLine>;
  handleUndoRemove: () => void;
  handleDismissUndo: () => void;
  subtotal: Money | null;
  discountPercent: number;
  discountLabel: string;
  discountAmount: Money | null;
  showOptions: boolean;
  setShowOptions: Dispatch<SetStateAction<boolean>>;
  showDiscountInput: boolean;
  setShowDiscountInput: Dispatch<SetStateAction<boolean>>;
  setShowPromotions: Dispatch<SetStateAction<boolean>>;
  appliedPromotions: Promotion[];
  setAppliedPromotions: Dispatch<SetStateAction<Promotion[]>>;
  discountInput: string;
  setDiscountInput: Dispatch<SetStateAction<string>>;
  discountName: string;
  setDiscountName: Dispatch<SetStateAction<string>>;
  handleApplyDiscount: () => void;
  handleClearDiscount: () => void;
  tipPercent: number;
  setTipPercent: (percent: number) => void;
  tipAmount: Money | null;
  serviceChargeEnabled: boolean;
  serviceChargePercent: number;
  serviceChargeAmount: Money | null;
  setServiceCharge: (enabled: boolean, percent?: number) => void;
  cartTax: number;
  taxEstimated: boolean;
  taxState: CartTaxCacheState;
  retryTaxEstimate: () => void;
  handlePay: () => void;
  addToast: (toast: Omit<Toast, 'id'> & { id?: string }) => string;
  setShowOpenBillInput: Dispatch<SetStateAction<boolean>>;
  setCartId: Dispatch<SetStateAction<CartId | null>>;
  deductionLocationIdRef: React.MutableRefObject<string | null>;
  setDeductionLocationName: Dispatch<SetStateAction<string | null>>;
  setDeductionOverridden: Dispatch<SetStateAction<boolean>>;
  resetCart: () => void;
  setShowOpenBills: Dispatch<SetStateAction<boolean>>;
  openBills: HeldCartRow[];
  customerName?: string | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  setCustomerName?: ((name: string) => void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  activeOpenBillId?: string | null | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  setActiveOpenBillId?: ((id: string | null) => void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  handleOpenBill?: (() => Promise<void>) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  printBillEnabled?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  handlePrintBill?: (() => Promise<void> | void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  splitBillEnabled?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  showSplitBillModal?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  setShowSplitBillModal?: Dispatch<SetStateAction<boolean>> | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  // `Promise<boolean | void>` rather than `Promise<void>`: `false` is how the
  // screen tells SplitBillModal that the split did NOT commit and the dialog
  // must stay open for a retry (see `onConfirmSplit` in SplitBillModal.tsx).
  handleConfirmSplitBill?: ((selectedLines: CartLine[], remainingLines: CartLine[]) => Promise<boolean | void> | boolean | void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  hasUndispatchedItems?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  sendingToKitchen?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  handleSendToKitchen?: (() => Promise<void> | void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
}

interface CartDeductionBadgeProps {
  deductionLocationName: CartPanelProps['deductionLocationName'];
  sidebarOwnsTerminalActions: boolean;
  handleDeductionBadgeClick: CartPanelProps['handleDeductionBadgeClick'];
  deductionOverridden: CartPanelProps['deductionOverridden'];
}

/* ADR-19 §17: locked deduction location badge (clickable → FastPINOverlay
   override). Restaurant: the same control is a row in the sidebar popover. */
const CartDeductionBadge = (props: CartDeductionBadgeProps) => {
  const { l10n } = useLocalization();
  if (!props.deductionLocationName || props.sidebarOwnsTerminalActions) return null;
  return (
    <button
      type="button"
      className="pos-cart-deduction-badge"
      data-testid="deduction-location-badge"
      onClick={props.handleDeductionBadgeClick}
      aria-label={l10n.getString('pos-cart-deduction-badge-aria', { name: props.deductionLocationName })}
    >
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="12" height="12" aria-hidden="true">
        <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
        <path d="M7 11V7a5 5 0 0 1 10 0v4" />
      </svg>
      <Localized id="pos-cart-deducting-label" vars={{ name: props.deductionLocationName }}>
        <span>Deducting: {props.deductionLocationName}</span>
      </Localized>
      {props.deductionOverridden && (
        <span className="pos-cart-deduction-override" data-testid="deduction-override-indicator">
          {' '}(Override)
        </span>
      )}
    </button>
  );
};

interface CartHeaderTitleProps extends CartDeductionBadgeProps {
  activeWorkspace: CartPanelProps['activeWorkspace'];
  lineCount: number;
}

const CartHeaderTitle = (props: CartHeaderTitleProps) => {
  const isRestaurant = props.activeWorkspace === 'restaurant-pos';
  return (
    <div className="pos-cart-header-title-area">
      <h2 className="pos-cart-title">
        {/* Restaurants take orders, not sales — use the order wording in
            the resto workspace; retail keeps "Current Sale". */}
        <Localized id={isRestaurant ? 'pos-cart-panel-title-order' : 'pos-cart-panel-title'}>
          <span>{isRestaurant ? 'Current Order' : 'Current Sale'}</span>
        </Localized>
        {props.lineCount > 0 && (
          <span className="pos-cart-count">{props.lineCount}</span>
        )}
      </h2>
      <CartDeductionBadge {...props} />
    </div>
  );
};

interface CartShiftStatusProps {
  shiftLoading: CartPanelProps['shiftLoading'];
  shiftUnavailable: CartPanelProps['shiftUnavailable'];
  activeShift: CartPanelProps['activeShift'];
  shiftNow: CartPanelProps['shiftNow'];
  sidebarOwnsTerminalActions: boolean;
  handleCloseShiftClick: CartPanelProps['handleCloseShiftClick'];
  handleOpenShiftClick: CartPanelProps['handleOpenShiftClick'];
}

const CartShiftOpenStatus = (props: CartShiftStatusProps & { activeShift: ShiftDto }) => {
  const { l10n } = useLocalization();
  return (
    <>
      <span className="pos-shift-bar-indicator pos-shift-bar-indicator--open" />
      <span className="pos-shift-bar-label">
        {l10n.getString(
          'pos-shift-elapsed',
          elapsedHoursMinutes(new Date(props.activeShift.openedAt).getTime(), props.shiftNow),
        )}
      </span>
      {!props.sidebarOwnsTerminalActions && (
        <button
          type="button"
          className="pos-shift-close-btn"
          onClick={props.handleCloseShiftClick}
          aria-label={l10n.getString('pos-shift-close-aria')}
        >
          {l10n.getString('pos-shift-close-btn')}
        </button>
      )}
    </>
  );
};

const CartShiftClosedStatus = (props: CartShiftStatusProps) => {
  const { l10n } = useLocalization();
  return (
    <>
      <span className="pos-shift-bar-indicator pos-shift-bar-indicator--closed" />
      <span className="pos-shift-bar-label">{l10n.getString('pos-shift-no-active')}</span>
      {!props.sidebarOwnsTerminalActions && (
        <button
          type="button"
          className="pos-shift-open-btn"
          onClick={props.handleOpenShiftClick}
          aria-label={l10n.getString('pos-shift-open-aria')}
        >
          {l10n.getString('pos-shift-open-btn')}
        </button>
      )}
    </>
  );
};

const CartShiftStatus = (props: CartShiftStatusProps) => {
  const { l10n } = useLocalization();
  return (
    <div className="pos-cart-header-shift">
      {props.shiftLoading ? (
        <span className="pos-shift-bar-label">{l10n.getString('pos-shift-loading')}</span>
      ) : props.shiftUnavailable ? (
        <span className="pos-shift-bar-label">{l10n.getString('pos-shift-unavailable')}</span>
      ) : props.activeShift ? (
        <CartShiftOpenStatus {...props} activeShift={props.activeShift} />
      ) : (
        <CartShiftClosedStatus {...props} />
      )}
    </div>
  );
};

interface CartTerminalActionsProps {
  sidebarOwnsTerminalActions: boolean;
  isEnabled: CartPanelProps['isEnabled'];
  setShowTables: CartPanelProps['setShowTables'];
  setShowSalesHistory: CartPanelProps['setShowSalesHistory'];
  setShowStockInquiry: CartPanelProps['setShowStockInquiry'];
  onNavigate: CartPanelProps['onNavigate'];
  handleOpenSettings: CartPanelProps['handleOpenSettings'];
  handleLock: CartPanelProps['handleLock'];
  onOpenCashDrawer: CartPanelProps['onOpenCashDrawer'];
}

/* Right: terminal action buttons — the restaurant cart has none. The whole
   cluster is retail-only now. In the restaurant workspace PosScreen hands
   these controls to the sidebar popover, so the two buttons that were already
   restaurant-suppressed (stock inquiry, settings) no longer need their own
   guard — being restaurant is what excludes the cluster. The header's lock
   button is not relocated either: the sidebar's "Lock Terminal" row replaced
   it, and the cart it used to persist stays mounted behind the lock screen. */
const CartTerminalActions = (props: CartTerminalActionsProps) => {
  const { l10n } = useLocalization();
  if (props.sidebarOwnsTerminalActions) return null;
  return (
    <div className="pos-cart-header-actions">
      {props.isEnabled(FEATURES.TABLE_MANAGEMENT) && (
        <button
          type="button"
          className="pos-cart-lock-btn"
          onClick={() => props.setShowTables(true)}
          aria-label={requiredLocalized(l10n, 'tables-title')}
          title={requiredLocalized(l10n, 'tables-title')}
        >
          🪑
        </button>
      )}

      <button
        type="button"
        className="pos-cart-lock-btn"
        onClick={() => props.setShowSalesHistory(true)}
        aria-label={requiredLocalized(l10n, 'retail-fn-history')}
        title={requiredLocalized(l10n, 'retail-fn-history')}
      >
        <HistoryIcon />
      </button>

      {/* Stock inquiry is a retail-POS concern — the restaurant POS
          doesn't need it (kitchen flow goes through the KDS). */}
      <button
        type="button"
        className="pos-cart-lock-btn"
        onClick={() => props.setShowStockInquiry(true)}
        aria-label={requiredLocalized(l10n, 'retail-fn-stok')}
        title={requiredLocalized(l10n, 'retail-fn-stok')}
      >
        📦
      </button>

      <button
        type="button"
        className="pos-cart-lock-btn"
        onClick={() => props.onNavigate?.('kds')}
        aria-label={requiredLocalized(l10n, 'kds-title')}
        title={requiredLocalized(l10n, 'kds-title')}
        data-testid="pos-cart-kds-btn"
      >
        <KitchenDisplayIcon />
      </button>

      {props.onOpenCashDrawer && (
        <button
          type="button"
          className="pos-cart-lock-btn"
          onClick={props.onOpenCashDrawer}
          aria-label={l10n.getString('pos-cart-open-drawer')}
        >
          💵
        </button>
      )}

      {/* Settings is a manager/owner surface — not needed at the
          restaurant cashier terminal (reachable from the workspace
          picker); retail keeps it. */}
      <button
        type="button"
        className="pos-cart-lock-btn"
        onClick={props.handleOpenSettings}
        aria-label={requiredLocalized(l10n, 'settings-page-title')}
        title={requiredLocalized(l10n, 'settings-page-title')}
      >
        ⚙️
      </button>

      <button
        type="button"
        className="pos-cart-lock-btn"
        onClick={props.handleLock}
        aria-label={l10n.getString('pos-cart-lock')}
        title={l10n.getString('pos-cart-lock')}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="18" height="18" aria-hidden="true">
          <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
          <path d="M7 11V7a5 5 0 0 1 10 0v4" />
        </svg>
      </button>
    </div>
  );
};

interface CartActiveTabBannerProps {
  activeOpenBillId: CartPanelProps['activeOpenBillId'];
  showTableForOrder: boolean;
  tableNumber: CartPanelProps['tableNumber'];
  customerName: CartPanelProps['customerName'];
  onNewTab: () => void;
}

const CartActiveTabBanner = (props: CartActiveTabBannerProps) => {
  const { l10n } = useLocalization();
  if (!props.activeOpenBillId) return null;
  /* `bareTableNumber`: the stored names already read "Table 12" (see
     features/sales/utils/tableLabel.ts), so the raw value composed
     "Table Table 12" in this banner. DINE-IN ONLY — the DISPLAY half of the
     stray-table defect: a takeaway has no table to name, even when the field
     still holds a value from the dine-in order it was switched from. */
  const bannerText = props.showTableForOrder
    ? `Table ${bareTableNumber(props.tableNumber)}${props.customerName ? ` (${props.customerName})` : ''}`
    : (props.customerName || 'Active Tab');
  return (
    <div className="pos-cart-active-tab-banner" data-testid="pos-active-tab-banner">
      <span className="pos-cart-active-tab-info">
        <span className="pos-cart-active-tab-dot" aria-hidden="true">●</span>
        <span className="pos-cart-active-tab-text">{bannerText}</span>
      </span>
      <button
        type="button"
        className="pos-cart-new-tab-btn"
        onClick={props.onNewTab}
        data-testid="pos-cart-new-tab-btn"
      >
        + {requiredLocalized(l10n, 'pos-cart-new-tab')}
      </button>
    </div>
  );
};

type TabConflict = ReturnType<ReturnType<typeof useTabLeases>['getConflict']>;

interface CartTabConflictAlertProps {
  activeOpenBillId: CartPanelProps['activeOpenBillId'];
  tabConflict: TabConflict;
  onTakeover: () => void;
}

const CartTabConflictAlert = (props: CartTabConflictAlertProps) => {
  if (!props.activeOpenBillId || !props.tabConflict) return null;
  return (
    <div className="pos-cart-conflict-alert" role="alert" data-testid="pos-cart-conflict-alert">
      <span>
        <Localized id="pos-cart-tab-conflict-warning" vars={{ terminal: props.tabConflict.terminalName }}>
          <span>{props.tabConflict.terminalName} is currently adding items to this tab</span>
        </Localized>
      </span>
      <button
        type="button"
        className="pos-cart-conflict-takeover-btn"
        data-testid="pos-cart-conflict-takeover-btn"
        onClick={props.onTakeover}
      >
        <Localized id="pos-cart-tab-takeover-btn">
          <span>Take Over</span>
        </Localized>
      </button>
    </div>
  );
};

type CartOrderType = NonNullable<CartPanelProps['orderType']>;
type SetCartOrderType = NonNullable<CartPanelProps['setOrderType']>;

interface CartOrderTypeDropdownProps {
  orderType: CartOrderType;
  setOrderType: SetCartOrderType;
  menuOpen: boolean;
  dropdownRef: React.RefObject<HTMLDivElement | null>;
  onToggleMenu: () => void;
  onCloseMenu: () => void;
  onOrderTypePrev: () => void;
  onOrderTypeNext: () => void;
}

const CartOrderTypeTrigger = (props: CartOrderTypeDropdownProps & { currentLabelKey: string }) => {
  const { l10n } = useLocalization();
  return (
  <button
    type="button"
    className={`pos-cart-order-type-dropdown-trigger${props.menuOpen ? ' pos-cart-order-type-dropdown-trigger--open' : ''}`}
    onClick={props.onToggleMenu}
    aria-expanded={props.menuOpen}
    aria-haspopup="true"
    aria-label={l10n.getString('restaurant-setting-order-type')}
    data-testid="pos-cart-order-type-dropdown-trigger"
  >
    <span className="pos-cart-order-type-icon">
      <OrderTypeIcon id={props.orderType} />
    </span>
    <span className="pos-cart-order-type-label">
      {l10n.getString(props.currentLabelKey)}
    </span>
    <svg
      className={`pos-cart-order-type-chevron${props.menuOpen ? ' pos-cart-order-type-chevron--open' : ''}`}
      viewBox="0 0 24 24"
      width="14"
      height="14"
      fill="none"
      stroke="currentColor"
      strokeWidth="2.5"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <polyline points="6 9 12 15 18 9" />
    </svg>
  </button>
  );
};

const CartOrderTypeOption = (props: {
  option: (typeof ORDER_TYPES)[number];
  active: boolean;
  onSelect: (orderTypeId: CartOrderType) => void;
}) => {
  const { l10n } = useLocalization();
  const { option, active } = props;
  return (
    <button
      type="button"
      role="radio"
      className={`pos-cart-order-type-btn${active ? ' pos-cart-order-type-btn--active' : ''}`}
      onClick={() => props.onSelect(option.id)}
      aria-checked={active}
      data-testid={`pos-order-type-${option.id}`}
    >
      <span className="pos-cart-order-type-icon">
        <OrderTypeIcon id={option.id} />
      </span>
      <span className="pos-cart-order-type-label">{l10n.getString(option.labelKey)}</span>
    </button>
  );
};

const CartOrderTypeDropdown = (props: CartOrderTypeDropdownProps) => {
  const { l10n } = useLocalization();
  const selectOrderType = (orderTypeId: CartOrderType) => {
    props.setOrderType(orderTypeId);
    props.onCloseMenu();
  };
  const menuKeyActions: Record<string, () => void> = {
    ArrowRight: props.onOrderTypeNext,
    ArrowDown: props.onOrderTypeNext,
    ArrowLeft: props.onOrderTypePrev,
    ArrowUp: props.onOrderTypePrev,
    Home: () => selectOrderType(ORDER_TYPES[0].id),
    End: () => selectOrderType(ORDER_TYPES[ORDER_TYPES.length - 1]?.id ?? props.orderType),
    Escape: props.onCloseMenu,
  };
  const handleMenuKeyDown = (event: React.KeyboardEvent) => {
    const action = menuKeyActions[event.key];
    if (!action) return;
    if (event.key !== 'Escape') event.preventDefault();
    action();
  };
  const currentLabelKey =
    ORDER_TYPES.find((option) => option.id === props.orderType)?.labelKey ?? 'pos-order-type-dine-in';
  return (
    <div className="pos-cart-order-type-dropdown-wrap" ref={props.dropdownRef}>
      <CartOrderTypeTrigger {...props} currentLabelKey={currentLabelKey} />

      <div
        className={`pos-cart-order-type-menu${props.menuOpen ? ' pos-cart-order-type-menu--open' : ''}`}
        role="radiogroup"
        aria-label={l10n.getString('restaurant-setting-order-type')}
        tabIndex={-1}
        onKeyDown={handleMenuKeyDown}
      >
        <span className="pos-cart-order-type-indicator" aria-hidden="true" />
        {ORDER_TYPES.map((option) => (
          <CartOrderTypeOption
            key={option.id}
            option={option}
            active={props.orderType === option.id}
            onSelect={selectOrderType}
          />
        ))}
      </div>
    </div>
  );
};

interface CartTablePillProps {
  showTableNumberSetting: CartPanelProps['showTableNumberSetting'];
  activeWorkspace: CartPanelProps['activeWorkspace'];
  orderType: CartOrderType;
  tableNumber: CartPanelProps['tableNumber'];
  setTableNumber: CartPanelProps['setTableNumber'];
  isEnabled: CartPanelProps['isEnabled'];
  setShowTables: CartPanelProps['setShowTables'];
}

const CartTableSelectButton = (props: CartTablePillProps & { hasTable: boolean }) => {
  const { l10n } = useLocalization();
  if (!props.isEnabled(FEATURES.TABLE_MANAGEMENT)) return null;
  return (
    <button
      type="button"
      className={`pos-cart-table-select-btn${props.hasTable ? ' pos-cart-table-select-btn--selected' : ''}`}
      onClick={() => props.setShowTables(true)}
      title={requiredLocalized(l10n, 'tables-title')}
      aria-label={requiredLocalized(l10n, 'tables-title')}
      data-testid="pos-cart-open-tables-btn"
    >
      <TableChairIcon />
    </button>
  );
};

const cartTableAreaVisible = (
  showTableNumberSetting: boolean,
  activeWorkspace: CartPanelProps['activeWorkspace'],
): boolean => showTableNumberSetting || activeWorkspace === 'restaurant-pos';

/* Table Pill: icon button (opens table map) + table input (DINE-IN only). */
const CartTablePill = (props: CartTablePillProps) => {
  const { l10n } = useLocalization();
  const { orderType } = props;
  const hasTable = orderType === 'dine_in' && Boolean(props.tableNumber?.trim());
  if (!cartTableAreaVisible(props.showTableNumberSetting, props.activeWorkspace)) return null;
  if (orderType === 'dine_in') {
    return (
    <div
      className={`pos-cart-table-pill${hasTable ? ' pos-cart-table-pill--has-table' : ''}`}
      data-testid="pos-cart-table-pill"
    >
      <CartTableSelectButton {...props} hasTable={hasTable} />
      <input
        id="pos-table-number"
        type="text"
        className="pos-cart-table-input"
        value={props.tableNumber}
        onChange={(event) => props.setTableNumber(event.target.value)}
        aria-label={l10n.getString('pos-cart-table-aria')}
        placeholder={requiredLocalized(l10n, 'pos-cart-table-placeholder')}
      />
    </div>
    );
  }
  return null;
};

interface CartGuestPillProps {
  guestCount: CartPanelProps['guestCount'];
  setGuestCount: CartPanelProps['setGuestCount'];
  guestCountEnabled: CartPanelProps['guestCountEnabled'];
  orderType: CartOrderType;
}

/* Guest Count / Pax (DINE-IN only). No `title` on the pill: it wraps an input
   that already carries `aria-label=pos-cart-guest-count-label`, so the native
   tooltip was the same string twice — and it is the OS-square kind the tooltip
   rule bans (nativeTooltipCompliance). The glyph is aria-hidden; the input's
   own label is what a screen reader announces. */
const CartGuestPill = (props: CartGuestPillProps) => {
  const { l10n } = useLocalization();
  const { setGuestCount, guestCountEnabled, orderType } = props;
  return setGuestCount && guestCountEnabled !== false && orderType === 'dine_in' && (
    <div className="pos-cart-guest-pill">
      <span className="pos-cart-guest-icon" aria-hidden="true">
        <svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
          <circle cx="9" cy="7" r="4" />
          <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
          <path d="M16 3.13a4 4 0 0 1 0 7.75" />
        </svg>
      </span>
      <input
        id="pos-guest-count"
        type="number"
        min={1}
        max={99}
        className="pos-cart-guest-input"
        value={props.guestCount ?? ''}
        onChange={(event) => setGuestCount(event.target.value)}
        aria-label={l10n.getString('pos-cart-guest-count-label')}
        placeholder={requiredLocalized(l10n, 'pos-cart-guest-placeholder')}
        data-testid="pos-cart-guest-input"
      />
    </div>
  );
};

interface CartCustomerFieldProps {
  customerName: CartPanelProps['customerName'];
  setCustomerName: CartPanelProps['setCustomerName'];
  customerNameEnabled: CartPanelProps['customerNameEnabled'];
}

/* Customer Name (box only with placeholder name). */
const CartCustomerField = (props: CartCustomerFieldProps) => {
  const { l10n } = useLocalization();
  const { setCustomerName, customerNameEnabled } = props;
  return setCustomerName && customerNameEnabled !== false && (
    <div className="pos-cart-customer-field">
      <input
        id="pos-customer-name"
        type="text"
        className="pos-cart-customer-input"
        value={props.customerName ?? ''}
        onChange={(event) => setCustomerName(event.target.value)}
        aria-label={requiredLocalized(l10n, 'pos-cart-customer-aria')}
        placeholder={requiredLocalized(l10n, 'pos-cart-customer-placeholder')}
        data-testid="pos-cart-customer-input"
      />
    </div>
  ) || null;
};

interface CartOrderContextBarProps extends CartTablePillProps, CartGuestPillProps, CartCustomerFieldProps {
  orderTypePromptEnabled: boolean;
  setOrderType: CartPanelProps['setOrderType'];
  orderTypeMenuOpen: boolean;
  orderTypeDropdownRef: React.RefObject<HTMLDivElement | null>;
  orderTypeSwipe: ReturnType<typeof useSwipe>;
  onToggleOrderTypeMenu: () => void;
  onCloseOrderTypeMenu: () => void;
  onOrderTypePrev: () => void;
  onOrderTypeNext: () => void;
}

const hasOrderTypeControl = (props: CartOrderContextBarProps): boolean =>
  props.orderTypePromptEnabled && Boolean(props.setOrderType);

const hasTableOrCustomerControl = (props: CartOrderContextBarProps): boolean =>
  props.showTableNumberSetting ||
  props.activeWorkspace === 'restaurant-pos' ||
  (Boolean(props.setCustomerName) && props.customerNameEnabled !== false);

const CartOrderTypeDropdownSlot = (
  props: CartOrderContextBarProps & { showOrderType: boolean },
) => {
  if (!props.showOrderType || !props.setOrderType) return null;
  return (
    <CartOrderTypeDropdown
      orderType={props.orderType}
      setOrderType={props.setOrderType}
      menuOpen={props.orderTypeMenuOpen}
      dropdownRef={props.orderTypeDropdownRef}
      onToggleMenu={props.onToggleOrderTypeMenu}
      onCloseMenu={props.onCloseOrderTypeMenu}
      onOrderTypePrev={props.onOrderTypePrev}
      onOrderTypeNext={props.onOrderTypeNext}
    />
  );
};

/* Unified Single-Row Context Bar (Order Type Dropdown + Table Pill + Pax +
   Customer). */
const CartOrderContextBar = (props: CartOrderContextBarProps) => {
  const showOrderType = hasOrderTypeControl(props);
  if (!showOrderType && !hasTableOrCustomerControl(props)) return null;
  return (
    <div
      className={`pos-cart-context-row${showOrderType ? ' pos-cart-order-type-row' : ''}`}
      {...(showOrderType ? props.orderTypeSwipe : {})}
    >
      <CartOrderTypeDropdownSlot {...props} showOrderType={showOrderType} />
      <CartTablePill {...props} />
      <CartGuestPill {...props} />
      <CartCustomerField {...props} />
    </div>
  );
};

interface CartShiftErrorBannerProps {
  shiftErrorExit: CartPanelProps['shiftErrorExit'];
  closeShiftError: CartPanelProps['closeShiftError'];
}

/* Inline shift error (cart not empty). */
const CartShiftErrorBanner = (props: CartShiftErrorBannerProps) => {
  const { l10n } = useLocalization();
  if (!props.shiftErrorExit.shouldRender) return null;
  return (
    <div
      className={`pos-shift-error${props.shiftErrorExit.exiting ? ' pos-shift-error--exiting' : ''}`}
      role="alert"
    >
      {props.closeShiftError}
      <button
        type="button"
        className="pos-shift-error-dismiss"
        onClick={() => props.shiftErrorExit.requestClose()}
        aria-label={l10n.getString('pos-dismiss-error-aria')}
      >
        &times;
      </button>
    </div>
  );
};
interface CartCourseFiringAreaProps {
  lines: CartPanelProps['lines'];
  activeWorkspace: CartPanelProps['activeWorkspace'];
  courseFiringEnabled: CartPanelProps['courseFiringEnabled'];
  fireCourse: CartPanelProps['fireCourse'];
  fireAllCourses: CartPanelProps['fireAllCourses'];
}
/* Course firing. The section is gated HERE and the conditions are repeated
   inside <CourseSelectorBar>, which returns null on the same three. That is
   not duplication for its own sake: the bar is also rendered standalone
   (CourseSelectorBar.test.tsx), so it has to hold its own contract, while the
   SECTION has to be gated or it wraps nothing and paints an empty area.
   `hideWhenEmpty` additionally suppresses the bar when no line is on hold —
   opt-in, because an all-fired cart legitimately shows an empty bar and that
   behaviour is pinned by the bar's own suite. */
const CartCourseFiringArea = (props: CartCourseFiringAreaProps) => {
  const { l10n } = useLocalization();
  const hasHeldLine = props.lines.some((line) => line.coursingStatus === 'hold');
  const showCourseBar =
    props.lines.length > 0 &&
    props.activeWorkspace === 'restaurant-pos' &&
    props.courseFiringEnabled !== false &&
    hasHeldLine;
  if (!showCourseBar) return null;
  return (
    <section className="pos-cart-course-bar-area" aria-label={l10n.getString('pos-cart-course-firing')}>
      <CourseSelectorBar
        lines={props.lines}
        fireCourse={props.fireCourse}
        fireAllCourses={props.fireAllCourses}
        activeWorkspace={props.activeWorkspace}
        courseFiringEnabled={props.courseFiringEnabled}
        hideWhenEmpty
      />
    </section>
  );
};
interface CartPanelLineProps {
  line: CartLine;
  activeWorkspace: CartPanelProps['activeWorkspace'];
  courseFiringEnabled: CartPanelProps['courseFiringEnabled'];
  assignCourse: CartPanelProps['assignCourse'];
  updateLineNote: CartPanelProps['updateLineNote'];
  onEditModifiers: CartPanelProps['onEditModifiers'];
  handleRemoveLine: CartPanelProps['handleRemoveLine'];
  handleDecreaseQty: CartPanelProps['handleDecreaseQty'];
  handleIncreaseQty: CartPanelProps['handleIncreaseQty'];
  setCartLineRef: CartPanelProps['setCartLineRef'];
  isManager: CartPanelProps['isManager'];
  canOverridePrice: CartPanelProps['canOverridePrice'];
  setOverrideTarget: CartPanelProps['setOverrideTarget'];
  ensureCart: CartPanelProps['ensureCart'];
  courseMenuLine: LineId | null;
  setCourseMenuLine: Dispatch<SetStateAction<LineId | null>>;
}
/* A permission gate, not a role gate, when the host can answer: the backend
   checks `sales:override_price` (cart.rs:345) and a custom role may hold it
   without being "manager" — or lack it while being one. Absent means fall
   back to `isManager`. */
const cartLineOverrideProps = (props: CartPanelLineProps) => {
  if (!(props.canOverridePrice ?? props.isManager)) return {};
  return {
    onOverride: (line: CartLine) => {
      props.setOverrideTarget(line);
      props.ensureCart(line.unit_price.currency).catch(() => undefined);
    },
  };
};
const cartLineCourseProps = (props: CartPanelLineProps) => {
  const { assignCourse } = props;
  if (!assignCourse || props.activeWorkspace !== 'restaurant-pos' || props.courseFiringEnabled === false) {
    return {};
  }
  return {
    onAssignCourse: assignCourse,
    courseMenuLine: props.courseMenuLine,
    onCourseMenuLineChange: props.setCourseMenuLine,
  };
};

const CartPanelLine = (props: CartPanelLineProps) => (
  <CartLineItem
    line={props.line}
    onRemove={props.handleRemoveLine}
    onDecreaseQty={props.handleDecreaseQty}
    onIncreaseQty={props.handleIncreaseQty}
    registerRef={props.setCartLineRef}
    {...(props.updateLineNote ? { onUpdateNote: props.updateLineNote } : {})}
    {...cartLineOverrideProps(props)}
    {...cartLineCourseProps(props)}
    {...(props.onEditModifiers ? { onEditModifiers: props.onEditModifiers } : {})}
  />
);

interface CartUndoPillProps {
  animatedUndoStack: CartPanelProps['animatedUndoStack'];
  handleUndoRemove: CartPanelProps['handleUndoRemove'];
  handleDismissUndo: CartPanelProps['handleDismissUndo'];
}

/* Undo floating pill (bottom-right of cart lines). */
const CartUndoPill = (props: CartUndoPillProps) => {
  const { l10n } = useLocalization();
  if (!props.animatedUndoStack.shouldRender) return null;
  return (
    <div
      className={`pos-cart-undo-bar${props.animatedUndoStack.isExiting ? ' pos-cart-undo-bar--exiting' : ''}`}
      role="status"
      aria-live="polite"
    >
      <button
        type="button"
        className="pos-cart-undo-btn"
        onClick={props.handleUndoRemove}
        aria-label={l10n.getString('pos-cart-undo-btn')}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
          <polyline points="1 4 1 10 7 10" />
          <path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10" />
        </svg>
        {l10n.getString('pos-cart-undo-btn')}
      </button>
      <button
        type="button"
        className="pos-cart-undo-dismiss"
        onClick={props.handleDismissUndo}
        aria-label={l10n.getString('pos-cart-undo-dismiss-aria')}
      >
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="14" height="14" aria-hidden="true">
          <line x1="18" y1="6" x2="6" y2="18" />
          <line x1="6" y1="6" x2="18" y2="18" />
        </svg>
      </button>
    </div>
  );
};

interface CartLinesSectionProps extends Omit<CartPanelLineProps, 'line'>, CartUndoPillProps {
  lines: CartPanelProps['lines'];
}

const CartEmptyMessage = () => (
  <div className="pos-cart-empty-msg">
    <ShoppingBagIcon />
    <Localized id="pos-cart-empty">
      <span className="pos-cart-empty-title">Cart is empty</span>
    </Localized>
    <Localized id="pos-cart-empty-subtitle">
      <span className="pos-cart-empty-subtitle">
        Tap a menu item to start the order
      </span>
    </Localized>
  </div>
);

const CartLinesSection = (props: CartLinesSectionProps) => {
  const { l10n } = useLocalization();
  const titleKey = props.activeWorkspace === 'restaurant-pos'
    ? 'pos-cart-panel-title-order'
    : 'pos-cart-panel-title';
  return (
    <section className="pos-cart-lines" aria-label={l10n.getString(titleKey)}>
      {props.lines.length === 0 ? (
        <CartEmptyMessage />
      ) : (
        props.lines.map((line) => (
          <CartPanelLine key={line.id} {...props} line={line} />
        ))
      )}
      <CartUndoPill {...props} />
    </section>
  );
};

interface CartFooterAreaProps {
  lines: CartPanelProps['lines'];
  subtotal: CartPanelProps['subtotal'];
  discountPercent: CartPanelProps['discountPercent'];
  discountLabel: CartPanelProps['discountLabel'];
  discountAmount: CartPanelProps['discountAmount'];
  showOptions: CartPanelProps['showOptions'];
  setShowOptions: CartPanelProps['setShowOptions'];
  showDiscountInput: CartPanelProps['showDiscountInput'];
  setShowDiscountInput: CartPanelProps['setShowDiscountInput'];
  setShowPromotions: CartPanelProps['setShowPromotions'];
  appliedPromotions: CartPanelProps['appliedPromotions'];
  setAppliedPromotions: CartPanelProps['setAppliedPromotions'];
  discountInput: CartPanelProps['discountInput'];
  setDiscountInput: CartPanelProps['setDiscountInput'];
  discountName: CartPanelProps['discountName'];
  setDiscountName: CartPanelProps['setDiscountName'];
  handleApplyDiscount: CartPanelProps['handleApplyDiscount'];
  handleClearDiscount: CartPanelProps['handleClearDiscount'];
  tipPercent: CartPanelProps['tipPercent'];
  setTipPercent: CartPanelProps['setTipPercent'];
  tipAmount: CartPanelProps['tipAmount'];
  serviceChargeEnabled: CartPanelProps['serviceChargeEnabled'];
  serviceChargePercent: CartPanelProps['serviceChargePercent'];
  serviceChargeAmount: CartPanelProps['serviceChargeAmount'];
  setServiceCharge: CartPanelProps['setServiceCharge'];
  cartTax: CartPanelProps['cartTax'];
  taxEstimated: CartPanelProps['taxEstimated'];
  taxState: CartPanelProps['taxState'];
  retryTaxEstimate: CartPanelProps['retryTaxEstimate'];
  activeShift: CartPanelProps['activeShift'];
  shiftUnavailable: CartPanelProps['shiftUnavailable'];
  handlePay: CartPanelProps['handlePay'];
  addToast: CartPanelProps['addToast'];
  setShowOpenBillInput: CartPanelProps['setShowOpenBillInput'];
  setCartId: CartPanelProps['setCartId'];
  deductionLocationIdRef: CartPanelProps['deductionLocationIdRef'];
  setDeductionLocationName: CartPanelProps['setDeductionLocationName'];
  setDeductionOverridden: CartPanelProps['setDeductionOverridden'];
  resetCart: CartPanelProps['resetCart'];
  tableNumber: CartPanelProps['tableNumber'];
  orderType: CartOrderType;
  customerName: CartPanelProps['customerName'];
  activeOpenBillId: CartPanelProps['activeOpenBillId'];
  handleOpenBill: CartPanelProps['handleOpenBill'];
  saveTabEnabled: CartPanelProps['saveTabEnabled'];
  printBillEnabled: CartPanelProps['printBillEnabled'];
  handlePrintBill: CartPanelProps['handlePrintBill'];
  splitBillEnabled: CartPanelProps['splitBillEnabled'];
  setShowSplitBillModal: CartPanelProps['setShowSplitBillModal'];
  hasUndispatchedItems: CartPanelProps['hasUndispatchedItems'];
  sendingToKitchen: CartPanelProps['sendingToKitchen'];
  handleSendToKitchen: CartPanelProps['handleSendToKitchen'];
}

/* Footer totals + checkout actions. */
const CartFooterArea = (props: CartFooterAreaProps) => {
  if (props.lines.length === 0 || !props.subtotal) return null;
  const { setShowSplitBillModal } = props;
  return (
    <footer className="pos-cart-footer-area">
      <CartFooterTotals
        lines={props.lines}
        subtotal={props.subtotal}
        discountPercent={props.discountPercent}
        discountLabel={props.discountLabel}
        discountAmount={props.discountAmount}
        showOptions={props.showOptions}
        setShowOptions={props.setShowOptions}
        showDiscountInput={props.showDiscountInput}
        setShowDiscountInput={props.setShowDiscountInput}
        setShowPromotions={props.setShowPromotions}
        appliedPromotions={props.appliedPromotions}
        setAppliedPromotions={props.setAppliedPromotions}
        discountInput={props.discountInput}
        setDiscountInput={props.setDiscountInput}
        discountName={props.discountName}
        setDiscountName={props.setDiscountName}
        handleApplyDiscount={props.handleApplyDiscount}
        handleClearDiscount={props.handleClearDiscount}
        tipPercent={props.tipPercent}
        setTipPercent={props.setTipPercent}
        tipAmount={props.tipAmount}
        serviceChargeEnabled={props.serviceChargeEnabled}
        serviceChargePercent={props.serviceChargePercent}
        serviceChargeAmount={props.serviceChargeAmount}
        setServiceCharge={props.setServiceCharge}
        cartTax={props.cartTax}
        taxEstimated={props.taxEstimated}
        taxState={props.taxState}
        retryTaxEstimate={props.retryTaxEstimate}
      >
        <CartActionBar
          activeShift={props.activeShift}
          shiftUnavailable={props.shiftUnavailable}
          handlePay={props.handlePay}
          addToast={props.addToast}
          setShowOpenBillInput={props.setShowOpenBillInput}
          setCartId={props.setCartId}
          deductionLocationIdRef={props.deductionLocationIdRef}
          setDeductionLocationName={props.setDeductionLocationName}
          setDeductionOverridden={props.setDeductionOverridden}
          resetCart={props.resetCart}
          tableNumber={props.tableNumber}
          orderType={props.orderType}
          customerName={props.customerName}
          activeOpenBillId={props.activeOpenBillId}
          handleOpenBill={props.handleOpenBill}
          saveTabEnabled={props.saveTabEnabled}
          hasLines={props.lines.length > 0}
          printBillEnabled={props.printBillEnabled}
          handlePrintBill={props.handlePrintBill}
          splitBillEnabled={props.splitBillEnabled}
          handleOpenSplitBill={setShowSplitBillModal ? () => setShowSplitBillModal(true) : undefined}
          hasUndispatchedItems={props.hasUndispatchedItems}
          sendingToKitchen={props.sendingToKitchen}
          handleSendToKitchen={props.handleSendToKitchen}
        />
      </CartFooterTotals>
    </footer>
  );
};

interface CartOpenBillsBadgeProps {
  openBills: CartPanelProps['openBills'];
  setShowOpenBills: CartPanelProps['setShowOpenBills'];
}

/* Open Bills badge (only visible when open bills exist). */
const CartOpenBillsBadge = (props: CartOpenBillsBadgeProps) => {
  const { l10n } = useLocalization();
  if (props.openBills.length === 0) return null;
  return (
    <button
      type="button"
      className="pos-cart-held-badge"
      onClick={() => { props.setShowOpenBills(true); }}
      aria-label={l10n.getString('pos-cart-open-bills-aria')}
    >
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="14" height="14" aria-hidden="true">
        <rect x="3" y="6" width="18" height="12" rx="2" />
        <line x1="3" y1="10" x2="21" y2="10" />
      </svg>
      <span>{l10n.getString('pos-cart-open-bills')}</span>
      <span className="pos-cart-held-count">{props.openBills.length}</span>
    </button>
  );
};

interface CartSplitBillModalSlotProps {
  showSplitBillModal: CartPanelProps['showSplitBillModal'];
  setShowSplitBillModal: CartPanelProps['setShowSplitBillModal'];
  handleConfirmSplitBill: CartPanelProps['handleConfirmSplitBill'];
  lines: CartPanelProps['lines'];
  tableNumber: CartPanelProps['tableNumber'];
  orderType: CartOrderType;
}

const firstCartLineCurrency = (lines: CartLine[]): string =>
  lines[0]?.unit_price.currency || 'IDR';

/* Split Bill by Item Modal. */
const CartSplitBillModalSlot = (props: CartSplitBillModalSlotProps) => {
  const { showSplitBillModal, setShowSplitBillModal, handleConfirmSplitBill } = props;
  if (!showSplitBillModal || !setShowSplitBillModal || !handleConfirmSplitBill) return null;
  return (
    <SplitBillModal
      isOpen={showSplitBillModal}
      onClose={() => setShowSplitBillModal(false)}
      lines={props.lines}
      currency={firstCartLineCurrency(props.lines)}
      tableNumber={props.tableNumber}
      orderType={props.orderType}
      onConfirmSplit={handleConfirmSplitBill}
    />
  );
};

interface CartResizeHandleProps {
  cartExiting: boolean;
  cartEntering: boolean;
  isFullyHidden: boolean;
  startResize: CartPanelProps['startResize'];
}

const CartResizeHandle = (props: CartResizeHandleProps) => (
  <div
    className={`pos-resize-handle${props.cartExiting ? ' pos-resize-handle--exiting' : ''}${props.cartEntering ? ' pos-resize-handle--entering' : ''}`}
    onMouseDown={props.startResize}
    onTouchStart={props.startResize}
    onPointerDown={props.startResize}
    aria-hidden="true"
    style={props.isFullyHidden ? { display: 'none' } : undefined}
  />
);

interface CartPanelAsideProps {
  cartExiting: boolean;
  cartEntering: boolean;
  isFullyHidden: boolean;
  cartPanelRef: CartPanelProps['cartPanelRef'];
  cartWidth: CartPanelProps['cartWidth'];
  handleCartPanelKeyDown: CartPanelProps['handleCartPanelKeyDown'];
  cartSwipe: CartPanelProps['cartSwipe'];
  children: React.ReactNode;
}

/* Right: Cart panel (resizable, keyboard-nav) */
const CartPanelAside = (props: CartPanelAsideProps) => {
  const { l10n } = useLocalization();
  return (
    <aside
      className={`pos-cart-panel${props.cartExiting ? ' pos-cart-panel--exiting' : ''}${props.cartEntering ? ' pos-cart-panel--entering' : ''}`}
      ref={props.cartPanelRef}
      aria-label={l10n.getString('pos-cart-panel-aria')}
      role="region"
      style={{ width: props.cartWidth, '--cart-width': `${props.cartWidth}px`, ...(props.isFullyHidden ? { display: 'none' } : {}) } as React.CSSProperties}
      tabIndex={-1}
      onKeyDown={props.handleCartPanelKeyDown}
      {...props.cartSwipe}
    >
      {props.children}
    </aside>
  );
};

// skipcq: JS-0067 -- ES module scope, not the global scope
export function CartPanel({
  hidden,
  startResize,
  cartPanelRef,
  cartWidth,
  handleCartPanelKeyDown,
  cartSwipe,
  activeWorkspace,
  lines,
  deductionLocationName,
  handleDeductionBadgeClick,
  deductionOverridden,
  shiftLoading,
  activeShift,
  shiftUnavailable,
  shiftNow,
  handleCloseShiftClick,
  handleOpenShiftClick,
  isEnabled,
  setShowTables,
  setShowSalesHistory,
  setShowStockInquiry,
  onNavigate,
  handleOpenSettings,
  handleLock,
  onOpenCashDrawer,
  showTableNumberSetting,
  tableNumber,
  setTableNumber,
  guestCount,
  customerNameEnabled,
  guestCountEnabled,
  saveTabEnabled,
  setGuestCount,
  orderType = 'dine_in',
  setOrderType,
  orderTypePromptEnabled = false,
  shiftErrorExit,
  closeShiftError,
  fireCourse,
  fireAllCourses,
  courseFiringEnabled,
  assignCourse,
  updateLineNote,
  onEditModifiers,
  handleRemoveLine,
  handleDecreaseQty,
  handleIncreaseQty,
  setCartLineRef,
  isManager,
  canOverridePrice,
  setOverrideTarget,
  ensureCart,
  animatedUndoStack,
  handleUndoRemove,
  handleDismissUndo,
  subtotal,
  discountPercent,
  discountLabel,
  discountAmount,
  showOptions,
  setShowOptions,
  showDiscountInput,
  setShowDiscountInput,
  setShowPromotions,
  appliedPromotions,
  setAppliedPromotions,
  discountInput,
  setDiscountInput,
  discountName,
  setDiscountName,
  handleApplyDiscount,
  handleClearDiscount,
  tipPercent,
  setTipPercent,
  tipAmount,
  serviceChargeEnabled,
  serviceChargePercent,
  serviceChargeAmount,
  setServiceCharge,
  cartTax,
  taxEstimated,
  taxState,
  retryTaxEstimate,
  handlePay,
  addToast,
  setShowOpenBillInput,
  setCartId,
  deductionLocationIdRef,
  setDeductionLocationName,
  setDeductionOverridden,
  resetCart,
  setShowOpenBills,
  openBills,
  customerName,
  setCustomerName,
  activeOpenBillId,
  setActiveOpenBillId,
  handleOpenBill,
  printBillEnabled,
  handlePrintBill,
  splitBillEnabled,
  showSplitBillModal,
  setShowSplitBillModal,
  handleConfirmSplitBill,
  hasUndispatchedItems,
  sendingToKitchen,
  handleSendToKitchen,
}: CartPanelProps) {
  const { l10n } = useLocalization();
  const { getConflict, forceTakeover, releaseLease } = useTabLeases();
  const tabConflict = getConflict(activeOpenBillId);
  // In the restaurant workspace the cart header's buttons do not live here at
  // all: PosScreen hands them to the sidebar popover (MenuPreferencesMenu's
  // `cartActions`) and this panel keeps only what identifies the order — title,
  // count and shift status. Retail has no sidebar, so it keeps everything.
  const sidebarOwnsTerminalActions = activeWorkspace === 'restaurant-pos';
  // Which line's course dropdown is open. Held here rather than per row so
  // opening one line's menu closes the other's.
  const [courseMenuLine, setCourseMenuLine] = useState<LineId | null>(null);

  /**
   * Whether this order can name a table at all. Only a dine-in order has one, so
   * the table badge is withheld for takeaway and delivery even when the field
   * holds a value — the field is deliberately offered on every order type, which
   * is exactly why each READER has to apply this rule.
   */
  const showTableForOrder = orderType === 'dine_in' && !!tableNumber;

  const handleOrderTypePrev = () => {
    if (!setOrderType) return;
    const currentIdx = ORDER_TYPES.findIndex((opt) => opt.id === orderType);
    const prev = ORDER_TYPES[currentIdx - 1];
    if (prev) {
      setOrderType(prev.id);
    }
  };

  const handleOrderTypeNext = () => {
    if (!setOrderType) return;
    const currentIdx = ORDER_TYPES.findIndex((opt) => opt.id === orderType);
    const next = ORDER_TYPES[currentIdx + 1];
    if (next) {
      setOrderType(next.id);
    }
  };

  const orderTypeSwipe = useSwipe({
    onSwipeLeft: handleOrderTypeNext,
    onSwipeRight: handleOrderTypePrev,
  });

  const [orderTypeMenuOpen, setOrderTypeMenuOpen] = useState(false);
  const orderTypeDropdownRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!orderTypeMenuOpen) return;
    const handleMousedown = (e: MouseEvent) => {
      if (orderTypeDropdownRef.current && !orderTypeDropdownRef.current.contains(e.target as Node)) {
        setOrderTypeMenuOpen(false);
      }
    };
    const handleKeydown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOrderTypeMenuOpen(false);
      }
    };
    document.addEventListener('mousedown', handleMousedown);
    document.addEventListener('keydown', handleKeydown);
    return () => {
      document.removeEventListener('mousedown', handleMousedown);
      document.removeEventListener('keydown', handleKeydown);
    };
  }, [orderTypeMenuOpen]);

  // Animation state for sliding out/in when hidden prop toggles
  const [cartExiting, setCartExiting] = useState(false);
  const [cartEntering, setCartEntering] = useState(false);
  const [isFullyHidden, setIsFullyHidden] = useState(Boolean(hidden));
  const hasEverBeenHiddenRef = useRef(false);
  const exitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const enterTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => {
    if (hidden) {
      hasEverBeenHiddenRef.current = true;
      if (enterTimerRef.current !== null) {
        clearTimeout(enterTimerRef.current);
        enterTimerRef.current = null;
      }
      setCartEntering(false);
      setCartExiting(true);
      if (exitTimerRef.current !== null) {
        clearTimeout(exitTimerRef.current);
      }
      exitTimerRef.current = setTimeout(() => {
        setCartExiting(false);
        setIsFullyHidden(true);
        exitTimerRef.current = null;
      }, animDuration(300));
    } else {
      if (exitTimerRef.current !== null) {
        clearTimeout(exitTimerRef.current);
        exitTimerRef.current = null;
      }
      setCartExiting(false);
      setIsFullyHidden(false);
      if (hasEverBeenHiddenRef.current) {
        setCartEntering(true);
        if (enterTimerRef.current !== null) {
          clearTimeout(enterTimerRef.current);
        }
        enterTimerRef.current = setTimeout(() => {
          setCartEntering(false);
          enterTimerRef.current = null;
        }, animDuration(300));
      }
    }
  }, [hidden]);

  useEffect(() => {
    return () => {
      if (exitTimerRef.current !== null) clearTimeout(exitTimerRef.current);
      if (enterTimerRef.current !== null) clearTimeout(enterTimerRef.current);
    };
  }, []);

  return (
    <>
      <CartResizeHandle
        cartExiting={cartExiting}
        cartEntering={cartEntering}
        isFullyHidden={isFullyHidden}
        startResize={startResize}
      />
      <CartPanelAside
        cartExiting={cartExiting}
        cartEntering={cartEntering}
        isFullyHidden={isFullyHidden}
        cartPanelRef={cartPanelRef}
        cartWidth={cartWidth}
        handleCartPanelKeyDown={handleCartPanelKeyDown}
        cartSwipe={cartSwipe}
      >
        <header className="pos-cart-header">
          <CartHeaderTitle
            activeWorkspace={activeWorkspace}
            lineCount={lines.length}
            deductionLocationName={deductionLocationName}
            sidebarOwnsTerminalActions={sidebarOwnsTerminalActions}
            handleDeductionBadgeClick={handleDeductionBadgeClick}
            deductionOverridden={deductionOverridden}
          />
          <CartShiftStatus
            shiftLoading={shiftLoading}
            shiftUnavailable={shiftUnavailable}
            activeShift={activeShift}
            shiftNow={shiftNow}
            sidebarOwnsTerminalActions={sidebarOwnsTerminalActions}
            handleCloseShiftClick={handleCloseShiftClick}
            handleOpenShiftClick={handleOpenShiftClick}
          />
          <CartTerminalActions
            sidebarOwnsTerminalActions={sidebarOwnsTerminalActions}
            isEnabled={isEnabled}
            setShowTables={setShowTables}
            setShowSalesHistory={setShowSalesHistory}
            setShowStockInquiry={setShowStockInquiry}
            onNavigate={onNavigate}
            handleOpenSettings={handleOpenSettings}
            handleLock={handleLock}
            onOpenCashDrawer={onOpenCashDrawer}
          />
        </header>

        {/* Area: Order context (active tab, order type, table/pax) */}
        <section className="pos-cart-order-context" aria-label={requiredLocalized(l10n, 'restaurant-setting-order-type')}>
          <CartActiveTabBanner
            activeOpenBillId={activeOpenBillId}
            showTableForOrder={showTableForOrder}
            tableNumber={tableNumber}
            customerName={customerName}
            onNewTab={() => {
              if (activeOpenBillId) {
                releaseLease(activeOpenBillId).catch(() => undefined);
              }
              resetCart();
              setTableNumber('');
              setCustomerName?.('');
              setActiveOpenBillId?.(null);
              // THE PARTY SIZE BELONGS TO THE TAB TOO. Round 99 added the
              // promotions line by comparing this handler against the HOLD path,
              // and that comparison also leaves guestCount behind: the hold path
              // clears it (usePosHeldCarts.ts:355) and so does the after-sale reset
              // (PosScreen.tsx:1035), while this handler did not.
              //
              // It is reachable and it is PERSISTED — the field renders for dine-in
              // and the hold path's deps show `guestCount` is read when saving. So
              // a leaked party size is saved onto the next order, against a table
              // the operator has already left.
              setGuestCount?.('');
              // PROMOTIONS BELONG TO THE TAB, SO THEY GO WITH IT.
              //
              // This handler cleared the lines, the table, the customer and the tab
              // id — but not the promotions, which are NOT cosmetic: they ride to
              // checkout as `promotionIds` (PosScreen.tsx:3633, re-measured 2026-12-31;
              // it was 2655 on 2026-12-26, 2574 on 2026-10-27, 2501 on 2026-10-19
              // and 2210 when the note was first written) and pre-select in the
              // promotions modal
              // (`initiallySelectedIds`, PosScreen.tsx:3699).
              // Starting a new tab after a discounted one therefore applied that
              // tab's discounts to the NEXT sale, with the cart empty and the banner
              // gone so nothing on screen invited a second look.
              //
              // The sibling reset is the reference and always cleared them: the hold
              // path calls `setAppliedPromotions([])` next to exactly these fields.
              // New Tab is the same reset with one line missing, and it had no test
              // at all, which is how the omission survived.
              setAppliedPromotions([]);
            }}
          />
          <CartTabConflictAlert
            activeOpenBillId={activeOpenBillId}
            tabConflict={tabConflict}
            onTakeover={() => {
              if (activeOpenBillId) forceTakeover(activeOpenBillId, tableNumber).catch(() => undefined);
            }}
          />
          <CartOrderContextBar
            orderTypePromptEnabled={orderTypePromptEnabled}
            setOrderType={setOrderType}
            orderType={orderType}
            orderTypeMenuOpen={orderTypeMenuOpen}
            orderTypeDropdownRef={orderTypeDropdownRef}
            orderTypeSwipe={orderTypeSwipe}
            onToggleOrderTypeMenu={() => setOrderTypeMenuOpen((previous) => !previous)}
            onCloseOrderTypeMenu={() => setOrderTypeMenuOpen(false)}
            onOrderTypePrev={handleOrderTypePrev}
            onOrderTypeNext={handleOrderTypeNext}
            showTableNumberSetting={showTableNumberSetting}
            activeWorkspace={activeWorkspace}
            tableNumber={tableNumber}
            setTableNumber={setTableNumber}
            isEnabled={isEnabled}
            setShowTables={setShowTables}
            guestCount={guestCount}
            setGuestCount={setGuestCount}
            guestCountEnabled={guestCountEnabled}
            customerName={customerName}
            setCustomerName={setCustomerName}
            customerNameEnabled={customerNameEnabled}
          />
          <CartShiftErrorBanner shiftErrorExit={shiftErrorExit} closeShiftError={closeShiftError} />
        </section>

        <CartCourseFiringArea
          lines={lines}
          activeWorkspace={activeWorkspace}
          courseFiringEnabled={courseFiringEnabled}
          fireCourse={fireCourse}
          fireAllCourses={fireAllCourses}
        />

        <CartLinesSection
          lines={lines}
          activeWorkspace={activeWorkspace}
          courseFiringEnabled={courseFiringEnabled}
          assignCourse={assignCourse}
          updateLineNote={updateLineNote}
          onEditModifiers={onEditModifiers}
          handleRemoveLine={handleRemoveLine}
          handleDecreaseQty={handleDecreaseQty}
          handleIncreaseQty={handleIncreaseQty}
          setCartLineRef={setCartLineRef}
          isManager={isManager}
          canOverridePrice={canOverridePrice}
          setOverrideTarget={setOverrideTarget}
          ensureCart={ensureCart}
          courseMenuLine={courseMenuLine}
          setCourseMenuLine={setCourseMenuLine}
          animatedUndoStack={animatedUndoStack}
          handleUndoRemove={handleUndoRemove}
          handleDismissUndo={handleDismissUndo}
        />

        <CartFooterArea
          lines={lines}
          subtotal={subtotal}
          discountPercent={discountPercent}
          discountLabel={discountLabel}
          discountAmount={discountAmount}
          showOptions={showOptions}
          setShowOptions={setShowOptions}
          showDiscountInput={showDiscountInput}
          setShowDiscountInput={setShowDiscountInput}
          setShowPromotions={setShowPromotions}
          appliedPromotions={appliedPromotions}
          setAppliedPromotions={setAppliedPromotions}
          discountInput={discountInput}
          setDiscountInput={setDiscountInput}
          discountName={discountName}
          setDiscountName={setDiscountName}
          handleApplyDiscount={handleApplyDiscount}
          handleClearDiscount={handleClearDiscount}
          tipPercent={tipPercent}
          setTipPercent={setTipPercent}
          tipAmount={tipAmount}
          serviceChargeEnabled={serviceChargeEnabled}
          serviceChargePercent={serviceChargePercent}
          serviceChargeAmount={serviceChargeAmount}
          setServiceCharge={setServiceCharge}
          cartTax={cartTax}
          taxEstimated={taxEstimated}
          taxState={taxState}
          retryTaxEstimate={retryTaxEstimate}
          activeShift={activeShift}
          shiftUnavailable={shiftUnavailable}
          handlePay={handlePay}
          addToast={addToast}
          setShowOpenBillInput={setShowOpenBillInput}
          setCartId={setCartId}
          deductionLocationIdRef={deductionLocationIdRef}
          setDeductionLocationName={setDeductionLocationName}
          setDeductionOverridden={setDeductionOverridden}
          resetCart={resetCart}
          tableNumber={tableNumber}
          orderType={orderType}
          customerName={customerName}
          activeOpenBillId={activeOpenBillId}
          handleOpenBill={handleOpenBill}
          saveTabEnabled={saveTabEnabled}
          printBillEnabled={printBillEnabled}
          handlePrintBill={handlePrintBill}
          splitBillEnabled={splitBillEnabled}
          setShowSplitBillModal={setShowSplitBillModal}
          hasUndispatchedItems={hasUndispatchedItems}
          sendingToKitchen={sendingToKitchen}
          handleSendToKitchen={handleSendToKitchen}
        />

        <CartOpenBillsBadge openBills={openBills} setShowOpenBills={setShowOpenBills} />

        <CartSplitBillModalSlot
          showSplitBillModal={showSplitBillModal}
          setShowSplitBillModal={setShowSplitBillModal}
          handleConfirmSplitBill={handleConfirmSplitBill}
          lines={lines}
          tableNumber={tableNumber}
          orderType={orderType}
        />
      </CartPanelAside>
    </>
  );
}

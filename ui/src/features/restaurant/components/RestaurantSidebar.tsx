// ── RestaurantSidebar component ──────────────────────────────────────────
//
// The docked sidebar panel containing the signed-in cashier's identity and the
// workspace/terminal operations (shift open/close, deduction override, table
// management, sales history, kitchen display, lock terminal, exit terminal).
// Slides in from the left and docks to the layout, hiding the cart panel when
// open.
//
// Invariants:
// - Exit animation plays smoothly on close without unmount flashes.
// - Escape key closes the sidebar and returns focus to the trigger button.
// - ArrowUp/Down/Home/End rove across the action buttons, not the avatar.
// - Actions close the sidebar upon execution.
//
// The rows carry no colour and no selected state on purpose: every row fires a
// handler and closes the panel, so nothing here is ever "current". The one
// emphasised element is the avatar, and it is emphasised by being a photo.

import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Localized } from '@/components/Localized';
import { ProductThumb } from '@/components/ProductThumb';
import { useLocalization } from '@fluent/react';
import { animDuration } from '@/utils/animation';
import { hueFromName } from '@/utils/color';
import { useWorkspaceNav } from '@/hooks/useWorkspaceNav';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { formatDisplayVersion } from '@/build-id';
import { useAuth } from '@/contexts/AuthContext';
import { isRovingKey, computeRovingIndex } from './sidebarLogic';
import { RestaurantShortcutsHelp } from './RestaurantShortcutsHelp';
import { hasGrantedPermission } from '@/registries/page-registry';

/** The signed-in cashier, as the sidebar header shows them. */
export interface RestaurantSidebarProfile {
  /** Display name from the auth session. */
  displayName: string;
  /** Role name as stored, e.g. `cashier`. */
  roleName: string;
  /** Content-addressed avatar hash, or null for the initials fallback. */
  avatarHash: string | null;
}

export interface RestaurantSidebarActions {
  /** Shift lookup in flight: no shift row at all. */
  shiftLoading: boolean;
  hasActiveShift: boolean;
  onOpenShift: () => void;
  onCloseShift: () => void;
  /** Locked deduction location; null = not deducting, so no row. */
  deductionLocationName: string | null;
  deductionOverridden: boolean;
  onOverrideDeduction: () => void;
  /** Table Management is feature-gated: render-and-hide is not an option. */
  showTables: boolean;
  onOpenTables: () => void;
  onOpenHistory: () => void;
  /**
   * Whether the Kitchen Display row is reachable for this user.
   *
   * KDS access is a feature/route ENTITLEMENT, not a role, so a disabled row with
   * a "Manager+" badge would mislabel the reason. It is hidden instead, matching
   * `showTables` — and for the same cause: the host decides before render, because
   * a click-time answer cannot hide a row that is already on screen. Without this
   * the row silently no-opped or bounced the user to Products (F7).
   */
  showKitchenDisplay: boolean;
  onOpenKitchenDisplay: () => void;
  /** Full-page configuration sub-screens */
  onOpenMenuEditor?: () => void;
  onOpenReceipts?: () => void;
  onOpenPayments?: () => void;
  onOpenSettings?: () => void;
  /** Open cash drawer manually */
  onOpenCashDrawer?: () => void;
  /** Request exit from workspace; handled by host to check shifts. */
  onRequestExit?: () => void;
}

/** Keyboard glyph for the shortcut-help row. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function KeyboardGlyph() {
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={2}
      strokeLinecap="round"
      strokeLinejoin="round"
      width={18}
      height={18}
      aria-hidden="true"
      focusable="false"
      style={{ pointerEvents: 'none' }}
    >
      <rect x="2" y="6" width="20" height="12" rx="2" />
      <path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M8 14h8" />
    </svg>
  );
}

export interface RestaurantSidebarProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sidebarRef: React.RefObject<HTMLDivElement | null>;
  container?: HTMLElement | null | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  cartActions?: RestaurantSidebarActions | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  onRequestExit?: (() => void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  triggerRef?: React.RefObject<HTMLButtonElement | null> | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  /** Cashier identity for the header. Absent = no header block. */
  profile?: RestaurantSidebarProfile | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  /**
   * Opens the photo picker. Absent = the avatar renders as a static tile, so a
   * host with no upload path does not get a button that does nothing.
   */
  onChangePhoto?: (() => void) | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  /** Override manager permissions (defaults to useAuth().isManager). */
  isManager?: boolean | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
}

// ── Row glyphs ─────────────────────────────────────────────────────────
//
// Inline rather than imported: the repo has no general icon set, only the
// domain-specific RoleIcon and WorkspaceIcon. Every glyph is decorative — the
// row's accessible name comes from the button's aria-label — so they are
// hidden from the accessibility tree and take their colour from the tile.

const GLYPH = {
  viewBox: '0 0 24 24',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 2,
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const,
  width: 18,
  height: 18,
  'aria-hidden': true,
  style: { pointerEvents: 'none' as const },
};

const ShiftGlyph = () => (
  <svg {...GLYPH}>
    <circle cx="12" cy="12" r="9" />
    <path d="M12 7v5l3 2" />
  </svg>
);

const TablesGlyph = () => (
  <svg {...GLYPH}>
    <path d="M4 8h16M4 8l1-3h14l1 3M5 8v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8" />
  </svg>
);

const HistoryGlyph = () => (
  <svg {...GLYPH}>
    <path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1" />
    <path d="M3 4v4h4" />
    <path d="M12 8v4l3 2" />
  </svg>
);

const KitchenGlyph = () => (
  <svg {...GLYPH}>
    <rect x="3" y="4" width="18" height="12" rx="2" />
    <path d="M8 20h8" />
  </svg>
);

const LockGlyph = () => (
  <svg {...GLYPH}>
    <rect x="4" y="10" width="16" height="11" rx="2" />
    <path d="M8 10V7a4 4 0 0 1 8 0v3" />
  </svg>
);

const LockSmallGlyph = () => (
  <svg {...GLYPH} width={12} height={12}>
    <rect x="4" y="10" width="16" height="11" rx="2" />
    <path d="M8 10V7a4 4 0 0 1 8 0v3" />
  </svg>
);

const MenuEditorGlyph = () => (
  <svg {...GLYPH}>
    <path d="M4 3h11l5 5v13a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1Z" />
    <path d="M14 3v6h6" />
    <path d="M8 13h8M8 17h5" />
  </svg>
);

const ReceiptGlyph = () => (
  <svg {...GLYPH}>
    <path d="M4 2v20l2-1 2 1 2-1 2 1 2-1 2 1 2-1 2 1V2l-2 1-2-1-2 1-2-1-2 1-2-1-2 1Z" />
    <path d="M8 7h8M8 11h8M8 15h5" />
  </svg>
);

const PaymentGlyph = () => (
  <svg {...GLYPH}>
    <rect x="2" y="5" width="20" height="14" rx="2" />
    <line x1="2" y1="10" x2="22" y2="10" />
  </svg>
);

const SettingsGlyph = () => (
  <svg {...GLYPH}>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
  </svg>
);

const ExitGlyph = () => (
  <svg {...GLYPH}>
    <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
    <path d="M16 17l5-5-5-5" />
    <path d="M21 12H9" />
  </svg>
);

const DeductionGlyph = () => (
  <svg {...GLYPH} width={14} height={14}>
    <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
    <path d="M7 11V7a5 5 0 0 1 10 0v4" />
  </svg>
);

const DrawerGlyph = () => (
  <svg {...GLYPH}>
    <rect x="2" y="4" width="20" height="16" rx="2" />
    <line x1="2" y1="12" x2="22" y2="12" />
    <circle cx="12" cy="16" r="1.5" />
  </svg>
);

/**
 * A row's icon tile. `aria-hidden` because the button already carries the
 * accessible name, and a glyph announced twice is noise.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function Tile({ children }: { children: React.ReactNode }) {
  return (
    <span className="restaurant-sidebar-tile" aria-hidden="true">
      {children}
    </span>
  );
}

type SidebarRowKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>) => void;

interface SidebarProfileHeaderProps {
  profile: RestaurantSidebarProfile | undefined;
  onChangePhoto: (() => void) | undefined;
}

const SidebarProfileHeader = ({ profile, onChangePhoto }: SidebarProfileHeaderProps) => {
  const { l10n } = useLocalization();
  if (!profile) return null;
  const avatar = (
    <ProductThumb
      hash={profile.avatarHash}
      name={profile.displayName}
      size={48}
      shape="circle"
      lazy={false}
      hue={hueFromName(profile.displayName)}
    />
  );
  return (
    <>
      <header className="restaurant-sidebar-profile">
        {onChangePhoto ? (
          <button
            type="button"
            className="restaurant-sidebar-avatar restaurant-sidebar-avatar--button"
            onClick={onChangePhoto}
            aria-label={l10n.getString('restaurant-avatar-edit-aria', { name: profile.displayName })}
          >
            {avatar}
          </button>
        ) : (
          <span className="restaurant-sidebar-avatar">{avatar}</span>
        )}
        <div className="restaurant-sidebar-identity">
          <span className="restaurant-sidebar-name">{profile.displayName}</span>
          <span className="restaurant-sidebar-role">{profile.roleName}</span>
        </div>
      </header>
      <div className="restaurant-sidebar-divider" role="separator" />
    </>
  );
};

interface ManagerGateBadgeProps {
  effectiveIsManager: boolean;
  gateBlockedByPermission: boolean;
}

const ManagerGateBadge = ({ effectiveIsManager, gateBlockedByPermission }: ManagerGateBadgeProps) => {
  if (effectiveIsManager) return null;
  return (
    <span className="restaurant-sidebar-badge-manager">
      <LockSmallGlyph />
      <Localized id={gateBlockedByPermission ? 'restaurant-permission-required' : 'restaurant-manager-required'}>
        <span>{gateBlockedByPermission ? 'Needs permission' : 'Manager+'}</span>
      </Localized>
    </span>
  );
};

interface ManagerSidebarRowProps extends ManagerGateBadgeProps {
  labelKey: string;
  labelFallback: string;
  testId: string;
  glyph: React.ReactNode;
  onKeyDown: SidebarRowKeyDown;
  onActivate: () => void;
}

/** A manager-gated row: disabled (with the gate badge) for non-managers, so
 *  a non-manager click can never reach the handler; no guard is needed. */
const ManagerSidebarRow = (props: ManagerSidebarRowProps) => {
  const { l10n } = useLocalization();
  return (
    <button
      type="button"
      className={`restaurant-sidebar-item${!props.effectiveIsManager ? ' restaurant-sidebar-item--disabled' : ''}`}
      disabled={!props.effectiveIsManager}
      onKeyDown={props.onKeyDown}
      aria-label={l10n.getString(props.labelKey)}
      data-testid={props.testId}
      onClick={props.onActivate}
    >
      <Tile>
        {props.glyph}
      </Tile>
      <Localized id={props.labelKey}><span>{props.labelFallback}</span></Localized>
      <ManagerGateBadge
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
      />
    </button>
  );
};

interface CartActionRowsProps extends ManagerGateBadgeProps {
  cartActions: RestaurantSidebarActions | undefined;
  onKeyDown: SidebarRowKeyDown;
  onClose: () => void;
}

interface CartActionRowProps {
  cartActions: RestaurantSidebarActions;
  onKeyDown: SidebarRowKeyDown;
  onClose: () => void;
}

const DeductionSidebarRow = ({ cartActions, onKeyDown, onClose }: CartActionRowProps) => {
  const { l10n } = useLocalization();
  if (!cartActions.deductionLocationName) return null;
  return (
    <button
      type="button"
      className="restaurant-sidebar-item"
      onKeyDown={onKeyDown}
      aria-label={l10n.getString('pos-cart-deduction-badge-aria', { name: cartActions.deductionLocationName })}
      onClick={() => { cartActions.onOverrideDeduction(); onClose(); }}
    >
      <Tile>
        <DeductionGlyph />
      </Tile>
      <Localized id="pos-cart-deducting-label" vars={{ name: cartActions.deductionLocationName }}>
        <span>Deducting: {cartActions.deductionLocationName}</span>
      </Localized>
      {cartActions.deductionOverridden && (
        <span className="restaurant-sidebar-override" data-testid="restaurant-sidebar-deduction-override">
          {' '}(Override)
        </span>
      )}
    </button>
  );
};

const ShiftSidebarRow = ({ cartActions, onKeyDown, onClose }: CartActionRowProps) => {
  const { l10n } = useLocalization();
  if (cartActions.shiftLoading) return null;
  return cartActions.hasActiveShift ? (
    <button
      type="button"
      className="restaurant-sidebar-item"
      onKeyDown={onKeyDown}
      aria-label={l10n.getString('pos-shift-close-aria')}
      onClick={() => { cartActions.onCloseShift(); onClose(); }}
      data-testid="restaurant-sidebar-close-shift"
    >
      <Tile>
        <ShiftGlyph />
      </Tile>
      <Localized id="pos-shift-close-aria"><span>Close current shift</span></Localized>
    </button>
  ) : (
    <button
      type="button"
      className="restaurant-sidebar-item"
      onKeyDown={onKeyDown}
      aria-label={l10n.getString('pos-shift-open-aria')}
      onClick={() => { cartActions.onOpenShift(); onClose(); }}
      data-testid="restaurant-sidebar-open-shift"
    >
      <Tile>
        <ShiftGlyph />
      </Tile>
      <Localized id="pos-shift-open-aria"><span>Open a new shift</span></Localized>
    </button>
  );
};

interface SimpleSidebarRowProps {
  show: boolean;
  labelKey: string;
  labelFallback: string;
  testId: string | undefined;
  glyph: React.ReactNode;
  onKeyDown: SidebarRowKeyDown;
  onActivate: () => void;
}

const SimpleSidebarRow = (props: SimpleSidebarRowProps) => {
  const { l10n } = useLocalization();
  if (!props.show) return null;
  return (
    <button
      type="button"
      className="restaurant-sidebar-item"
      onKeyDown={props.onKeyDown}
      aria-label={l10n.getString(props.labelKey)}
      onClick={props.onActivate}
      data-testid={props.testId}
    >
      <Tile>
        {props.glyph}
      </Tile>
      <Localized id={props.labelKey}><span>{props.labelFallback}</span></Localized>
    </button>
  );
};

const CartActionRows = (props: CartActionRowsProps) => {
  const { cartActions, onKeyDown, onClose } = props;
  if (!cartActions) return null;
  const activateAndClose = (action: (() => void) | undefined) => () => {
    action?.();
    onClose();
  };
  return (
    <>
      <DeductionSidebarRow cartActions={cartActions} onKeyDown={onKeyDown} onClose={onClose} />
      <ShiftSidebarRow cartActions={cartActions} onKeyDown={onKeyDown} onClose={onClose} />
      <SimpleSidebarRow
        show={cartActions.showTables}
        labelKey="tables-title"
        labelFallback="Table Management"
        testId="restaurant-sidebar-tables"
        glyph={<TablesGlyph />}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenTables)}
      />
      <SimpleSidebarRow
        show
        labelKey="retail-fn-history"
        labelFallback="History"
        testId="restaurant-sidebar-history"
        glyph={<HistoryGlyph />}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenHistory)}
      />
      <SimpleSidebarRow
        show={cartActions.showKitchenDisplay}
        labelKey="kds-title"
        labelFallback="Kitchen Display"
        testId="restaurant-sidebar-kds"
        glyph={<KitchenGlyph />}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenKitchenDisplay)}
      />
      <ManagerSidebarRow
        labelKey="restaurant-sidebar-menu-editor"
        labelFallback="Menu Editor"
        testId="restaurant-sidebar-menu-editor"
        glyph={<MenuEditorGlyph />}
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenMenuEditor)}
      />
      <ManagerSidebarRow
        labelKey="restaurant-sidebar-receipts"
        labelFallback="Receipts"
        testId="restaurant-sidebar-receipts"
        glyph={<ReceiptGlyph />}
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenReceipts)}
      />
      <ManagerSidebarRow
        labelKey="restaurant-sidebar-payments"
        labelFallback="Payments"
        testId="restaurant-sidebar-payments"
        glyph={<PaymentGlyph />}
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenPayments)}
      />
      <ManagerSidebarRow
        labelKey="restaurant-sidebar-settings"
        labelFallback="Settings"
        testId="restaurant-sidebar-settings"
        glyph={<SettingsGlyph />}
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenSettings)}
      />
      <SimpleSidebarRow
        show={Boolean(cartActions.onOpenCashDrawer)}
        labelKey="pos-cart-open-drawer"
        labelFallback="Open Cash Drawer"
        testId={undefined}
        glyph={<DrawerGlyph />}
        onKeyDown={onKeyDown}
        onActivate={activateAndClose(cartActions.onOpenCashDrawer)}
      />
      <div className="restaurant-sidebar-divider" role="separator" />
    </>
  );
};

interface SidebarFooterRowsProps {
  showShortcuts: boolean;
  onToggleShortcuts: () => void;
  onCloseShortcuts: () => void;
  onLockTerminal: () => void;
  onExitTerminal: () => void;
  onKeyDown: SidebarRowKeyDown;
  currentVersion: ReturnType<typeof useVersionStatus>['currentVersion'];
  buildId: ReturnType<typeof useVersionStatus>['buildId'];
}

const SidebarFooterRows = (props: SidebarFooterRowsProps) => {
  const { l10n } = useLocalization();
  return (
    <>
      {/* ── Keyboard shortcuts ───────────────────────────────────────────
          The five restaurant bindings had no discoverability surface at all:
          `restaurantShortcuts.ts` declared them and both locale bundles carried
          their labels, but nothing rendered a `labelId` (grep
          `restaurant-shortcut-` returned the manifest and the locales only).
          The keys worked and their documentation was unreachable. Retail solves
          this with a `?` overlay; here the list lives in the sidebar, which is
          already the panel a waiter opens to find operations. */}
      <button
        type="button"
        className="restaurant-sidebar-item"
        onKeyDown={props.onKeyDown}
        aria-label={l10n.getString('restaurant-shortcuts-help-title')}
        aria-expanded={props.showShortcuts}
        data-testid="restaurant-sidebar-shortcuts"
        onClick={props.onToggleShortcuts}
      >
        <Tile>
          <KeyboardGlyph />
        </Tile>
        <Localized id="restaurant-shortcuts-help-title">
          <span>Keyboard shortcuts</span>
        </Localized>
      </button>
      {props.showShortcuts && (
        <RestaurantShortcutsHelp onClose={props.onCloseShortcuts} />
      )}
      <button
        type="button"
        className="restaurant-sidebar-item"
        onKeyDown={props.onKeyDown}
        aria-label={l10n.getString('restaurant-lock-terminal')}
        onClick={props.onLockTerminal}
      >
        <Tile>
          <LockGlyph />
        </Tile>
        <Localized id="restaurant-lock-terminal"><span>Lock Terminal</span></Localized>
      </button>
      <button
        type="button"
        className="restaurant-sidebar-item"
        onKeyDown={props.onKeyDown}
        aria-label={l10n.getString('restaurant-exit-terminal')}
        onClick={props.onExitTerminal}
      >
        <Tile>
          <ExitGlyph />
        </Tile>
        <Localized id="restaurant-exit-terminal"><span>Exit Terminal</span></Localized>
      </button>
      {/* Mirrors the login screen's bottom-left: the one place in this panel that
          names the product. `margin-top: auto` pins it to the foot of the flex
          column, so it sits flush with the bottom when the rows do not fill the
          panel and scrolls with them when they do. */}
      <footer className="restaurant-sidebar-footer">
        <span className="restaurant-sidebar-version">{formatDisplayVersion(props.currentVersion, null, props.buildId)}</span>
        <Localized id="restaurant-sidebar-copyright">
          <span className="restaurant-sidebar-copyright">
            &copy; 2026 kasir.mu. All rights reserved.
          </span>
        </Localized>
      </footer>
    </>
  );
};

type SidebarSession = ReturnType<typeof useAuth>['session'];

/** The session's granted permissions are authoritative when present
 *  (wildcard-aware via `hasGrantedPermission`, which handles the Owner
 *  preset's `["*"]`); an older session shape without a grant list falls back
 *  to the role, so a session that cannot answer is not silently locked out. */
const sidebarCanEditSettings = (
  session: SidebarSession,
  isManagerProp: boolean | undefined,
  authIsManager: boolean,
): boolean =>
  session?.permissions !== undefined
    ? hasGrantedPermission(session.permissions, 'settings:edit')
    : (isManagerProp ?? authIsManager);

/** True exactly when the session answered the permission question, so a
 *  disabled manager row carries the permission wording instead of "Manager+"
 *  (which would mislabel a Manager-role user blocked by a narrowed grant). */
const sidebarGateBlockedByPermission = (
  session: SidebarSession,
  isManagerProp: boolean | undefined,
): boolean => isManagerProp === undefined && session?.permissions !== undefined;

const sidebarNextExiting = (
  open: boolean,
  prevOpen: boolean,
  wasEverOpen: boolean,
): boolean | null => {
  if (prevOpen === open) return null;
  if (!open && wasEverOpen) return true;
  if (open) return false;
  return null;
};

/** Exit-animation state for the sliding panel: adjusts synchronously during
 *  render when `open` flips true -> false, avoiding a 1-frame unmount gap
 *  where the sidebar disappears before exiting begins. */
const useSidebarExitAnimation = (open: boolean): boolean => {
  const [prevOpen, setPrevOpen] = useState(open);
  const [exiting, setExiting] = useState(false);
  const exitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const wasEverOpenRef = useRef(open);

  if (open) {
    wasEverOpenRef.current = true;
  }

  const nextExiting = sidebarNextExiting(open, prevOpen, wasEverOpenRef.current);
  if (prevOpen !== open) setPrevOpen(open);
  if (nextExiting !== null) setExiting(nextExiting);

  useEffect(() => {
    if (!exiting) {
      // No stale timer to clear here: `exitTimerRef.current` is nulled either
      // by the timer callback (before it calls setExiting(false)) or by the
      // effect's own cleanup on transition, so it is always null by the time
      // `exiting` is false.
      return undefined;
    }
    exitTimerRef.current = setTimeout(() => {
      setExiting(false);
      exitTimerRef.current = null;
    }, animDuration(300));
    return () => {
      if (exitTimerRef.current !== null) {
        clearTimeout(exitTimerRef.current);
        exitTimerRef.current = null;
      }
    };
  }, [exiting]);

  return exiting;
};

interface SidebarAsideProps {
  sidebarRef: RestaurantSidebarProps['sidebarRef'];
  exiting: boolean;
  profile: RestaurantSidebarProps['profile'];
  onChangePhoto: RestaurantSidebarProps['onChangePhoto'];
  cartActions: RestaurantSidebarProps['cartActions'];
  effectiveIsManager: boolean;
  gateBlockedByPermission: boolean;
  showShortcuts: boolean;
  onToggleShortcuts: () => void;
  onCloseShortcuts: () => void;
  onLockTerminal: () => void;
  onExitTerminal: () => void;
  onKeyDown: SidebarRowKeyDown;
  onClose: () => void;
  currentVersion: string;
  buildId: string;
}

const SidebarAside = (props: SidebarAsideProps) => {
  const { l10n } = useLocalization();
  return (
    <aside
      ref={props.sidebarRef}
      id="restaurant-sidebar-panel"
      className={`restaurant-sidebar${props.exiting ? ' restaurant-sidebar--exiting' : ''}`}
      role="region"
      tabIndex={-1}
      aria-label={l10n.getString('restaurant-sidebar-toggle-aria')}
    >
      <SidebarProfileHeader profile={props.profile} onChangePhoto={props.onChangePhoto} />
      <CartActionRows
        cartActions={props.cartActions}
        effectiveIsManager={props.effectiveIsManager}
        gateBlockedByPermission={props.gateBlockedByPermission}
        onKeyDown={props.onKeyDown}
        onClose={props.onClose}
      />
      <SidebarFooterRows
        showShortcuts={props.showShortcuts}
        onToggleShortcuts={props.onToggleShortcuts}
        onCloseShortcuts={props.onCloseShortcuts}
        onLockTerminal={props.onLockTerminal}
        onExitTerminal={props.onExitTerminal}
        onKeyDown={props.onKeyDown}
        currentVersion={props.currentVersion}
        buildId={props.buildId}
      />
    </aside>
  );
};

// skipcq: JS-0067 -- ES module scope, not the global scope
export function RestaurantSidebar({
  open,
  onOpenChange,
  sidebarRef,
  container,
  cartActions,
  onRequestExit,
  triggerRef,
  profile,
  onChangePhoto,
  isManager: isManagerProp,
}: RestaurantSidebarProps) {
  const { isManager: authIsManager, session } = useAuth();

  // F8: the manager rows (Menu Editor / Receipts / Payments / Settings) all write
  // through commands that enforce `permissions::SETTINGS_EDIT` on the backend —
  // e.g. `kasirmu-bridge/src/settings.rs` on every settings write. Gating them on
  // the ROLE alone let a user whose role is "manager" but whose grant omits
  // `settings:edit` reach a control whose save is then refused at the IPC
  // boundary: an enabled button that always errors.
  //
  // The check now mirrors the backend: when the session carries granted keys, the
  // PERMISSION is authoritative (wildcard-aware via `hasGrantedPermission`, which
  // handles the Owner preset's `["*"]`). When it carries none — an older session
  // shape — it falls back to the role, so a session that cannot answer the
  // question is not silently locked out. That is exactly `passesGate`'s contract.
  //
  // ⚠️ THE SESSION'S PERMISSION LIST OUTRANKS `isManagerProp`, and that order was the
  // fix — the prop used to win outright, which made everything above inert in the
  // real app.
  //
  // `PosScreen.tsx:1239` supplies `isManager={isManager}` from `useAuth()`, whose
  // `isManager` is a pure ROLE check (AuthContext.tsx:176-182, owner/admin/manager,
  // no permission awareness). Because that prop took precedence, production never
  // reached the permission branch at all: a "manager" role whose grant omits
  // `settings:edit` still got enabled rows whose saves are refused at the IPC
  // boundary — exactly the F8 defect, still live behind a fixed-looking gate.
  //
  // The prop is now the FALLBACK rather than the override. It is still the right
  // answer when the session carries no grant list, because then the role is the
  // only thing anyone can consult. (This also corrects the old note here, which
  // said the prop was kept for "workspace-card and inspector hosts": grepping
  // `RestaurantSidebar` shows `RestaurantMenu` is its only host and `PosScreen` the
  // only host of THAT, so no such caller exists.)
  const effectiveIsManager = sidebarCanEditSettings(session, isManagerProp, authIsManager);
  const gateBlockedByPermission = sidebarGateBlockedByPermission(session, isManagerProp);
  // The live app version, from the ONE shared probe (`StatusBar` reads the same
  // singleton, so this adds no second updater check). Not a hardcoded string:
  // the login footer's `v0.0.39` is already duplicated in three files.
  const { currentVersion, buildId } = useVersionStatus();
  const { goToWorkspacePicker } = useWorkspaceNav();
  const sidebarWasOpenRef = useRef(false);
  const sidebarOpenedWithKeyboardRef = useRef(false);

  // The keyboard-shortcut help is INLINE panel state, not a route: it renders
  // above the rows inside this aside so it inherits the sidebar's own focus trap
  // and Escape handling rather than opening a second dialog to fight them.
  const [showShortcuts, setShowShortcuts] = useState(false);
  const exiting = useSidebarExitAnimation(open);

  // Focus management: move focus into the sidebar on open, restore on close.
  // The first ROW is focused, not the first button: the header's avatar button
  // is a distinct control and sits outside the roving list, so landing on it
  // would leave ArrowUp resolving against the wrong index.
  useEffect(() => {
    if (open) {
      const panel = sidebarRef.current;
      if (panel) {
        const items = panel.querySelectorAll<HTMLButtonElement>('button.restaurant-sidebar-item');
        (items[0] ?? panel.querySelector<HTMLButtonElement>('button'))?.focus();
      }
    } else if (sidebarWasOpenRef.current && sidebarOpenedWithKeyboardRef.current) {
      triggerRef?.current?.focus();
    }
    sidebarWasOpenRef.current = open;
  }, [open, sidebarRef, triggerRef]);

  // Close sidebar on Escape before global shortcuts can handle it.
  //
  // UNWIND THE INNERMOST LAYER FIRST. This listener is on `document`, so it
  // fires wherever focus sits inside the panel — including on the shortcut-help
  // list, which is opened FROM the sidebar. Escape is the key a user presses to
  // dismiss the thing they just opened, so handling it as "close the sidebar"
  // threw away the whole panel (and the cashier's place in the POS) instead of
  // the sub-panel. Measured: with the help open, Escape left it mounted AND
  // called `onOpenChange(false)`.
  //
  // Same rule the commerce surfaces already follow — `PosScreen`'s Escape closes
  // the split-bill dialog and leaves the sale view up.
  useEffect(() => {
    if (!open) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      if (showShortcuts) {
        // The inner layer consumes this press; the sidebar stays open.
        setShowShortcuts(false);
        return;
      }
      sidebarOpenedWithKeyboardRef.current = true;
      onOpenChange(false);
    };
    document.addEventListener('keydown', handler);
    return () => document.removeEventListener('keydown', handler);
  }, [open, onOpenChange, showShortcuts]);

  // Close sidebar on click outside, EXCEPT on trigger or inside the sidebar
  useEffect(() => {
    if (!open) return;
    const handler = (e: MouseEvent) => {
      if (triggerRef?.current?.contains(e.target as Node)) return;
      if (sidebarRef.current?.contains(e.target as Node)) return;
      onOpenChange(false);
    };
    document.addEventListener('mousedown', handler);
    return () => document.removeEventListener('mousedown', handler);
  }, [open, onOpenChange, sidebarRef, triggerRef]);

  const handleSidebarKeyDown = useCallback((e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (!isRovingKey(e.key)) return;
    const items = Array.from(
      sidebarRef.current?.querySelectorAll<HTMLButtonElement>('button.restaurant-sidebar-item') ?? [],
    );
    // `computeRovingIndex` returns `null` for an empty row list (the
    // empty-tablist case, unit-tested at the pure-logic layer) — then
    // `next ?? -1` points past the list, `items[-1]` is `undefined`, and
    // `?.focus()` skips it. No branch is needed here.
    const next = computeRovingIndex(items.indexOf(e.currentTarget), items.length, e.key);
    e.preventDefault();
    items[next ?? -1]?.focus();
  }, [sidebarRef]);

  const closeSidebar = () => onOpenChange(false);

  const handleExitTerminal = () => {
    if (cartActions?.onRequestExit) {
      cartActions.onRequestExit();
    } else if (onRequestExit) {
      onRequestExit();
    } else {
      goToWorkspacePicker();
    }
    onOpenChange(false);
  };

  const asideContent = (
    <SidebarAside
      sidebarRef={sidebarRef}
      exiting={exiting}
      profile={profile}
      onChangePhoto={onChangePhoto}
      cartActions={cartActions}
      effectiveIsManager={effectiveIsManager}
      gateBlockedByPermission={gateBlockedByPermission}
      showShortcuts={showShortcuts}
      onToggleShortcuts={() => setShowShortcuts((visible) => !visible)}
      onCloseShortcuts={() => setShowShortcuts(false)}
      onLockTerminal={() => {
        window.dispatchEvent(new CustomEvent('app:lock'));
        onOpenChange(false);
      }}
      onExitTerminal={handleExitTerminal}
      onKeyDown={handleSidebarKeyDown}
      onClose={closeSidebar}
      currentVersion={currentVersion}
      buildId={buildId}
    />
  );

  if (!open && !exiting) return null;
  return container ? createPortal(asideContent, container) : asideContent;
}

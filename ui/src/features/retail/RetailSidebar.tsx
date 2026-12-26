// ── RetailSidebar component ──────────────────────────────────────────────
//
// The docked left sidebar for the Store POS. Mirrors the Restaurant POS
// sidebar: a floating elevated panel over the product area holding the
// signed-in cashier's identity and the terminal operations (shift open/close,
// history, customers, stock, tables, kitchen display, options, shortcuts,
// lock and exit). It slides in from the left and docks to the product panel,
// pushing the product grid right while the cart stays put.
//
// Invariants:
// - Exit animation plays smoothly on close without unmount flashes.
// - Escape closes the sidebar and returns focus to the trigger button.
// - ArrowUp/Down/Home/End rove across the action buttons.
// - Actions close the sidebar upon execution.

import { useCallback, useEffect, useRef, useState } from 'react';
import type { RefObject } from 'react';
import { Localized } from '@/components/Localized';
import { useLocalization } from '@fluent/react';
import { animDuration } from '@/utils/animation';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { formatDisplayVersion } from '@/build-id';

/** The signed-in cashier, as the sidebar header shows them. */
export interface RetailSidebarProfile {
  /** Display name from the auth session. */
  displayName: string;
  /** Role name as stored, e.g. `cashier`. */
  roleName: string;
}

export interface RetailSidebarActions {
  /** Shift lookup in flight: no shift row at all. */
  shiftLoading: boolean;
  hasActiveShift: boolean;
  onOpenShift: () => void;
  onCloseShift: () => void;
  onOpenHistory: () => void;
  onOpenCustomers: () => void;
  onOpenStock: () => void;
  /** Table Management is feature-gated: render-and-hide is not an option. */
  showTables: boolean;
  onOpenTables: () => void;
  /** KDS access is an entitlement: hidden when unreachable. */
  showKitchenDisplay: boolean;
  onOpenKitchenDisplay: () => void;
  onOpenOptions: () => void;
  onOpenShortcuts: () => void;
  /** Exit from workspace; handled by host. */
  onRequestExit: () => void;
}

export interface RetailSidebarProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  sidebarRef: RefObject<HTMLDivElement | null>;
  triggerRef?: RefObject<HTMLButtonElement | null> | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  actions?: RetailSidebarActions | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
  /** Cashier identity for the header. Absent = no header block. */
  profile?: RetailSidebarProfile | undefined; // skipcq: JS-T1001 -- exactOptionalPropertyTypes: callers pass explicit undefined
}

// ── Roving keyboard navigation ─────────────────────────────────────────
// Same contract as the restaurant sidebar's sidebarLogic helpers: ArrowDown /
// ArrowUp wrap around the rows, Home/End jump to the first/last row.

type RovingKey = 'ArrowDown' | 'ArrowUp' | 'Home' | 'End';

const ROVING_KEYS: readonly RovingKey[] = ['ArrowDown', 'ArrowUp', 'Home', 'End'];

// skipcq: JS-0067 -- ES module scope, not the global scope
function isRovingKey(key: string): key is RovingKey {
  return (ROVING_KEYS as readonly string[]).includes(key);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function computeRovingIndex(current: number, count: number, key: RovingKey): number | null {
  if (count <= 0) return null;
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  if (key === 'ArrowDown') return (current + 1) % count;
  return (current - 1 + count) % count;
}

// ── Row glyphs ─────────────────────────────────────────────────────────
// Every glyph is decorative — the row's accessible name comes from the
// button's aria-label — so it is hidden from the accessibility tree.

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

const HistoryGlyph = () => (
  <svg {...GLYPH}>
    <path d="M3.5 12a8.5 8.5 0 1 0 2.6-6.1" />
    <path d="M3 4v4h4" />
    <path d="M12 8v4l3 2" />
  </svg>
);

const CustomersGlyph = () => (
  <svg {...GLYPH}>
    <circle cx="9" cy="8" r="3.5" />
    <path d="M2.5 20a6.5 6.5 0 0 1 13 0" />
    <path d="M16 4.5a3.5 3.5 0 0 1 0 7" />
    <path d="M17.5 14.5a6.5 6.5 0 0 1 4 5.5" />
  </svg>
);

const StockGlyph = () => (
  <svg {...GLYPH}>
    <path d="M21 8 12 3 3 8l9 5 9-5Z" />
    <path d="M3 8v8l9 5 9-5V8" />
    <path d="M12 13v8" />
  </svg>
);

const TablesGlyph = () => (
  <svg {...GLYPH}>
    <path d="M4 8h16M4 8l1-3h14l1 3M5 8v10a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1V8" />
  </svg>
);

const KitchenGlyph = () => (
  <svg {...GLYPH}>
    <rect x="3" y="4" width="18" height="12" rx="2" />
    <path d="M8 20h8" />
  </svg>
);

const OptionsGlyph = () => (
  <svg {...GLYPH}>
    <circle cx="12" cy="12" r="3" />
    <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1 0 2.83 2 2 0 0 1-2.83 0l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-2 2 2 2 0 0 1-2-2v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83 0 2 2 0 0 1 0-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1-2-2 2 2 0 0 1 2-2h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 0-2.83 2 2 0 0 1 2.83 0l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 2-2 2 2 0 0 1 2 2v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 0 2 2 0 0 1 0 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 2 2 2 2 0 0 1-2 2h-.09a1.65 1.65 0 0 0-1.51 1z" />
  </svg>
);

const KeyboardGlyph = () => (
  <svg {...GLYPH}>
    <rect x="2" y="6" width="20" height="12" rx="2" />
    <path d="M6 10h.01M10 10h.01M14 10h.01M18 10h.01M8 14h8" />
  </svg>
);

const LockGlyph = () => (
  <svg {...GLYPH}>
    <rect x="4" y="10" width="16" height="11" rx="2" />
    <path d="M8 10V7a4 4 0 0 1 8 0v3" />
  </svg>
);

const ExitGlyph = () => (
  <svg {...GLYPH}>
    <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
    <path d="M16 17l5-5-5-5" />
    <path d="M21 12H9" />
  </svg>
);

/** A row's icon tile. `aria-hidden` because the button already carries the accessible name. */
// skipcq: JS-0067 -- ES module scope, not the global scope
function Tile({ children }: { children: React.ReactNode }) {
  return (
    <span className="retail-sidebar-tile" aria-hidden="true">
      {children}
    </span>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
export function RetailSidebar({
  open,
  onOpenChange,
  sidebarRef,
  triggerRef,
  actions,
  profile,
}: RetailSidebarProps) {
  const { l10n } = useLocalization();
  const { currentVersion, buildId } = useVersionStatus();
  const sidebarWasOpenRef = useRef(false);
  const sidebarOpenedWithKeyboardRef = useRef(false);

  // Animation state for sliding out when open flips to false
  const [prevOpen, setPrevOpen] = useState(open);
  const [exiting, setExiting] = useState(false);
  const exitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const wasEverOpenRef = useRef(open);

  if (open) {
    wasEverOpenRef.current = true;
  }

  // Adjust state synchronously during render when open transitions true -> false
  // to avoid a 1-frame unmount gap where the sidebar disappears before exiting begins.
  if (prevOpen !== open) {
    setPrevOpen(open);
    if (!open && wasEverOpenRef.current) {
      setExiting(true);
    } else if (open) {
      setExiting(false);
    }
  }

  useEffect(() => {
    if (!exiting) return;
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

  // Focus management: move focus into the sidebar on open, restore on close.
  useEffect(() => {
    if (open) {
      const panel = sidebarRef.current;
      if (panel) {
        const items = panel.querySelectorAll<HTMLButtonElement>('button.retail-sidebar-item');
        (items[0] ?? panel.querySelector<HTMLButtonElement>('button'))?.focus();
      }
    } else if (sidebarWasOpenRef.current && sidebarOpenedWithKeyboardRef.current) {
      triggerRef?.current?.focus();
    }
    sidebarWasOpenRef.current = open;
  }, [open, sidebarRef, triggerRef]);

  // Close sidebar on Escape before global shortcuts can handle it.
  useEffect(() => {
    if (!open) return;
    const handler = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      sidebarOpenedWithKeyboardRef.current = true;
      onOpenChange(false);
    };
    document.addEventListener('keydown', handler);
    return () => document.removeEventListener('keydown', handler);
  }, [open, onOpenChange]);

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
      sidebarRef.current?.querySelectorAll<HTMLButtonElement>('button.retail-sidebar-item') ?? [],
    );
    const next = computeRovingIndex(items.indexOf(e.currentTarget), items.length, e.key);
    e.preventDefault();
    items[next ?? -1]?.focus();
  }, [sidebarRef]);

  const initial = profile?.displayName.trim().charAt(0).toUpperCase() ?? '';

  const asideContent = (
    <aside
      ref={sidebarRef}
      id="retail-sidebar-panel"
      className={`retail-sidebar${exiting ? ' retail-sidebar--exiting' : ''}`}
      role="region"
      tabIndex={-1}
      aria-label={l10n.getString('restaurant-sidebar-toggle-aria')}
    >
      {profile && (
        <>
          <header className="retail-sidebar-profile">
            <span className="retail-sidebar-avatar" aria-hidden="true">{initial}</span>
            <div className="retail-sidebar-identity">
              <span className="retail-sidebar-name">{profile.displayName}</span>
              <span className="retail-sidebar-role">{profile.roleName}</span>
            </div>
          </header>
          <div className="retail-sidebar-divider" role="separator" />
        </>
      )}
      {actions && (
        <>
          {!actions.shiftLoading && (actions.hasActiveShift ? (
            <button
              type="button"
              className="retail-sidebar-item"
              onKeyDown={handleSidebarKeyDown}
              aria-label={l10n.getString('pos-shift-close-aria')}
              onClick={() => { actions.onCloseShift(); onOpenChange(false); }}
              data-testid="retail-sidebar-close-shift"
            >
              <Tile><ShiftGlyph /></Tile>
              <Localized id="pos-shift-close-aria"><span>Close current shift</span></Localized>
            </button>
          ) : (
            <button
              type="button"
              className="retail-sidebar-item"
              onKeyDown={handleSidebarKeyDown}
              aria-label={l10n.getString('pos-shift-open-aria')}
              onClick={() => { actions.onOpenShift(); onOpenChange(false); }}
              data-testid="retail-sidebar-open-shift"
            >
              <Tile><ShiftGlyph /></Tile>
              <Localized id="pos-shift-open-aria"><span>Open a new shift</span></Localized>
            </button>
          ))}
          <button
            type="button"
            className="retail-sidebar-item"
            onKeyDown={handleSidebarKeyDown}
            aria-label={l10n.getString('retail-fn-history')}
            onClick={() => { actions.onOpenHistory(); onOpenChange(false); }}
            data-testid="retail-sidebar-history"
          >
            <Tile><HistoryGlyph /></Tile>
            <Localized id="retail-fn-history"><span>History</span></Localized>
          </button>
          <button
            type="button"
            className="retail-sidebar-item"
            onKeyDown={handleSidebarKeyDown}
            aria-label={l10n.getString('retail-fn-pelanggan')}
            onClick={() => { actions.onOpenCustomers(); onOpenChange(false); }}
            data-testid="retail-sidebar-customers"
          >
            <Tile><CustomersGlyph /></Tile>
            <Localized id="retail-fn-pelanggan"><span>Customers</span></Localized>
          </button>
          <button
            type="button"
            className="retail-sidebar-item"
            onKeyDown={handleSidebarKeyDown}
            aria-label={l10n.getString('retail-fn-stok')}
            onClick={() => { actions.onOpenStock(); onOpenChange(false); }}
            data-testid="retail-sidebar-stock"
          >
            <Tile><StockGlyph /></Tile>
            <Localized id="retail-fn-stok"><span>Stock</span></Localized>
          </button>
          {actions.showTables && (
            <button
              type="button"
              className="retail-sidebar-item"
              onKeyDown={handleSidebarKeyDown}
              aria-label={l10n.getString('tables-title')}
              onClick={() => { actions.onOpenTables(); onOpenChange(false); }}
              data-testid="retail-sidebar-tables"
            >
              <Tile><TablesGlyph /></Tile>
              <Localized id="tables-title"><span>Table Management</span></Localized>
            </button>
          )}
          {actions.showKitchenDisplay && (
            <button
              type="button"
              className="retail-sidebar-item"
              onKeyDown={handleSidebarKeyDown}
              aria-label={l10n.getString('kds-title')}
              onClick={() => { actions.onOpenKitchenDisplay(); onOpenChange(false); }}
              data-testid="retail-sidebar-kds"
            >
              <Tile><KitchenGlyph /></Tile>
              <Localized id="kds-title"><span>Kitchen Display</span></Localized>
            </button>
          )}
          <button
            type="button"
            className="retail-sidebar-item"
            onKeyDown={handleSidebarKeyDown}
            aria-label={l10n.getString('retail-fn-options')}
            onClick={() => { actions.onOpenOptions(); onOpenChange(false); }}
            data-testid="retail-sidebar-options"
          >
            <Tile><OptionsGlyph /></Tile>
            <Localized id="retail-fn-options"><span>Options</span></Localized>
          </button>
          <div className="retail-sidebar-divider" role="separator" />
        </>
      )}
      <button
        type="button"
        className="retail-sidebar-item"
        onKeyDown={handleSidebarKeyDown}
        aria-label={l10n.getString('retail-shortcuts-title')}
        data-testid="retail-sidebar-shortcuts"
        onClick={() => { actions?.onOpenShortcuts(); onOpenChange(false); }}
      >
        <Tile><KeyboardGlyph /></Tile>
        <Localized id="retail-shortcuts-title"><span>Keyboard Shortcuts</span></Localized>
      </button>
      <button
        type="button"
        className="retail-sidebar-item"
        onKeyDown={handleSidebarKeyDown}
        aria-label={l10n.getString('restaurant-lock-terminal')}
        data-testid="retail-sidebar-lock"
        onClick={() => {
          window.dispatchEvent(new CustomEvent('app:lock'));
          onOpenChange(false);
        }}
      >
        <Tile><LockGlyph /></Tile>
        <Localized id="restaurant-lock-terminal"><span>Lock Terminal</span></Localized>
      </button>
      <button
        type="button"
        className="retail-sidebar-item"
        onKeyDown={handleSidebarKeyDown}
        aria-label={l10n.getString('restaurant-exit-terminal')}
        data-testid="retail-sidebar-exit"
        onClick={() => {
          actions?.onRequestExit();
          onOpenChange(false);
        }}
      >
        <Tile><ExitGlyph /></Tile>
        <Localized id="restaurant-exit-terminal"><span>Exit Terminal</span></Localized>
      </button>
      <footer className="retail-sidebar-footer">
        <span className="retail-sidebar-version">{formatDisplayVersion(currentVersion, null, buildId)}</span>
        <Localized id="restaurant-sidebar-copyright">
          <span className="retail-sidebar-copyright">
            &copy; 2026 kasir.mu. All rights reserved.
          </span>
        </Localized>
      </footer>
    </aside>
  );

  if (!open && !exiting) return null;
  return asideContent;
}

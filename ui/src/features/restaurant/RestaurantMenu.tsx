import { useState, useMemo, useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import { requiredLocalized } from '@/components/requiredLocalized';
import { type CourseId, type ModifierSelection, type Product, getProductModifierGroups, isRestaurantMenuItem } from '@/types/domain';
import { useLocalization } from '@fluent/react';
import { useProducts } from '@/features/products/useProducts';
import { useAuth } from '@/contexts/AuthContext';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import * as locationsApi from '@/api/locations';
import * as settingsApi from '@/api/settings';
import ItemModifierModal from '@/features/sales/components/ItemModifierModal';
import { MenuCategoryTabBar } from './components/MenuCategoryTabBar';
import { MenuItemGrid } from './components/MenuItemGrid';
import { MenuItemContextMenu, type RestaurantContextMenuState } from './components/MenuItemContextMenu';
import { MenuPreferencesMenu } from './components/MenuPreferencesMenu';
import { RestaurantSidebar, type RestaurantSidebarActions, type RestaurantSidebarProfile } from './components/RestaurantSidebar';
import { LocalizedErrorBoundary } from '@/components/LocalizedErrorBoundary';
import { MenuSearchBar } from './components/MenuSearchBar';
import './RestaurantMenu.css';

// ── Props ──────────────────────────────────────────────────────────

export interface RestaurantMenuProps {
  /** Called when the user clicks "Add" on a product. */
  onAddProduct?: (product: Product, meta?: { courseId?: CourseId; modifiers?: ModifierSelection[] }) => void;
  /** Controlled sidebar open state (synced with PosScreen to hide cart). */
  sidebarOpen?: boolean;
  /** Callback when sidebar open state changes. */
  onSidebarOpenChange?: (open: boolean) => void;
  /**
   * The cart header's terminal actions, relocated into the sidebar popover
   * (shift, deduction override, tables, history, KDS). PosScreen owns the
   * state and the modals; this screen only renders the rows. Absent = no
   * group, which is what every test render and non-POS host gets.
   */
  cartActions?: RestaurantSidebarActions;
  /**
   * Cashier identity for the sidebar header. Absent = no header block, which
   * is what every test render and non-POS host gets.
   */
  profile?: RestaurantSidebarProfile | undefined;
  /** Opens the photo picker; absent = the avatar renders as a static tile. */
  onChangePhoto?: (() => void) | undefined;
  /** Request exit from workspace; handled by host to check shifts. */
  onRequestExit?: () => void;
  /** Override manager status for sidebar permissions. */
  isManager?: boolean | undefined;
  /** Whether the floating cart bar is shown in portrait mode (adjusts bottom padding). */
  hasFloatingCartBar?: boolean | undefined;
}

// ── Helpers ────────────────────────────────────────────────────────

type Category = string;

function key(uid: string, name: string) {
  return `restaurant-${uid}-${name}`;
}

// ── Menu state storage: two tiers ───────────────────────────────────
//
// Tier 1 — backend, with localStorage as the offline fallback:
//   `sort`, `cardsize`, `fontsize`, `font-smoothing`.
//   Written by `persistMenuPreference` → `setUserPreferencesScoped`,
//   rehydrated from `getUserPreferencesScoped` on mount (see the effect
//   below). These follow the user to another terminal.
//   `unavailable` reaches the server by a different route — see below.
//
// Tier 2 — localStorage only:
//   `pinned`, `colors`, `pop`.
//   Namespaced per user through `key()` above and never sent to the server,
//   so they do NOT follow the user across terminals. These are personal
//   curation and usage counts, and read as defensibly terminal-local.
//
// ── UNAVAILABLE IS SHARED, AND THIS NOTE USED TO SAY OTHERWISE ──────────
//
// An earlier revision of this block filed `unavailable` under Tier 2 and
// marked the cross-terminal gap "unresolved and not backed by an ADR" — the
// .agents/reviews/resto-pos-ui-review.md §F5 finding. The sharing has since been
// built, and the note was never updated:
//
//   * the server key is `restaurant.unavailable.<locationId>` (`unavailableSettingKey`);
//   * the fetch effect below rehydrates from it and flips `unavailableLoadedRef` on a
//     successful read, so a failed read leaves the gate shut and the write effect
//     cannot push `[]` over the real list (the guard at :695). The visibility re-poll
//     flips it too, so a transient first-read failure does not disarm 86 persistence
//     for the life of the mount;
//   * `refetchUnavailable` re-polls on tab visibility, so another terminal's 86 turns
//     up within a second or two of refocusing;
//   * localStorage (`saveUnavailable`) is now the offline write-through cache.
//
// Measured 2026-10-14 in the browser against the dev mock: 86'ing a tile ran
// `set_setting_scoped` with `["LATTE"]` for `restaurant.unavailable.store-1`, and the
// mock's settings slice held that value afterwards. So §F5 is closed by
// implementation; the residual latency is the visibility re-poll, not the scope.

// Sort options in menu order. Exported, and SortMode derived from it rather
// than written out separately, so the two cannot drift: the hamburger renders
// `restaurant-sort-${mode}` by interpolation, which no static gate can follow,
// and dynamicFluentFamilies.test.ts enumerates THIS array to pin all four ids
// against both bundles.
export const SORT_MODES = ['manual', 'a-z', 'date', 'popularity'] as const;
type SortMode = (typeof SORT_MODES)[number];

function loadPinned(uid: string): Set<string> {
  try {
    const raw = localStorage.getItem(key(uid, 'pinned'));
    return new Set<string>(raw ? JSON.parse(raw) : []);
  } catch {
    return new Set();
  }
}

function savePinned(pinned: Set<string>, uid: string) {
  try { localStorage.setItem(key(uid, 'pinned'), JSON.stringify([...pinned])); } catch { /* storage unavailable */ }
}

function loadColors(uid: string): Record<string, string> {
  try {
    const raw = localStorage.getItem(key(uid, 'colors'));
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function saveColors(colors: Record<string, string>, uid: string) {
  try { localStorage.setItem(key(uid, 'colors'), JSON.stringify(colors)); } catch { /* storage unavailable */ }
}

function loadPop(uid: string): Record<string, number> {
  try {
    const raw = localStorage.getItem(key(uid, 'pop'));
    return raw ? JSON.parse(raw) : {};
  } catch {
    return {};
  }
}

function savePop(pop: Record<string, number>, uid: string) {
  try { localStorage.setItem(key(uid, 'pop'), JSON.stringify(pop)); } catch { /* quota */ }
}

function unavailableKey(uid: string, locId?: string | null): string {
  return locId ? `restaurant-loc-${locId}-unavail` : key(uid, 'unavail');
}

function saveUnavailable(unavail: Set<string>, uid: string, locId?: string | null) {
  try {
    const serialized = JSON.stringify([...unavail]);
    if (locId) {
      localStorage.setItem(unavailableKey(uid, locId), serialized);
    }
    localStorage.setItem(key(uid, 'unavail'), serialized);
  } catch { /* storage unavailable */ }
}

/** Sort so pinned items appear first, preserving original order within each group. */
function sortPinnedFirst(items: Product[], pinned: Set<string>): Product[] {
  const pinnedList: Product[] = [];
  const rest: Product[] = [];
  for (const p of items) {
    if (pinned.has(p.sku)) pinnedList.push(p);
    else rest.push(p);
  }
  return [...pinnedList, ...rest];
}

// ── Component ──────────────────────────────────────────────────────

/**
 * Restaurant-style menu panel for the POS.
 *
 * Shows a search box, horizontal scrollable row of category pills,
 * and a responsive product grid. Right-click any item to pin it to
 * the top of the grid.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function RestaurantMenuHeader({
  menuOpen,
  setMenuOpen,
  sidebarButtonRef,
  preferencesOpen,
  setPreferencesOpen,
  hamburgerDropdownRef,
  sortMode,
  handleSelectSort,
  cardSize,
  changeCardSize,
  fontSize,
  changeFontSize,
  searchQuery,
  setSearchQuery,
  contextMenuOpenRef,
}: {
  menuOpen: boolean;
  setMenuOpen: (action: boolean | ((prev: boolean) => boolean)) => void;
  sidebarButtonRef: React.RefObject<HTMLButtonElement | null>;
  preferencesOpen: boolean;
  setPreferencesOpen: React.Dispatch<React.SetStateAction<boolean>>;
  hamburgerDropdownRef: React.RefObject<HTMLDivElement | null>;
  sortMode: SortMode;
  handleSelectSort: (mode: SortMode) => void;
  cardSize: number;
  changeCardSize: (delta: number) => void;
  fontSize: number;
  changeFontSize: (delta: number) => void;
  searchQuery: string;
  setSearchQuery: (value: string) => void;
  contextMenuOpenRef: React.RefObject<boolean>;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    <header className="restaurant-header">
      <div className="restaurant-header-left">
        <button
          type="button"
          className={`restaurant-sidebar-btn${menuOpen ? ' restaurant-sidebar-btn--active' : ''}`}
          ref={sidebarButtonRef}
          onClick={() => setMenuOpen((prev) => !prev)}
          aria-label={l10n.getString('restaurant-sidebar-toggle-aria')}
          aria-expanded={menuOpen}
          aria-controls="restaurant-sidebar-panel"
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="20" height="20" style={{ pointerEvents: 'none' }}>
            <rect width="18" height="18" x="3" y="3" rx="4" />
            <line x1="9" y1="3" x2="9" y2="21" />
          </svg>
        </button>

        <MenuPreferencesMenu
          open={preferencesOpen}
          onOpenChange={setPreferencesOpen}
          dropdownRef={hamburgerDropdownRef}
          sortMode={sortMode}
          onSelectSort={handleSelectSort}
          cardSize={cardSize}
          onCardSizeStep={changeCardSize}
          fontSize={fontSize}
          onFontSizeStep={changeFontSize}
        />
      </div>

      <MenuSearchBar
        value={searchQuery}
        onChange={setSearchQuery}
        menuOpen={menuOpen || preferencesOpen}
        contextMenuOpenRef={contextMenuOpenRef}
        popoverRef={hamburgerDropdownRef}
      />
    </header>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyNumericMenuPreference(
  prefs: Record<string, string>,
  userId: string,
  locallyModified: Set<string>,
  preferenceKey: string,
  setValue: (value: number) => void,
): void {
  const raw = prefs[preferenceKey];
  if (raw !== undefined && !locallyModified.has(preferenceKey)) {
    const v = Math.min(4, Math.max(0, parseInt(raw, 10) || 0));
    setValue(v);
    try { localStorage.setItem(key(userId, preferenceKey), String(v)); } catch { /* noop */ }
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function applyMenuPreferences(
  prefs: Record<string, string>,
  userId: string,
  locallyModified: Set<string>,
  setCardSize: (value: number) => void,
  setFontSize: (value: number) => void,
  setSortMode: (value: SortMode) => void,
): void {
  applyNumericMenuPreference(prefs, userId, locallyModified, 'cardsize', setCardSize);
  applyNumericMenuPreference(prefs, userId, locallyModified, 'fontsize', setFontSize);
  const savedSort = prefs['sort'];
  if (!locallyModified.has('sort') && (savedSort === 'manual' || savedSort === 'a-z' || savedSort === 'date' || savedSort === 'popularity')) {
    setSortMode(savedSort);
    try { localStorage.setItem(key(userId, 'sort'), savedSort); } catch { /* noop */ }
  }
  const fsm = prefs['font-smoothing'];
  if (fsm === 'antialiased' || fsm === 'subpixel') {
    document.documentElement.setAttribute('data-font-smoothing', fsm);
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function RestaurantMenuGrid({
  loading,
  isTransientSessionError,
  sessionError,
  error,
  reload,
  handleGridRetry,
  filtered,
  effectiveCategory,
  searchQuery,
  handleClearFilter,
  pinned,
  unavailable,
  colors,
  catMetaMap,
  addedSku,
  handleItemAdd,
  handleContextMenu,
}: {
  loading: boolean;
  isTransientSessionError: boolean;
  sessionError: string | null | undefined;
  error: string | null;
  reload: () => void;
  handleGridRetry: () => void;
  filtered: Product[];
  effectiveCategory: Category;
  searchQuery: string;
  handleClearFilter: () => void;
  pinned: Set<string>;
  unavailable: Set<string>;
  colors: Record<string, string>;
  catMetaMap: Map<string, { colour: string; icon: string }>;
  addedSku: string | null;
  handleItemAdd: (product: Product) => void;
  handleContextMenu: (sku: string, e: React.MouseEvent, trigger?: HTMLElement, fromKeyboard?: boolean, sourceInStock?: boolean) => void;
}) {
  return (
    <>
    <div className="restaurant-grid-area">
      <LocalizedErrorBoundary onReset={reload} resetKeys={[String(filtered.length), effectiveCategory]}>
      <MenuItemGrid
        loading={loading || isTransientSessionError}
        error={isTransientSessionError ? null : (sessionError ?? error)}
        onRetry={handleGridRetry}
        items={filtered}
        hasActiveFilter={effectiveCategory !== 'All' || searchQuery.trim().length > 0}
        onClearFilter={handleClearFilter}
        pinned={pinned}
        unavailable={unavailable}
        colors={colors}
        catMetaMap={catMetaMap}
        addedSku={addedSku}
        onAdd={handleItemAdd}
        onContextMenu={handleContextMenu}
      />
      </LocalizedErrorBoundary>
    </div>
    </>
  );
}

export default function RestaurantMenu({
  onAddProduct,
  sidebarOpen: controlledSidebarOpen,
  onSidebarOpenChange,
  cartActions,
  profile,
  onChangePhoto,
  onRequestExit,
  isManager,
  hasFloatingCartBar,
}: RestaurantMenuProps) {
  const { l10n } = useLocalization();
  const { sessionToken, sessionError, retrySessionToken } = useWorkspace();
  const isWaitingForSession = !sessionToken && !sessionError;
  const { products, categoryMeta, loading, error, reload } = useProducts(sessionToken ?? undefined);
  const missingTokenError = l10n.getString('product-lookup-error-load');
  const isTransientSessionError = isWaitingForSession && error === missingTokenError;
  const { session } = useAuth();
  const userId = session?.user_id ?? 'default';
  const [internalMenuOpen, setInternalMenuOpen] = useState(false);
  const isControlled = controlledSidebarOpen !== undefined;
  const menuOpen = isControlled ? controlledSidebarOpen : internalMenuOpen;
  const setMenuOpen = useCallback((action: boolean | ((prev: boolean) => boolean)) => {
    const nextVal = typeof action === 'function' ? action(menuOpen) : action;
    if (isControlled) {
      onSidebarOpenChange?.(nextVal);
    } else {
      setInternalMenuOpen(nextVal);
    }
  }, [isControlled, menuOpen, onSidebarOpenChange]);
  const contextMenuOpenRef = useRef(false);
  const hamburgerDropdownRef = useRef<HTMLDivElement>(null);
  const sidebarRef = useRef<HTMLDivElement>(null);
  const sidebarButtonRef = useRef<HTMLButtonElement>(null);
  const [preferencesOpen, setPreferencesOpen] = useState(false);
  const [menuRoot, setMenuRoot] = useState<HTMLElement | null>(null);

  const [addedSku, setAddedSku] = useState<string | null>(null);
  const addedTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const [locationId, setLocationId] = useState<string | null>(null);
  // Gate for the server write in the persistence effect below. It means
  // "the local set was successfully read back from the server", NOT "the
  // read was attempted" — until it is true, `unavailable` is untrusted
  // (it is only the empty seed) and pushing it would overwrite the real
  // 86'd list with `[]`. It is flipped in the `.then` of ANY successful
  // `getSettingScoped` — both the initial fetch AND the visibility re-poll
  // (`refetchUnavailable`). The re-poll matters: while only the initial fetch
  // could flip it, a first read that failed shut the gate for the life of the
  // mount, so the recovery path could load the server list into the UI while
  // every subsequent edit stayed local. Every other path (no token, no API,
  // rejected read, cancelled read) deliberately leaves it false.
  const unavailableLoadedRef = useRef(false);
  const [customizingProduct, setCustomizingProduct] = useState<Product | null>(null);
  const customizingModifierGroups = useMemo(
    () => (customizingProduct ? getProductModifierGroups(customizingProduct) : []),
    [customizingProduct],
  );

  useEffect(() => {
    if (!sessionToken || typeof locationsApi.getPrimaryLocationScoped !== 'function') return;
    let cancelled = false;
    locationsApi.getPrimaryLocationScoped(sessionToken)
      .then((loc) => {
        if (!cancelled && loc?.id) {
          setLocationId(loc.id);
        }
      })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [sessionToken]);

  const unavailableSettingKey = locationId ? `restaurant.unavailable.${locationId}` : 'restaurant.unavailable';

  const handleAddProduct = useCallback((product: Product, meta?: { courseId?: CourseId; modifiers?: ModifierSelection[] }) => {
    const nextCounts = { ...addCountRef.current, [product.sku]: (addCountRef.current[product.sku] ?? 0) + 1 };
    addCountRef.current = nextCounts;
    setPopularityCounts(nextCounts);
    savePop(nextCounts, userId);
    if (meta) {
      onAddProduct?.(product, meta);
    } else {
      onAddProduct?.(product);
    }
    setAddedSku(product.sku);
    if (addedTimerRef.current) clearTimeout(addedTimerRef.current);
    addedTimerRef.current = setTimeout(() => setAddedSku(null), 400);
  }, [onAddProduct, userId]);

  const handleItemAdd = useCallback((product: Product) => {
    const groups = getProductModifierGroups(product);
    if (groups.length > 0) {
      setCustomizingProduct(product);
      return;
    }
    handleAddProduct(product);
  }, [handleAddProduct]);

  const handleConfirmModifiers = useCallback((selections: ModifierSelection[], totalPriceMinor: number) => {
    if (!customizingProduct) return;
    const prod = customizingProduct;
    setCustomizingProduct(null);
    const customizedProduct: Product = {
      ...prod,
      price: {
        ...prod.price,
        minor_units: totalPriceMinor,
      },
    };
    handleAddProduct(customizedProduct, { modifiers: selections });
  }, [customizingProduct, handleAddProduct]);

  const [activeCategory, setActiveCategory] = useState<Category>('All');
  const [searchQuery, setSearchQuery] = useState('');
  const [pinned, setPinned] = useState<Set<string>>(loadPinned(userId));
  const [colors, setColors] = useState<Record<string, string>>(loadColors(userId));
  // Seed the unavailable set EMPTY rather than from localStorage. The
  // local cache was the previous source of truth, but on open a stale
  // cache would paint items as "Unavailable" for one frame, then the
  // remote fetch would replace it — the second suspect for the flash on
  // opening restaurant-pos (visible in the Tauri mobile build, where
  // the IPC round trip is long enough to render the intermediate state).
  // The remote is now authoritative; localStorage below becomes a
  // write-through cache populated by the fetch effect.
  const [unavailable, setUnavailable] = useState<Set<string>>(() => new Set<string>());

  // Rehydrate unavailable items from backend when sessionToken or locationId resolves.
  useEffect(() => {
    // No token (or no settings API) yet. Do NOT mark the set as loaded:
    // nothing has been read, so the persistence effect must keep the server
    // write closed. Leaving the gate shut is safe — its own guard already
    // requires a token — and it stops a token arriving later from pushing
    // our empty seed over the real list before this read lands.
    if (!sessionToken || typeof settingsApi.getSettingScoped !== 'function') {
      return;
    }
    let cancelled = false;
    settingsApi.getSettingScoped(sessionToken, unavailableSettingKey)
      .then((raw) => {
        if (cancelled) return;
        unavailableLoadedRef.current = true;
        if (raw) {
          try {
            const arr = JSON.parse(raw);
            if (Array.isArray(arr)) {
              const remoteSet = new Set<string>(arr);
              setUnavailable(remoteSet);
              saveUnavailable(remoteSet, userId, locationId);
            }
          } catch { /* malformed backend setting */ }
        }
      })
      .catch(() => {
        // A FAILED read must leave the gate shut. `unavailable` is still the
        // empty seed, so the next state change (86'ing an item, the location
        // resolving, a user switch) would push `[]` to the server and wipe
        // the real 86'd list. Losing one local edit is recoverable; wiping
        // the server's list is not. The visibility re-poll
        // (`refetchUnavailable`) retries the read; a successful one opens
        // the gate again.
      });
    return () => { cancelled = true; };
  }, [sessionToken, unavailableSettingKey, userId, locationId]);

  // Re-poll unavailable items from the backend when the tab regains visibility.
  // This ensures that 86'd items from another terminal appear within seconds of
  // refocusing, without a full page reload. (Cross-terminal awareness gap — §F5.)
  const refetchUnavailable = useCallback(() => {
    if (!sessionToken || typeof settingsApi.getSettingScoped !== 'function') return;
    settingsApi.getSettingScoped(sessionToken, unavailableSettingKey)
      .then((raw) => {
        if (!raw) {
          // A SUCCESSFUL read that returned nothing. The server list is empty, which is
          // a real answer: this terminal has now seen the authoritative state, so the
          // write gate may open. Without this the recovery path below could only ever
          // re-arm persistence for a NON-empty remote list.
          unavailableLoadedRef.current = true;
          return;
        }
        // OPEN THE GATE ON THE RECOVERY PATH TOO. This is the fix for the defect this
        // comment replaces: the gate was set ONLY by the initial fetch, so a first read
        // that failed shut it permanently. The re-poll (`refetchUnavailable`) would then
        // load the authoritative list into the UI while the gate the initial fetch sets
        // stayed shut, leaving the terminal able to DISPLAY the 86 list and unable to persist
        // any edit to it — the F5 cross-terminal feature silently dead after one
        // transient failure, which is precisely the failure this effect exists to
        // recover from. Reaching here means a read SUCCEEDED, so the empty-seed-clobbers-
        // the-server hazard the gate guards against (see the empty-seed note above) cannot occur.
        unavailableLoadedRef.current = true;
        try {
          const arr = JSON.parse(raw);
          if (Array.isArray(arr)) {
            const remoteSet = new Set<string>(arr);
            setUnavailable(prev => {
              // Only update state (and trigger a re-render) when the set differs.
              const prevStr = [...prev].sort().join(',');
              const nextStr = [...remoteSet].sort().join(',');
              if (prevStr === nextStr) return prev;
              saveUnavailable(remoteSet, userId, locationId);
              return remoteSet;
            });
          }
        } catch { /* malformed */ }
      })
      .catch(() => {});
  }, [sessionToken, unavailableSettingKey, userId, locationId]);

  useEffect(() => {
    const onVisible = () => {
      if (document.visibilityState === 'visible') {
        refetchUnavailable();
        reload();
      }
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, [refetchUnavailable, reload]);
  const addCountRef = useRef<Record<string, number>>(loadPop(userId));
  const [popularityCounts, setPopularityCounts] = useState<Record<string, number>>(() => loadPop(userId));
  const [sortMode, setSortMode] = useState<SortMode>(() => {
    try {
      const stored = localStorage.getItem(key(userId, 'sort'));
      return stored === 'a-z' || stored === 'date' || stored === 'popularity' ? stored : 'manual';
    } catch { return 'manual'; }
  });
  const [cardSize, setCardSize] = useState(() => {
    try { return Math.min(4, Math.max(0, parseInt(localStorage.getItem(key(userId, 'cardsize')) ?? '0', 10) || 0)); }
    catch { return 0; }
  });
  const [fontSize, setFontSize] = useState(() => {
    try { return Math.min(4, Math.max(0, parseInt(localStorage.getItem(key(userId, 'fontsize')) ?? '0', 10) || 0)); }
    catch { return 0; }
  });
  const menuStateUserIdRef = useRef(userId);
  const skipMenuPersistenceRef = useRef(false);
  const locallyModifiedPreferencesRef = useRef<Set<string>>(new Set());

  // Rehydrate user-scoped card state when the authenticated user changes.
  // Without this boundary, React preserves the previous user's card settings
  // because the component remains mounted across session changes.
  useLayoutEffect(() => {
    if (menuStateUserIdRef.current === userId) return;
    menuStateUserIdRef.current = userId;
    skipMenuPersistenceRef.current = true;
    locallyModifiedPreferencesRef.current.clear();
    setContextMenu(null);
    contextMenuOpenRef.current = false;
    contextTriggerRef.current = null;
    contextFromKeyboardRef.current = false;
    setAddedSku(null);
    setPinned(loadPinned(userId));
    setColors(loadColors(userId));
    // Match the initial-state policy: seed empty and let the remote
    // fetch effect (re-keyed by userId+locationId) populate it. A user
    // switch would otherwise hydrate a stale local cache and flash
    // again on the next fetch.
    setUnavailable(new Set<string>());
    addCountRef.current = loadPop(userId);
    setPopularityCounts(addCountRef.current);
    try {
      const storedSort = localStorage.getItem(key(userId, 'sort'));
      setSortMode(storedSort === 'a-z' || storedSort === 'date' || storedSort === 'popularity' ? storedSort : 'manual');
      setCardSize(Math.min(4, Math.max(0, parseInt(localStorage.getItem(key(userId, 'cardsize')) ?? '0', 10) || 0)));
      setFontSize(Math.min(4, Math.max(0, parseInt(localStorage.getItem(key(userId, 'fontsize')) ?? '0', 10) || 0)));
    } catch {
      setSortMode('manual');
      setCardSize(0);
      setFontSize(0);
    }
  }, [userId, locationId]);

  // Clean up add-to-cart animation timer on unmount
  useEffect(() => {
    return () => {
      if (addedTimerRef.current) clearTimeout(addedTimerRef.current);
    };
  }, []);

  const persistMenuPreference = useCallback((preferenceKey: string, value: string) => {
    locallyModifiedPreferencesRef.current.add(preferenceKey);
    try { localStorage.setItem(key(userId, preferenceKey), value); } catch { /* offline / quota */ }
    if (!sessionToken || typeof settingsApi.setUserPreferencesScoped !== 'function') return;
    void settingsApi.setUserPreferencesScoped(sessionToken, [{ key: preferenceKey, value }]).catch(() => {
      // Keep the local preference when the scoped backend is temporarily offline.
    });
  }, [sessionToken, userId]);

  const changeCardSize = useCallback((delta: number) => {
    const next = Math.min(4, Math.max(0, cardSize + delta));
    if (next === cardSize) return;
    setCardSize(next);
    persistMenuPreference('cardsize', String(next));
  }, [cardSize, persistMenuPreference]);

  const changeFontSize = useCallback((delta: number) => {
    const next = Math.min(4, Math.max(0, fontSize + delta));
    if (next === fontSize) return;
    setFontSize(next);
    persistMenuPreference('fontsize', String(next));
  }, [fontSize, persistMenuPreference]);

  // Load preferences from backend on mount, syncing to localStorage. Ignore
  // late responses when the active user or store session changes.
  useEffect(() => {
    if (!sessionToken || typeof settingsApi.getUserPreferencesScoped !== 'function') return;
    // A fresh session (new token) is authoritative: drop the locally-armed
    // guards carried over from the previous session so the backend
    // rehydrates this session's display preferences (sort / card / font
    // size). Same-token late responses are still guarded below.
    locallyModifiedPreferencesRef.current.clear();
    let cancelled = false;
    settingsApi.getUserPreferencesScoped(sessionToken).then((prefs) => {
      if (cancelled) return;
      applyMenuPreferences(
        prefs,
        userId,
        locallyModifiedPreferencesRef.current,
        setCardSize,
        setFontSize,
        setSortMode,
      );
    }).catch(() => { /* offline — keep localStorage values */ });
    return () => { cancelled = true; };
  }, [userId, sessionToken]);

  // Sync pinned/colors/unavailable to localStorage whenever state changes.
  // Extracted from setState updaters to avoid side effects in pure functions
  // (React 18 strict mode calls updaters twice, causing duplicate writes).
  // Skip the first pass after a user switch so the previous user's state cannot
  // overwrite the newly selected user's storage before rehydration completes.
  useEffect(() => {
    if (skipMenuPersistenceRef.current) {
      skipMenuPersistenceRef.current = false;
      return;
    }
    savePinned(pinned, userId);
    saveColors(colors, userId);
    saveUnavailable(unavailable, userId, locationId);
    if (sessionToken && unavailableLoadedRef.current && typeof settingsApi.setSettingScoped === 'function') {
      void settingsApi.setSettingScoped(sessionToken, unavailableSettingKey, JSON.stringify([...unavailable])).catch(() => {});
    }
  }, [pinned, colors, unavailable, userId, locationId, sessionToken, unavailableSettingKey]);

  // ── Context menu state ──────────────────────────────
  // The open/closed descriptor and the trigger bookkeeping stay here: the
  // tile (deep in the grid) reports openings through handleContextMenu, the
  // global keyboard shortcuts must know whether an overlay is up, and the
  // user-switch rehydration below resets it. The overlay itself — focus
  // trap, roving menuitems, dismissal — lives in MenuItemContextMenu.
  const [contextMenu, setContextMenu] = useState<RestaurantContextMenuState | null>(null);
  // A11Y-06: the card that opened the menu (for focus restoration) and whether
  // it was opened via keyboard (Shift+F10 / ContextMenu key) — only the
  // keyboard path should move focus into the menu and restore it on close.
  const contextTriggerRef = useRef<HTMLElement | null>(null);
  const contextFromKeyboardRef = useRef(false);

  // A11Y-06: close the menu and, when it was opened from the keyboard, return
  // focus to the triggering card (WAI-ARIA menu pattern).
  const closeContextMenu = useCallback(() => {
    contextMenuOpenRef.current = false;
    setContextMenu(null);
    if (contextFromKeyboardRef.current) contextTriggerRef.current?.focus();
    contextTriggerRef.current = null;
    contextFromKeyboardRef.current = false;
  }, []);

  const handleContextMenu = useCallback((sku: string, e: React.MouseEvent, trigger?: HTMLElement, fromKeyboard = false, sourceInStock = true) => {
    e.preventDefault();
    contextTriggerRef.current = trigger ?? null;
    contextFromKeyboardRef.current = fromKeyboard;
    contextMenuOpenRef.current = true;
    const x = Number.isFinite(e.clientX) ? e.clientX : 4;
    const y = Number.isFinite(e.clientY) ? e.clientY : 4;
    setContextMenu({ sku, x, y, isPinned: pinned.has(sku), isUnavailable: unavailable.has(sku), sourceInStock, currentColor: colors[sku], fromKeyboard });
  }, [pinned, colors, unavailable]);

  // Restaurant and retail are separate workspaces. Products tagged for restaurant
  // that are active are shown on the selling grid.
  //
  // The canonical guard, not a hand-rolled comparison. The old spelling accepted
  // `'standard'` and `'both'` — values that exist in NEITHER the union
  // (`Product.productType` is `'retail' | 'restaurant' | 'service'`, domain.ts:197) nor
  // the database: migration 20261020_product_type_check.sql backfills every legacy /
  // NULL / `both` row to `'retail'` and closes the set to those three. The only reason
  // two impossible comparisons sat here for years is the `as string` cast that
  // bypassed the checker — the tell that the expression was never validated.
  //
  // `!p.productType` went with them for the same reason: a persisted product can no
  // longer be null/absent, so that arm could only ever match an unpersisted object and
  // therefore decided nothing.
  //
  // `'service'` IS included here, deliberately. It is the third value of the closed set
  // and it is backend-supported — `products_stock_query.rs:403` reads `is_service` and
  // skips stock deduction — but it belonged to NO grid: this one took `'restaurant'`
  // only and RetailPosScreen's took `'retail'` only, so a service item could be created
  // from ProductManagementScreen and then never added to a sale in EITHER workspace.
  // A corkage fee or a per-head charge is a restaurant line as much as a retail one,
  // and the server already knows it has no stock to deduct.
  const isRestaurantProduct = useCallback(
    (p: Product) => isRestaurantMenuItem(p) || p.productType === 'service',
    [],
  );

  const restaurantProducts = useMemo(
    () => products.filter((p) => isRestaurantProduct(p) && p.isActive !== false),
    [products, isRestaurantProduct],
  );

  // Category tabs are derived from active restaurant products, plus any category
  // defined in the store catalog (categoryMeta) that is not exclusive to retail/non-restaurant
  // products. This ensures newly created categories or categories whose dishes are currently
  // 86'd appear as tabs, while preventing retail-only categories from leaking in.
  const categoryOptions = useMemo<Category[]>(() => {
    const cats = new Set<string>();
    for (const p of restaurantProducts) {
      if (p.category) cats.add(p.category);
    }
    for (const cm of categoryMeta) {
      const prodsInCat = products.filter((p) => p.category === cm.name);
      if (prodsInCat.length === 0) {
        cats.add(cm.name);
      } else {
        const hasRestaurantProd = prodsInCat.some((p) => isRestaurantProduct(p));
        if (hasRestaurantProd) {
          cats.add(cm.name);
        }
      }
    }
    return ['All', ...Array.from(cats)].sort((a, b) => {
      if (a === 'All') return -1;
      if (b === 'All') return 1;
      return a.localeCompare(b);
    });
  }, [restaurantProducts, categoryMeta, products, isRestaurantProduct]);

  // Keep the selection valid when products are refreshed or removed. The
  // derived value prevents a transient empty result while the state catches
  // up; the effect also clears the stale selection if that category returns.
  const effectiveCategory = categoryOptions.includes(activeCategory) ? activeCategory : 'All';
  useEffect(() => {
    if (activeCategory !== 'All' && !categoryOptions.includes(activeCategory)) {
      setActiveCategory('All');
    }
  }, [activeCategory, categoryOptions]);

  const catMetaMap = useMemo(() => {
    const m = new Map<string, { colour: string; icon: string }>();
    for (const c of categoryMeta) m.set(c.name, { colour: c.colour, icon: c.icon });
    return m;
  }, [categoryMeta]);

  const handleSelectSort = useCallback((mode: SortMode) => {
    setSortMode(mode);
    persistMenuPreference('sort', mode);
    setPreferencesOpen(false);
  }, [persistMenuPreference]);

  // Both of these were INLINE ARROWS at the <MenuItemGrid> call site, so they were a new
  // function on every render of this screen — which is every keystroke in the search box
  // and every 86 toggle. That defeats any memo on the grid regardless of what the grid
  // does with them. Named and stabilised here so `MenuItemGrid`'s own memo can apply.
  const handleGridRetry = useCallback(() => {
    if (sessionError) retrySessionToken?.();
    reload();
  }, [sessionError, retrySessionToken, reload]);

  const handleClearFilter = useCallback(() => {
    setSearchQuery('');
    setActiveCategory('All');
  }, []);

  const filtered = useMemo(() => {
    let result = restaurantProducts;
    if (effectiveCategory !== 'All') result = result.filter((p) => p.category === effectiveCategory);
    if (searchQuery.trim()) {
      const q = searchQuery.trim().toLowerCase();
      result = result.filter((p) => p.name.toLowerCase().includes(q) || p.sku.toLowerCase().includes(q));
    }
    result = [...result];
    const counts = sortMode === 'popularity' ? popularityCounts : undefined;
    switch (sortMode) {
      case 'a-z':
        result.sort((a, b) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base' }));
        break;
      case 'date':
        result.sort((a, b) => (b.createdAt ?? '').localeCompare(a.createdAt ?? ''));
        break;
      case 'popularity':
        result.sort((a, b) => (counts?.[b.sku] ?? 0) - (counts?.[a.sku] ?? 0));
        break;
    }
    return sortPinnedFirst(result, pinned);
  }, [effectiveCategory, restaurantProducts, searchQuery, pinned, sortMode, popularityCounts]);

  return (
    <section
      ref={setMenuRoot}
      className={`restaurant-menu ${menuOpen ? 'restaurant-menu--sidebar-open' : ''}${hasFloatingCartBar ? ' restaurant-menu--has-floating-bar' : ''}`}
      style={{ '--card-size': cardSize, '--font-size': fontSize } as React.CSSProperties}
      aria-label={requiredLocalized(l10n, 'restaurant-menu-items-aria')}
    >
      <RestaurantMenuHeader
        menuOpen={menuOpen}
        setMenuOpen={setMenuOpen}
        sidebarButtonRef={sidebarButtonRef}
        preferencesOpen={preferencesOpen}
        setPreferencesOpen={setPreferencesOpen}
        hamburgerDropdownRef={hamburgerDropdownRef}
        sortMode={sortMode}
        handleSelectSort={handleSelectSort}
        cardSize={cardSize}
        changeCardSize={changeCardSize}
        fontSize={fontSize}
        changeFontSize={changeFontSize}
        searchQuery={searchQuery}
        setSearchQuery={setSearchQuery}
        contextMenuOpenRef={contextMenuOpenRef}
      />

      {/* Crash isolation (F9). The sidebar is a panel over a LIVE sale: a throw
          inside it must not take the POS screen with it, or the cashier loses the
          cart mid-transaction. `onReset` remounts just the panel, and `resetKeys`
          clears a caught error when the open state changes so reopening recovers. */}
      <LocalizedErrorBoundary onReset={() => setMenuOpen(false)} resetKeys={[menuOpen]}>
        <RestaurantSidebar
          open={menuOpen}
          onOpenChange={setMenuOpen}
          sidebarRef={sidebarRef}
          triggerRef={sidebarButtonRef}
          container={menuRoot}
          cartActions={cartActions}
          profile={profile}
          onChangePhoto={onChangePhoto}
          onRequestExit={onRequestExit}
          isManager={isManager}
        />
      </LocalizedErrorBoundary>

      {/* ── Category pills area ─────────────────────── */}
      <nav className="restaurant-categories-area" aria-label={requiredLocalized(l10n, 'restaurant-categories-aria')}>
        <MenuCategoryTabBar
          options={categoryOptions}
          active={effectiveCategory}
          onSelect={setActiveCategory}
          metaMap={catMetaMap}
        />
      </nav>

      {/* ── Product grid area ───────────────────────── */}
      {/* Crash isolation (F9). This is the whole ordering surface: a throw in a grid
          row used to propagate past RestaurantMenu into PosScreen and unmount the
          POS screen, taking the cart with it mid-service. `resetKeys` clears the
          caught error when the item list changes, so a bad row does not brick the
          grid for the rest of the shift. */}
      <RestaurantMenuGrid
        loading={loading}
        isTransientSessionError={isTransientSessionError}
        sessionError={sessionError}
        error={error}
        reload={reload}
        handleGridRetry={handleGridRetry}
        filtered={filtered}
        effectiveCategory={effectiveCategory}
        searchQuery={searchQuery}
        handleClearFilter={handleClearFilter}
        pinned={pinned}
        unavailable={unavailable}
        colors={colors}
        catMetaMap={catMetaMap}
        addedSku={addedSku}
        handleItemAdd={handleItemAdd}
        handleContextMenu={handleContextMenu}
      />

      {/* ── Context menu ─────────────────────────────── */}
      {contextMenu && (
        <MenuItemContextMenu
          menu={contextMenu}
          setPinned={setPinned}
          setUnavailable={setUnavailable}
          setColors={setColors}
          onClose={closeContextMenu}
        />
      )}

      {/* ── Item modifier modal ───────────────────────── */}
      {/* Crash isolation (F9), same reasoning as the grid above: this is the step
          where an item's options and price are chosen, so a throw must cost the
          cashier the dialog, not the sale. `resetKeys` keys on the product so
          reopening a different item clears a caught error. */}
      {customizingProduct && (
        <LocalizedErrorBoundary
          onReset={() => setCustomizingProduct(null)}
          resetKeys={[customizingProduct.sku]}
        >
        <ItemModifierModal
          open={Boolean(customizingProduct)}
          productName={customizingProduct.name}
          basePriceMinor={customizingProduct.price.minor_units}
          currency={customizingProduct.price.currency}
          groups={customizingModifierGroups}
          onConfirm={handleConfirmModifiers}
          onClose={() => setCustomizingProduct(null)}
        />
        </LocalizedErrorBoundary>
      )}
    </section>
  );
}
import { useCallback, useMemo, useRef, useEffect, useState, useContext, type ComponentProps } from 'react';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useAuth } from '@/contexts/AuthContext';
import { useFullscreen } from '@/hooks/useFullscreen';
import { Localized, useLocalization } from '@fluent/react';
import { ConfirmDialog, requiredLocalized } from '@/components';
import { WorkspaceIcon } from '@/components/WorkspaceIcon';
import { RoleIcon } from '@/components/RoleIcon';
import OrgSelector from '@/components/OrgSelector';
import type { LoginSessionDto } from '@/api/staff';
import { useSubscription, useAdminGate } from '@/contexts/SubscriptionContext';
import { roleAtLeast } from '@/utils/role';
import { getPage } from '@/registries/page-registry';
import { TOOLS, TOOL_GROUP_ORDER, resolveToolLock, type ToolItem, type ToolGroupId } from './tools';
import { ToolsCategoryGrid } from './components/ToolsCategoryGrid';
import type { ToolLockReason } from './components/ToolCard';
import { animDuration } from '@/utils/animation';
import { LocaleContext } from '@/i18n/locale-context';
import { openDashboardActivation } from '@/api/browser';
import { isTabletShell } from '@/utils/shellKind';
import './WorkspaceHome.css';

// ── Per-workspace accent color classes ────────────────────────────

const WS_COLORS: Record<string, string> = {
  'restaurant-pos': 'ws-color-restaurant-pos',
  'store-pos': 'ws-color-store-pos',
  kds: 'ws-color-kds',
  warehouse: 'ws-color-warehouse',
  admin: 'ws-color-admin',
};

/**
 * Whether a home-screen tool can actually run on the shell that is rendering.
 *
 * `topology` is today the only tool the tablet cannot serve. None of the ten
 * commands are registered in the mobile shell, so displaying the editor
 * advertises reads and writes that cannot work. The bridge has portable
 * command bodies, but a real Android port must also wire the pending-Apply
 * recovery and revision retention that the desktop startup owns; copying
 * command registrations alone would risk an interrupted cross-DB Apply on
 * Android. Keep authoring on desktop until its lifecycle and touch editor
 * have been verified on a device. Read-only Locations remains available.
 *
 * `isTabletShell()` is non-reactive by design (it is set once by the entry
 * before the first render), so this is safe to call from a memo with no dep.
 */
function runsOnThisShell(toolId: string): boolean {
  return !(isTabletShell() && toolId === 'topology');
}

// ── Favorites persistence (localStorage) ─────────────────────────

const PINS_KEY = 'workspace-pins';
const LAST_USED_KEY = 'workspace-last-used';

/**
 * Favorites and last-used ordering are PER-USER: on a shared terminal, one
 * operator's pins must not reorder another operator's picker. Keys are
 * suffixed with the signed-in user's id; the un-suffixed legacy keys are read
 * as a fallback so pins saved before the split survive the upgrade, and are
 * never written again.
 */
function scopedKey(base: string, userId: string): string {
  return userId ? `${base}:${userId}` : base;
}

function loadPins(userId: string): Set<string> {
  try {
    const raw =
      localStorage.getItem(scopedKey(PINS_KEY, userId)) ??
      (userId ? localStorage.getItem(PINS_KEY) : null);
    if (!raw) return new Set();
    return new Set(JSON.parse(raw));
  } catch {
    return new Set();
  }
}

function savePins(pins: Set<string>, userId: string) {
  try {
    localStorage.setItem(scopedKey(PINS_KEY, userId), JSON.stringify(Array.from(pins)));
  } catch {
    // Quota / private-mode / disabled storage — fail silently (mirrors loadPins).
  }
}

function loadLastUsed(userId: string): Record<string, number> {
  try {
    const raw =
      localStorage.getItem(scopedKey(LAST_USED_KEY, userId)) ??
      (userId ? localStorage.getItem(LAST_USED_KEY) : null);
    if (!raw) return {};
    return JSON.parse(raw);
  } catch {
    return {};
  }
}

function saveLastUsed(lastUsed: Record<string, number>, userId: string) {
  try {
    localStorage.setItem(scopedKey(LAST_USED_KEY, userId), JSON.stringify(lastUsed));
  } catch {
    // Quota / private-mode / disabled storage — fail silently (mirrors loadLastUsed).
  }
}

// ── Workspace sort order ──────────────────────────────────────────

/**
 * How many cards a single digit keypress can reach. The handler accepts exactly
 * `1`-`9` and maps them with `parseInt(e.key, 10) - 1`, so indices 0-8 are
 * addressable and index 9 is not: a tenth card would have to be named by the
 * two-character sequence "10", which arrives as two keydowns (`1` then `0`) and
 * selects nothing. The cap is therefore the design, not an oversight -- what was
 * wrong is the overlay label that advertised a key no handler can receive. Gate
 * the label on this; do not renumber the cards, which would only move the lie to
 * the last slot. Pinned by WorkspaceHome.test.tsx "advertises a digit shortcut
 * only for the cards that digit can reach".
 */
const MAX_DIGIT_SHORTCUT = 9;

const WS_ORDER: Record<string, number> = {
  'restaurant-pos': 1,
  'store-pos': 2,
  kds: 3,
  warehouse: 4,
  admin: 5,
};

// ── Tools section — declarative access policy (.agents/archived/done-todo/done-todo-tools.md) ──
//
// The catalogue lives in `./tools` (grouped Operations / Insights /
// Configuration, each entry declaring minimumRole + minimumTier).
// Gate stacking, lowest-precedence first:
//   1. section visibility — manager+ only (unchanged);
//   2. role gate — below the minimum the tool is HIDDEN, except
//      `lockBelowRole` tools (Settings) which render locked;
//   3. subscription validity — expired/canceled/paused/unavailable
//      locks every card (role-only never bypasses entitlement
//      validity); `loading` stays open for role-only tools so the
//      first fetch cannot flash-lock the section;
//   4. tier gate — insufficient plan locks the card (visible, greyed,
//      non-clickable, localized badge); tier-gated tools additionally
//      honor the §B admin gate, which locks the moment the
//      subscription leaves `active` (grace never re-opens admin
//      features).

// (The Tools catalogue — entries, icons, groups, access policy — lives
// in `./tools` and is imported below.)

// ── Icons ─────────────────────────────────────────────────────────

function getIcon(key: string) {
  return <WorkspaceIcon wsKey={key} />;
}

// ── Skeleton ──────────────────────────────────────────────────────

function SkeletonGrid() {
  return (
    <div className="workspace-skeleton-grid">
      {[1, 2, 3].map((i) => (
        <div key={i} className="workspace-skeleton-card">
          <div className="workspace-skeleton-icon" />
          <div className="workspace-skeleton-body">
            <div className="workspace-skeleton-title" />
            <div className="workspace-skeleton-desc" />
            <div className="workspace-skeleton-desc" />
          </div>
        </div>
      ))}
    </div>
  );
}

// ── Randomized multilingual greeting ────────────────────────────

const GREETINGS: { word: string; lang: string }[] = [
  { word: 'Hello', lang: 'English' },
  { word: 'Hola', lang: 'Spanish' },
  { word: 'Bonjour', lang: 'French' },
  { word: 'Ciao', lang: 'Italian' },
  { word: 'Konnichiwa', lang: 'Japanese' },
  { word: 'Annyeong', lang: 'Korean' },
  { word: 'Ni hao', lang: 'Chinese' },
  { word: 'Salaam', lang: 'Arabic' },
  { word: 'Sawasdee', lang: 'Thai' },
  { word: 'Zdravstvuyte', lang: 'Russian' },
  { word: 'Guten Tag', lang: 'German' },
  { word: 'Olá', lang: 'Portuguese' },
  { word: 'Namaste', lang: 'Hindi' },
  { word: 'Merhaba', lang: 'Turkish' },
  { word: 'Hej', lang: 'Swedish' },
  { word: 'Salut', lang: 'French' },
  { word: 'Hallo', lang: 'Dutch' },
  { word: 'Ahoj', lang: 'Czech' },
  { word: 'Selamat datang', lang: 'Indonesian' },
  { word: 'Sawubona', lang: 'Zulu' },
  { word: 'Shalom', lang: 'Hebrew' },
  { word: 'Jambo', lang: 'Swahili' },
];

function pickGreeting(): { word: string; lang: string } {
  return GREETINGS[Math.floor(Math.random() * GREETINGS.length)]!;
}

// ── Role color map ────────────────────────────────────────────────

function getRoleColor(role: string): string {
  switch (role.toLowerCase()) {
    case 'owner':
    case 'role-owner':
    case 'admin':
    case 'role-admin':   return 'role-badge--owner';
    case 'manager':
    case 'role-manager': return 'role-badge--manager';
    case 'staff':
    case 'role-staff':   return 'role-badge--staff';
    case 'auditor':
    case 'role-auditor': return 'role-badge--auditor';
    case 'custom':
    case 'role-custom':  return 'role-badge--custom';
    default:             return 'role-badge--default';
  }
}

// ── Layer 1: Background ──────────────────────────────────────────

function LayerBackground() {
  return (
    <div className="ws-layer-bg" aria-hidden="true">
      <div className="ws-layer-bg-gradient" />
      <div className="ws-layer-bg-particles">
        <div className="ws-particle" />
        <div className="ws-particle" />
        <div className="ws-particle" />
        <div className="ws-particle" />
        <div className="ws-particle" />
        <div className="ws-particle" />
      </div>
    </div>
  );
}

// ── Toolbar buttons (fullscreen, user profile, logout) ────────

function LayerFloatingButtons({
  session,
  displayName,
  roleName,
  l10n,
  toggleFullscreen,
  handleLogoutClick,
  onOpenProfile,
  error,
  retry,
  greeting,
}: {
  session: LoginSessionDto | null;
  displayName: string;
  roleName: string;
  l10n: ReturnType<typeof useLocalization>['l10n'];
  toggleFullscreen: () => void;
  handleLogoutClick: () => void;
  /** Opens the signed-in user's own account settings. */
  onOpenProfile: () => void;
  error: string | null;
  retry: () => void;
  greeting: { word: string; lang: string };
}) {
  return (
    <>
    {session && displayName && (
      <span className="ws-header-greeting" title={greeting.lang}>
        {greeting.word}, {displayName}
      </span>
    )}
    <div className="ws-header-buttons">
        <button
          type="button"
          className="workspace-home-fullscreen-btn"
          onClick={toggleFullscreen}
          aria-label={l10n.getString('workspace-home-fullscreen-aria')}
          title={requiredLocalized(l10n, 'workspace-home-fullscreen-hint')}
        >
          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" width="18" height="18">
            <path d="M8 3H5a2 2 0 0 0-2 2v3m18 0V5a2 2 0 0 0-2-2h-3m0 18h3a2 2 0 0 0 2-2v-3M3 16v3a2 2 0 0 0 2 2h3" />
          </svg>
        </button>
        {session && (
          <>
            {/* ⚠️ THIS BUTTON HAD NO onClick AND NO ANCESTOR HANDLER, so it was dead
                outright -- unlike TransactionLogScreen's Details button (round 155), which
                was rescued by a click bubbling to its row. Here the wrapper is
                `div.ws-header-buttons` (:274) and the immediate parent is a fragment, so a
                click did nothing at all: a labelled, focusable, rendered <button> that
                answered to neither pointer nor keyboard. Pinned by
                WorkspaceHome.test.tsx 'opens the user profile from the toolbar button'. */}
            <button
              type="button"
              className="workspace-home-user-profile"
              aria-label={l10n.getString('workspace-home-user-aria', { name: displayName })}
              onClick={onOpenProfile}
            >
              <div className="workspace-home-user-avatar">
                <div className="workspace-home-user-avatar-inner">
                  <RoleIcon role={roleName} size={16} />
                </div>
              </div>
              <div className="workspace-home-user-info">
                <span className="workspace-home-user-name">{displayName}</span>
                <span className={`workspace-home-user-role ${getRoleColor(roleName)}`}>{roleName}</span>
              </div>
            </button>
            <button type="button" className="workspace-home-logout-btn" onClick={handleLogoutClick}>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" width="20" height="20">
                <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
                <polyline points="16 17 21 12 16 7" />
                <line x1="21" y1="12" x2="9" y2="12" />
              </svg>
              <Localized id="workspace-home-logout"><span>Logout</span></Localized>
            </button>
          </>
        )}
        {error && (
          <button
            type="button"
            className="workspace-home-logout-btn"
            onClick={retry}
            title={l10n.getString('workspace-home-retry-btn')}
          >
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <polyline points="1 4 1 10 7 10" />
              <path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10" />
            </svg>
            <Localized id="workspace-home-retry-btn">
              <span>Retry</span>
            </Localized>
          </button>
        )}
    </div>
    </>
  );
}

// ── Component ─────────────────────────────────────────────────────

/** Workspace home screen — two areas: active workspaces (top) + role-gated tools (bottom). */
// skipcq: JS-0067 -- ES module scope, not the global scope
function handleWorkspaceDigitKey(
  e: KeyboardEvent,
  sortedWorkspaces: ReturnType<typeof useWorkspace>['availableWorkspaces'],
  canAccess: (key: string) => boolean,
  activateWorkspace: (key: string) => boolean,
): boolean {
  if (e.key >= '1' && e.key <= '9' && !e.ctrlKey && !e.altKey && !e.metaKey) {
    const activeTag = document.activeElement?.tagName;
    if (activeTag === 'INPUT' || activeTag === 'TEXTAREA' || activeTag === 'SELECT') return true;
    const idx = parseInt(e.key, 10) - 1;
    const key = sortedWorkspaces[idx]?.type_key;
    if (key && canAccess(key)) {
      e.preventDefault();
      activateWorkspace(key);
    }
    return true;
  }
  return false;
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function workspaceGridKeyTarget(
  key: string,
  currentIndex: number,
  cols: number,
  cardCount: number,
): { handled: boolean; target: number | null } {
  switch (key) {
    case 'ArrowRight': return { handled: true, target: currentIndex < cardCount - 1 ? currentIndex + 1 : null };
    case 'ArrowLeft': return { handled: true, target: currentIndex > 0 ? currentIndex - 1 : null };
    case 'ArrowDown': return { handled: true, target: currentIndex + cols < cardCount ? currentIndex + cols : null };
    case 'ArrowUp': return { handled: true, target: currentIndex - cols >= 0 ? currentIndex - cols : null };
    case 'Home': return { handled: true, target: 0 };
    case 'End': return { handled: true, target: cardCount - 1 };
    default: return { handled: false, target: null };
  }
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function installWorkspaceGridKeyboard(
  grid: HTMLDivElement | null,
  sortedWorkspaces: ReturnType<typeof useWorkspace>['availableWorkspaces'],
  canAccess: (key: string) => boolean,
  activateWorkspace: (key: string) => boolean,
): (() => void) | undefined {
  if (!grid) return;

  const cards = grid.querySelectorAll<HTMLButtonElement>('.workspace-card:not(.workspace-card--disabled)');
  if (cards.length === 0) return;

  function focusCard(index: number) {
    const target = cards[index];
    if (target && !target.disabled) {
      target.focus();
    }
  }

  function getColumns(): number {
    const all = grid!.querySelectorAll<HTMLElement>('.workspace-card');
    if (all.length === 0) return 1;
    const firstTop = all[0]!.offsetTop;
    let cols = 0;
    for (const el of all) {
      if (el.offsetTop !== firstTop) break;
      cols += 1;
    }
    return Math.max(cols, 1);
  }

  const handleKeyDown = (e: KeyboardEvent) => {
    if (handleWorkspaceDigitKey(e, sortedWorkspaces, canAccess, activateWorkspace)) return;

    const active = document.activeElement;
    if (!active || !grid.contains(active)) return;

    let currentIndex = -1;
    for (let i = 0; i < cards.length; i++) {
      if (cards[i] === active) { currentIndex = i; break; }
    }
    if (currentIndex < 0) return;

    const cols = getColumns();
    const { handled, target } = workspaceGridKeyTarget(e.key, currentIndex, cols, cards.length);
    if (handled) {
      e.preventDefault();
      if (target !== null) focusCard(target);
    }
  };

  document.addEventListener('keydown', handleKeyDown);
  return () => document.removeEventListener('keydown', handleKeyDown);
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function WorkspaceLicenceNotice({
  subscriptionState,
  locale,
}: {
  subscriptionState: ReturnType<typeof useSubscription>['state'];
  locale: string;
}) {
  const { l10n } = useLocalization();
  return (
    <>
        {/* ── Non-blocking licence notice ─────────────────────────────
            The boot gate admits a provisioned install even when its licence
            is not usable (TabletAppShell.tsx:200 — `setupCompleted ||
            installExisting`, pinned as the compatibility contract in
            appShellBootGate.test.tsx rule 2). The design's answer to that
            state is NOT a block: `appShellBootGate.test.tsx` rule 4 requires
            it to be "surfaced by the non-blocking badge". The desktop does
            so (AppShell.tsx:911-930); this screen locked all 17 tool cards
            below without explaining why, so an operator saw the consequence
            and never the cause.

            Read from `subscriptionState` rather than the licence DTO on
            purpose: the capabilities read is profile-independent (always
            fails closed), so this notice appears on both debug and release
            builds — where `get_license_status` would report `active` in
            debug and hide the very state the operator is looking at.

            The condition is the COMPLEMENT of `toolLock`'s `validityOpen`
            (above), not a check for `unavailable` alone. Five lifecycle
            states fail that gate — `unavailable`, `expired`, `canceled`,
            `paused` and `revoked` — and only `revoked` is handled upstream
            (TabletAppShell.tsx:362 renders RevokedScreen). An expired or
            canceled subscription reaches this screen and locks all 17
            cards, so keying on `unavailable` would leave the notice silent
            in exactly the cases it exists for. Spelled against the same
            three open states so an edit to one is noticed in the other. */}
        {subscriptionState !== 'active' &&
          subscriptionState !== 'grace' &&
          subscriptionState !== 'loading' &&
          subscriptionState !== 'revoked' && (
          <div className="workspace-licence-notice" role="status" data-testid="workspace-licence-notice">
            <Localized id="workspace-home-licence-unavailable">
              <span>
                This terminal has no active licence. Tools below stay locked until it is activated.
              </span>
            </Localized>
            {/* The notice states a cause but used to stop there, so the only
                way forward was to guess that activation happens on the web. It
                is a button rather than a link: this screen runs inside the
                WebView, where an <a href> would navigate the APP away from its
                own shell, and `openExternalUrl` is the sanctioned route out.
                Rendered for every state the notice covers, because each one is
                resolved the same way — from the merchant's account. */}
            <button
              type="button"
              className="workspace-licence-notice-action"
              data-testid="workspace-licence-activate"
              onClick={() => openDashboardActivation(locale)}
              aria-label={requiredLocalized(l10n, 'workspace-home-licence-activate-aria')}
            >
              <Localized id="workspace-home-licence-activate">
                <span>Activate in the web dashboard</span>
              </Localized>
            </button>
          </div>
        )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function WorkspaceHomeBody({
  error,
  retry,
  sortedWorkspaces,
  canAddWorkspace,
  isStaffRole,
  toolGroups,
  handleShortcutNav,
  setActiveWorkspace,
  gridRef,
  canAccess,
  lastWorkspace,
  handleCardClick,
  pinnedKeys,
  togglePin,
}: {
  error: string | null;
  retry: () => void;
  sortedWorkspaces: ReturnType<typeof useWorkspace>['availableWorkspaces'];
  canAddWorkspace: boolean;
  isStaffRole: boolean;
  toolGroups: ComponentProps<typeof ToolsCategoryGrid>['groups'];
  handleShortcutNav: (route: string) => void;
  setActiveWorkspace: (key: string) => void;
  gridRef: React.RefObject<HTMLDivElement | null>;
  canAccess: (key: string) => boolean;
  lastWorkspace: string | null;
  handleCardClick: (key: string, e: React.MouseEvent<HTMLButtonElement>) => void;
  pinnedKeys: Set<string>;
  togglePin: (key: string) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
        {error && sortedWorkspaces.length === 0 ? (
          <div className="workspace-error">
            <div className="workspace-error-icon" aria-hidden="true">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                <circle cx="12" cy="12" r="10" />
                <line x1="12" y1="8" x2="12" y2="12" />
                <line x1="12" y1="16" x2="12.01" y2="16" />
              </svg>
            </div>
            <p className="workspace-error-title">
              <Localized id="workspace-home-error-title"><span>Connection Error</span></Localized>
            </p>
            <p className="workspace-error-desc">
              <Localized id="workspace-home-error-desc"><span>Could not load your workspaces. Check your connection and try again.</span></Localized>
            </p>
            <button type="button" className="workspace-error-retry" onClick={retry}>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <polyline points="1 4 1 10 7 10" />
                <path d="M3.51 15a9 9 0 1 0 2.13-9.36L1 10" />
              </svg>
              <Localized id="workspace-home-retry"><span>Try Again</span></Localized>
            </button>
          </div>
        ) : sortedWorkspaces.length === 0 ? (
          canAddWorkspace ? (
            <div className="workspace-home-content">
              <div className="workspace-section">
                <div className="workspace-section-header">
                  <h2 className="workspace-section-title">
                    <Localized id="workspace-home-workspaces-section"><span>Workspaces</span></Localized>
                  </h2>
                </div>
                <div className="workspace-grid" ref={gridRef} role="group" aria-label={l10n.getString('workspaces-aria')}>
                  <button
                    type="button"
                    className="workspace-card workspace-card--quick ws-color-store-pos"
                    data-testid="workspace-card-quick-retail"
                    onClick={() => setActiveWorkspace('store-pos')}
                    aria-label={l10n.getString('workspace-home-retail-pos')}
                  >
                    <div className="workspace-card-row">
                      <div className="workspace-card-icon">
                        <div className="workspace-card-icon-inner">{getIcon('store-pos')}</div>
                      </div>
                      <div className="workspace-card-body">
                        <div className="workspace-card-title">
                          <h2 className="workspace-card-name">
                            {l10n.getString('workspace-home-retail-pos')}
                          </h2>
                        </div>
                        <div className="workspace-card-text">
                          <p className="workspace-card-desc">
                            {l10n.getString('workspace-home-retail-pos-desc')}
                          </p>
                        </div>
                      </div>
                    </div>
                  </button>

                  <button
                    type="button"
                    className="workspace-card workspace-card--quick ws-color-restaurant-pos"
                    data-testid="workspace-card-quick-restaurant"
                    onClick={() => setActiveWorkspace('restaurant-pos')}
                    aria-label={l10n.getString('workspace-home-restaurant-pos')}
                  >
                    <div className="workspace-card-row">
                      <div className="workspace-card-icon">
                        <div className="workspace-card-icon-inner">{getIcon('restaurant-pos')}</div>
                      </div>
                      <div className="workspace-card-body">
                        <div className="workspace-card-title">
                          <h2 className="workspace-card-name">
                            {l10n.getString('workspace-home-restaurant-pos')}
                          </h2>
                        </div>
                        <div className="workspace-card-text">
                          <p className="workspace-card-desc">
                            {l10n.getString('workspace-home-restaurant-pos-desc')}
                          </p>
                        </div>
                      </div>
                    </div>
                  </button>

                  <button
                    type="button"
                    className="workspace-card workspace-card--add"
                    data-testid="workspace-card-add"
                    onClick={() => handleShortcutNav('topology')}
                    aria-label={l10n.getString('workspace-home-add-workspace-aria')}
                  >
                    <div className="workspace-card-row">
                      <div className="workspace-card-icon">
                        <div className="workspace-card-icon-inner">
                          <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" width="24" height="24" aria-hidden="true">
                            <line x1="12" y1="5" x2="12" y2="19" />
                            <line x1="5" y1="12" x2="19" y2="12" />
                          </svg>
                        </div>
                      </div>
                      <div className="workspace-card-body">
                        <div className="workspace-card-title">
                          <h2 className="workspace-card-name">
                            <Localized id="workspace-home-add-workspace"><span>Add Workspace</span></Localized>
                          </h2>
                        </div>
                        <div className="workspace-card-text">
                          <p className="workspace-card-desc">
                            <Localized id="workspace-home-add-workspace-desc"><span>Configure workspaces in the topology editor</span></Localized>
                          </p>
                        </div>
                      </div>
                    </div>
                  </button>
                </div>
              </div>
              {toolGroups.length > 0 && (
                <ToolsCategoryGrid
                  groups={toolGroups}
                  onNavigate={handleShortcutNav}
                  getAriaLabel={(key) => l10n.getString(key)}
                />
              )}
            </div>
          ) : isStaffRole ? (
            // A staff user with no assigned workspace has nothing to do
            // on this screen — they cannot open the admin tools (staff
            // never sees the Tools section) or add workspaces, so a
            // centered notice is the only content they need.
            <div className="workspace-empty" data-testid="workspace-empty-staff">
              <div className="workspace-empty-icon" aria-hidden="true">
                <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                  <circle cx="12" cy="12" r="10" />
                  <line x1="12" y1="8" x2="12" y2="12" />
                  <line x1="12" y1="16" x2="12.01" y2="16" />
                </svg>
              </div>
              <p className="workspace-empty-title">
                <Localized id="workspace-home-staff-empty"><span>No workspaces available</span></Localized>
              </p>
              <p className="workspace-empty-desc">
                <Localized id="workspace-home-staff-empty-desc"><span>Contact Administrator</span></Localized>
              </p>
            </div>
          ) : (
          <div className="workspace-empty">
            <div className="workspace-empty-icon" aria-hidden="true">
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                <rect x="2" y="3" width="20" height="14" rx="2" ry="2" />
                <line x1="8" y1="21" x2="16" y2="21" />
                <line x1="12" y1="17" x2="12" y2="21" />
                <line x1="7" y1="9" x2="17" y2="9" />
              </svg>
            </div>
            <p className="workspace-empty-title">
              <Localized id="workspace-home-empty"><span>No workspaces available</span></Localized>
            </p>
            <p className="workspace-empty-desc">
              <Localized id="workspace-home-empty-desc"><span>You don&apos;t have access to any workspaces yet. Contact an administrator.</span></Localized>
            </p>
          </div>
          )
        ) : (
          <div className="workspace-home-content">
            {/* ── Section 1: Active Workspaces ───────────────────── */}
            <div className="workspace-section">
              <div className="workspace-section-header">
                <h2 className="workspace-section-title">
                  <Localized id="workspace-home-workspaces-section"><span>Workspaces</span></Localized>
                </h2>
              </div>
              <div className="workspace-grid" ref={gridRef} role="group" aria-label={l10n.getString('workspaces-aria')}>
                {sortedWorkspaces.map((ws, idx) => {
                  const disabled = !canAccess(ws.type_key);
                  const colorClass = WS_COLORS[ws.type_key] ?? '';
                  const isActive = ws.type_key === lastWorkspace && !disabled;
                  if (disabled) {
                    return (
                      <div
                        key={ws.type_key}
                        className={`workspace-card ${colorClass} workspace-card--disabled`}
                        data-testid="workspace-card"
                        aria-label={l10n.getString('workspace-card-no-access-aria', { name: ws.name })}
                      >
                        <div className="workspace-card-key-hint">{idx + 1}</div>
                        <div className="workspace-card-row">
                          <div className="workspace-card-icon">
                            <div className="workspace-card-icon-inner">{getIcon(ws.type_key)}</div>
                          </div>
                          <div className="workspace-card-body">
                            <div className="workspace-card-title">
                              <h2 className="workspace-card-name">{ws.name}</h2>
                            </div>
                            <div className="workspace-card-text">
                              <p className="workspace-card-desc">{ws.description}</p>
                            </div>
                            <div className="workspace-card-actions">
                              <span className="workspace-card-badge">
                                <Localized id="workspace-card-no-access-badge"><span>Not available</span></Localized>
                              </span>
                            </div>
                          </div>
                        </div>
                      </div>
                    );
                  }

                  return (
                    <div className="workspace-card-container" key={ws.type_key}>
                      <button
                        type="button"
                        aria-current={isActive ? 'true' : undefined}
                        className={`workspace-card ${colorClass}${isActive ? ' workspace-card--active' : ''}`}
                        data-testid="workspace-card"
                        onClick={(e) => handleCardClick(ws.type_key, e)}
                        aria-label={l10n.getString('workspace-card-open-aria', { name: ws.name })}
                      >
                        <div className="workspace-card-key-hint">{idx + 1}</div>
                        {isActive && (
                          <div className="workspace-card-active-dot" aria-label={requiredLocalized(l10n, 'workspace-card-active-aria')}>
                            <svg viewBox="0 0 24 24" fill="currentColor" width="10" height="10" aria-hidden="true">
                              <circle cx="12" cy="12" r="6" />
                            </svg>
                          </div>
                        )}
                        <div className="workspace-card-row">
                          <div className="workspace-card-icon">
                            <div className="workspace-card-icon-inner">{getIcon(ws.type_key)}</div>
                          </div>
                          <div className="workspace-card-body">
                            <div className="workspace-card-title">
                              <h2 className="workspace-card-name">{ws.name}</h2>
                            </div>
                            <div className="workspace-card-text">
                              <p className="workspace-card-desc">{ws.description}</p>
                            </div>
                            <div className="workspace-card-actions" />
                          </div>
                        </div>
                        <div className="workspace-card-overlay" aria-hidden="true">
                          {/* Capped at MAX_DIGIT_SHORTCUT: a card past the ninth is real, but
                              no single keypress can name it -- the handler maps one key
                              character with parseInt(e.key, 10) - 1. The label is the part
                              that was wrong, so the label stops advertising it. */}
                          {idx < MAX_DIGIT_SHORTCUT && (
                            <span className="workspace-card-overlay-hint">
                              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true" width="12" height="12">
                                <rect x="2" y="4" width="20" height="16" rx="2" />
                                <path d="M6 8h.01M10 8h.01M14 8h.01M18 8h.01" />
                                <path d="M6 12h.01M10 12h.01M14 12h.01M18 12h.01" />
                              </svg>
                              <Localized id="workspace-home-shortcut-hint" vars={{ key: `${idx + 1}` }}>
                                <span>Press {idx + 1} to open</span>
                              </Localized>
                            </span>
                          )}
                        </div>
                      </button>
                      {/* Sibling, NOT child: a <button> inside the card <button> makes the
                          pin ambiguous to keyboard and screen-reader users. `aria-pressed`
                          replaces the old `role="button" tabIndex={0}` span, which needed a
                          hand-rolled Enter/Space handler to be operable at all. */}
                      <button
                        type="button"
                        className={`workspace-card-pin-btn${pinnedKeys.has(ws.type_key) ? ' workspace-card-pin-btn--pinned' : ''}`}
                        onClick={() => togglePin(ws.type_key)}
                        aria-pressed={pinnedKeys.has(ws.type_key)}
                        aria-label={pinnedKeys.has(ws.type_key) ? l10n.getString('workspace-card-unpin-aria', { name: ws.name }) : l10n.getString('workspace-card-pin-aria', { name: ws.name })}
                      >
                        <svg viewBox="0 0 24 24" fill={pinnedKeys.has(ws.type_key) ? 'currentColor' : 'none'} stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="14" height="14" aria-hidden="true">
                          <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2" />
                        </svg>
                      </button>
                    </div>
                  );
                })}

                {/* ── Add workspace card is not shown when workspaces
                   exist — per the home-screen rules, owner/admin/manager
                   see it only on the empty state, and staff never sees it. */}
              </div>
            </div>

            {/* ── Section 2: Tools (grouped, role/tier-gated) ───── */}
            {toolGroups.length > 0 && (
              <ToolsCategoryGrid
                groups={toolGroups}
                onNavigate={handleShortcutNav}
                getAriaLabel={(key) => l10n.getString(key)}
              />
            )}
          </div>
        )}
    </>
  );
}

export default function WorkspaceHome() {
  const { l10n } = useLocalization();
  // The context default is the product default (Indonesian); the
  // undefined-safe fallback belongs in dashboardActivationUrl.
  const locale = useContext(LocaleContext).locale;
  const { availableWorkspaces, loading, error, retry, setActiveWorkspace, lastWorkspace } = useWorkspace();
  const { session, logout } = useAuth();
  const gridRef = useRef<HTMLDivElement>(null);
  const ripplesRef = useRef<HTMLSpanElement[]>([]);
  const rippleTimersRef = useRef<number[]>([]);
  const [showLogoutModal, setShowLogoutModal] = useState(false);

  const roleName = (session?.role_name ?? '').toLowerCase();
  const userId = session?.user_id ?? '';

  // ── Favorites & last-used state ────────────────────────────────

  const [pinnedKeys, setPinnedKeys] = useState<Set<string>>(() => loadPins(userId));
  const [lastUsedMap, setLastUsedMap] = useState<Record<string, number>>(() => loadLastUsed(userId));

  const pinnedKeysRef = useRef(pinnedKeys);
  const lastUsedMapRef = useRef(lastUsedMap);

  useEffect(() => { pinnedKeysRef.current = pinnedKeys; }, [pinnedKeys]);
  useEffect(() => { lastUsedMapRef.current = lastUsedMap; }, [lastUsedMap]);

  const togglePin = useCallback((key: string) => {
    const next = new Set(pinnedKeysRef.current);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    pinnedKeysRef.current = next;
    setPinnedKeys(next);
    savePins(next, userId);
  }, [userId]);

  const recordLastUsed = useCallback((key: string) => {
    const next = { ...lastUsedMapRef.current, [key]: Date.now() };
    lastUsedMapRef.current = next;
    setLastUsedMap(next);
    saveLastUsed(next, userId);
  }, [userId]);

  // Sort workspaces: pinned first (by pin order), then by last-used, then by static order
  const sortedWorkspaces = useMemo(() => {
    const pinnedArr: typeof availableWorkspaces = [];
    const unpinnedArr: typeof availableWorkspaces = [];

    // The admin workspace is not shown on the home screen — its features
    // (settings, analytics, reports) are accessible via the Tools section below.
    const visible = availableWorkspaces.filter((ws) => ws.type_key !== 'admin');

    for (const ws of visible) {
      if (pinnedKeys.has(ws.type_key)) {
        pinnedArr.push(ws);
      } else {
        unpinnedArr.push(ws);
      }
    }

    unpinnedArr.sort((a, b) => {
      const aLast = lastUsedMap[a.type_key] ?? 0;
      const bLast = lastUsedMap[b.type_key] ?? 0;
      if (aLast !== bLast) return bLast - aLast;
      return (WS_ORDER[a.type_key] ?? 99) - (WS_ORDER[b.type_key] ?? 99);
    });

    return [...pinnedArr, ...unpinnedArr];
  }, [availableWorkspaces, pinnedKeys, lastUsedMap]);

  // ── Role-based access ────────────────────────────────────────

  /** Staff badge/shortcut role — checkout-only, never manages workspaces. */
  const isStaffRole =
    roleName === 'staff' || roleName === 'role-staff';

  /** Management roles (owner/admin/manager) may add workspaces — but only
   *  when no workspace is available yet (per the home-screen rules). Staff
   *  never sees the Add card, even on an empty list.
   *
   *  Routed through `roleAtLeast` so this gate and the tools gates below read
   *  ONE vocabulary; the inline form was equivalent only because `'manager'`
   *  is a known floor, and would have failed OPEN for an unrecognised one.
   *  Home-stricter is the documented policy
   *  (`features/workspaces/tools.tsx:20-31`,
   *  `.agents/archived/done-todo/done-todo-tools.md:733`): this card is
   *  a front door deliberately stricter than the route, so hiding it here does
   *  NOT mean the route would refuse. Owner ruling 2026-09-20
   *  (`done-todo-owner-rulings.md` R20): the rank stays authoritative for the home
   *  grid, and the policy is cited at the site. */
  // The empty-state quick presets set a type key with NO registered instance,
  // so they cannot mint a session. The adjacent Add Workspace card opens the
  // desktop-only topology editor. On Android the honest empty state is the
  // contact-admin guidance, not three buttons that lead to dead routes.
  const canAddWorkspace = !isTabletShell() && roleAtLeast(roleName, 'manager') && sortedWorkspaces.length === 0;

  // ── Tools gates (.agents/archived/done-todo/done-todo-tools.md role/tier matrix) ─────────────

  // C2.2/§B: capabilities + lifecycle state drive the tier and validity
  // gates. The §B admin gate (useAdminGate) locks administrative tools
  // the moment the subscription leaves `active` — grace never re-opens
  // them, and a missing/invalid subscription fails closed.
  const { caps, state: subscriptionState } = useSubscription();
  const { locked: adminLocked } = useAdminGate();

  // The decision lives in tools.tsx (`resolveToolLock`) beside the catalogue
  // it polices — extracted so the loading behaviour can be pinned data-level.
  // See the resolver's comment for why `loading` must stay open through the
  // ENTIRE gate, not just the validity half.
  const toolLock = useCallback(
    (tool: ToolItem): ToolLockReason | 'none' | 'hidden' =>
      resolveToolLock(tool, {
        roleName,
        subscriptionState: subscriptionState ?? 'unavailable',
        capsTier: caps?.tier,
        adminLocked,
      }),
    [roleName, subscriptionState, caps, adminLocked],
  );

  // Only owner/admin/manager roles see the Tools section at all — staff and
  // auditor operate the assigned workspaces below, never the admin tools.
  // Same one-vocabulary rule and the same home-stricter policy citation as
  // `canAddWorkspace` above — see `features/workspaces/tools.tsx:20-31`.
  const canSeeTools = roleAtLeast(roleName, 'manager');

  // Tools the tablet shell cannot run are filtered out rather than shown
  // broken — see `runsOnThisShell` for which and why.
  const toolGroups = useMemo(() => {
    if (!canSeeTools) return [];
    return TOOL_GROUP_ORDER.map((groupId) => ({
      id: groupId as ToolGroupId,
      tools: TOOLS.filter((t) => t.group === groupId && runsOnThisShell(t.id))
        .map((tool) => ({ tool, lock: toolLock(tool) }))
        // Type predicate, not a plain boolean: it must NARROW the element
        // type to the union ToolsCategoryGrid accepts — with a boolean
        // filter 'hidden' lingers in the type and the prop never checks.
        .filter(
          (entry): entry is { tool: ToolItem; lock: ToolLockReason | 'none' } =>
            entry.lock !== 'hidden',
        ),
    })).filter((group) => group.tools.length > 0);
  }, [canSeeTools, toolLock]);
  // (The old `visibleTools` flat-memo existed only to guard the inline
  // Tools block; ToolsCategoryGrid null-guards on empty groups itself.)

  // ── Exit animation orchestration for smooth page transitions ────
  const [isExiting, setIsExiting] = useState(false);
  const exitTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  // The navigation the running animation is holding. Unmount cancels the
  // ANIMATION, never the intent: see the cleanup below.
  const pendingNavRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    return () => {
      if (exitTimerRef.current !== null) {
        clearTimeout(exitTimerRef.current);
        // The operator asked for this navigation before whatever unmounted the
        // screen did. The actions are window/context-level and safe past
        // unmount, so fire instead of dropping: otherwise any unmount inside
        // the 150ms window (session expiry, a shell-level route change) would
        // swallow the click without a trace.
        pendingNavRef.current?.();
        pendingNavRef.current = null;
      }
    };
  }, []);

  const navigateWithExit = useCallback(
    (action: () => void) => {
      if (isExiting) return;
      setIsExiting(true);
      const delay = animDuration(150);
      if (delay === 0) {
        action();
        return;
      }
      pendingNavRef.current = action;
      exitTimerRef.current = setTimeout(() => {
        pendingNavRef.current = null;
        action();
      }, delay);
    },
    [isExiting],
  );

  // ── Shortcut navigation to tools ──────────────────────────────
  //
  // The Tools cards reach two DIFFERENT kinds of destination, and they need
  // different navigation:
  //
  //  - a registered FULLSCREEN page (staff, roles, locations, terminals,
  //    shifts, memos, promotions, analytics, dashboard, audit-log, settings,
  //    topology) renders on its own, outside any workspace. Setting a
  //    workspace for it is not just redundant, it is ACTIVELY WRONG: the
  //    shell's workspace-rebind effect fires on the change and overwrites
  //    the route the hash just set. Measured 2026-10-05 on the tablet — the
  //    Staff Management card set '#/staff' and then
  //    setActiveWorkspace('admin') rebound the shell to the admin
  //    workspace's own screen ('settings'), so the Settings hub rendered and
  //    Staff Management was unreachable.
  //
  //  - a deep link into the Settings hub ('settings/...'). These have no page
  //    of their own, so the hub must be open for them to resolve — hence the
  //    workspace switch, which is what makes the hub's route reachable.
  //
  // Deciding from the registration (never a hand-kept list) keeps this in
  // step with registerPage: a tool that becomes fullscreen later stops
  // forcing a workspace without an edit here.
  const handleShortcutNav = useCallback(
    (route: string) => {
      navigateWithExit(() => {
        window.location.hash = `#/${route}`;
        // Only a non-fullscreen destination (a Settings-hub deep link) needs
        // a workspace to render into.
        if (getPage(route)?.fullscreen !== true) {
          setActiveWorkspace('admin');
        }
      });
    },
    [setActiveWorkspace, navigateWithExit],
  );

  const canAccess = useCallback(
    (_key: string): boolean => {
      // Deliberately ignores the subscription state. Workspaces stay openable
      // while the tools grid locks — offline-first POS continuity is the point:
      // a merchant must always be able to reach the till, which is why the
      // licence notice below says "Tools below stay locked" and not "everything
      // is locked". The entitlement gate lives on the TOOLS (`canAccessTool`),
      // never here; do not "fix" this into a lockout.

      switch (roleName) {
        case 'owner': case 'role-owner':
        case 'admin': case 'role-admin':
        case 'manager': case 'role-manager':
        case 'staff': case 'role-staff':
        case 'auditor': case 'role-auditor':
          return true;
        default:
          return false;
      }
    },
    [roleName],
  );

  const greeting = useMemo(() => pickGreeting(), []);
  const displayName = session?.display_name ?? '';
  const showSkeleton = loading;
  const { toggleFullscreen } = useFullscreen();

  // ── Logout confirmation ────────────────────────────────────────

  const handleLogoutClick = useCallback(() => { setShowLogoutModal(true); }, []);
  const handleLogoutCancel = useCallback(() => { setShowLogoutModal(false); }, []);
  const handleLogoutConfirm = useCallback(() => { setShowLogoutModal(false); logout(); }, [logout]);

  // ── Ripple cleanup on unmount ──────────────────────────────

  useEffect(() => {
    return () => {
      rippleTimersRef.current.forEach((t) => clearTimeout(t));
      rippleTimersRef.current = [];
      ripplesRef.current.forEach(r => r.remove());
      ripplesRef.current = [];
    };
  }, []);

  // ── Workspace activation + click ripple ─────────────────────────

  const activateWorkspace = useCallback(
    (key: string): boolean => {
      if (!canAccess(key)) return false;
      navigateWithExit(() => {
        recordLastUsed(key);
        setActiveWorkspace(key);
      });
      return true;
    },
    [canAccess, recordLastUsed, setActiveWorkspace, navigateWithExit],
  );

  const handleCardClick = useCallback(
    (key: string, e: React.MouseEvent<HTMLButtonElement>) => {
      if (!activateWorkspace(key)) return;
      const card = e.currentTarget;
      const rect = card.getBoundingClientRect();

      const ripple = document.createElement('span');
      ripple.className = 'workspace-card-ripple';
      const size = Math.max(rect.width, rect.height);
      const clickX = e.clientX !== 0 ? e.clientX : rect.left + rect.width / 2;
      const clickY = e.clientY !== 0 ? e.clientY : rect.top + rect.height / 2;
      ripple.style.width = ripple.style.height = `${size}px`;
      ripple.style.left = `${clickX - rect.left - size / 2}px`;
      ripple.style.top = `${clickY - rect.top - size / 2}px`;
      card.appendChild(ripple);
      ripplesRef.current.push(ripple);

      const removeRipple = () => {
        if (ripple.parentNode) ripple.remove();
        ripplesRef.current = ripplesRef.current.filter(r => r !== ripple);
      };

      let timer: number | undefined;
      const cleanup = () => {
        if (timer !== undefined) {
          clearTimeout(timer);
          rippleTimersRef.current = rippleTimersRef.current.filter(t => t !== timer);
          timer = undefined;
        }
        removeRipple();
      };

      ripple.addEventListener('animationend', cleanup);
      timer = window.setTimeout(cleanup, 600);
      rippleTimersRef.current.push(timer);
    },
    [activateWorkspace],
  );

  // ── Keyboard navigation ──────────────────────────────────────

  useEffect(
    () => installWorkspaceGridKeyboard(gridRef.current, sortedWorkspaces, canAccess, activateWorkspace),
    [sortedWorkspaces, canAccess, activateWorkspace],
  );

  // ── Clear stale focus on mount ─────────────────────────────────
  useEffect(() => {
    if (document.activeElement && document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  }, []);

  // ── Shared floating layer props ────────────────────────────────

  // The toolbar profile button opens the signed-in user's OWN account settings, the same
  // registered page the Tools grid reaches for 'staff'. Wrapped, not passed directly:
  // `handleShortcutNav` takes a ROUTE, and an onClick hands it the MouseEvent.
  const openProfile = useCallback(
    () => handleShortcutNav('staff'),
    [handleShortcutNav],
  );

  const floatingProps = {
    session, displayName, roleName, l10n,
    toggleFullscreen, handleLogoutClick, onOpenProfile: openProfile, error, retry, greeting,
  };

  // ── Loading state ────────────────────────────────────────────

  if (showSkeleton) {
    return (
      <div className="workspace-home" data-testid="workspace-home">
        <LayerBackground />
        <div className="ws-layer-content">
          <div className="ws-header">
            <LayerFloatingButtons {...floatingProps} />
          </div>
          <div className="ws-main">
            <header className="workspace-home-header">
              <OrgSelector />
            </header>
            <SkeletonGrid />
          </div>
        </div>
        <span className="ws-sr-status" role="status" aria-live="polite">
          {loading ? requiredLocalized(l10n, 'workspace-home-loading') : error && !loading ? requiredLocalized(l10n, 'workspace-home-sr-error') : requiredLocalized(l10n, 'workspace-home-available', { count: sortedWorkspaces.length })}
        </span>
        <ConfirmDialog
          open={showLogoutModal}
          onCancel={handleLogoutCancel}
          onConfirm={handleLogoutConfirm}
          title={l10n.getString('workspace-home-logout-confirm-title')}
          message={l10n.getString('workspace-home-logout-confirm-desc')}
          variant="warning"
          confirmLabel={l10n.getString('workspace-home-logout-confirm-confirm')}
          cancelLabel={l10n.getString('workspace-home-logout-confirm-cancel')}
        />
      </div>
    );
  }

  // ── Main render ─────────────────────────────────────────────

  return (
    <div
      className={`workspace-home${isExiting ? ' workspace-home--exiting' : ''}`}
      data-testid="workspace-home"
    >
      <LayerBackground />

      <div className="ws-layer-content">
        <div className="ws-header">
          <LayerFloatingButtons {...floatingProps} />
        </div>
        <div className="ws-main">
          <header className="workspace-home-header">
            {/* The pre-session org picker (SaaS-3 L194) must stay reachable
                after the list resolves: the operator is still pre-session until
                a workspace is opened, and the choice rides into the next
                create_session. The skeleton mounts it too — but a list that
                resolves in milliseconds would otherwise never show it, which
                is how the selector became effectively invisible. */}
            <OrgSelector />
          </header>

          {/* The page's one <h1>. The design has no visible page title -- the header
              holds the OrgSelector and each section carries its own -- so it renders
              visually hidden and nothing moves. It is NOT decoration: axe's
              `page-has-heading-one` fails a page with no level-one heading, and this
              screen had 0 <h1> against 7 <h2>. The rule never said so because it lands
              in axe's INCOMPLETE bucket ("Page should contain a level-one heading") and
              jest-axe's toHaveNoViolations() reads `violations` only -- measured
              2026-10-26, all 123 a11y cases green over a page with no heading. */}
          <h1 className="workspace-sr-only">
            <Localized id="workspace-home-page-title"><span>Workspaces</span></Localized>
          </h1>

          <WorkspaceLicenceNotice subscriptionState={subscriptionState} locale={locale} />

          <WorkspaceHomeBody
            error={error}
            retry={retry}
            sortedWorkspaces={sortedWorkspaces}
            canAddWorkspace={canAddWorkspace}
            isStaffRole={isStaffRole}
            toolGroups={toolGroups}
            handleShortcutNav={handleShortcutNav}
            setActiveWorkspace={setActiveWorkspace}
            gridRef={gridRef}
            canAccess={canAccess}
            lastWorkspace={lastWorkspace}
            handleCardClick={handleCardClick}
            pinnedKeys={pinnedKeys}
            togglePin={togglePin}
          />
        </div>
      </div>

      {/* Layer 5: Overlays */}
      <ConfirmDialog
        open={showLogoutModal}
        onCancel={handleLogoutCancel}
        onConfirm={handleLogoutConfirm}
        title={l10n.getString('workspace-home-logout-confirm-title')}
        message={l10n.getString('workspace-home-logout-confirm-desc')}
        variant="warning"
        confirmLabel={l10n.getString('workspace-home-logout-confirm-confirm')}
        cancelLabel={l10n.getString('workspace-home-logout-confirm-cancel')}
      />
    </div>
  );
}

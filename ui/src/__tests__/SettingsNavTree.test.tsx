// ── SettingsNavTree tests — FLAT settings IA ─────────────────────
//
// The category accordion is gone: the sidebar is ONE role="list" of
// 14 pages in a fixed order (general, license-subscription, devices-
// connectivity, business-defaults, features-modules, security-account,
// data-sync, data-management [subpage, Plus], sync-status [subpage,
// Plus], sync-conflicts [subpage], offline-queue [subpage],
// tax-configuration, exchange-rates, system-diagnostics). These tests
// assert that mandated reality:
// order, roles, subpage/minimumTier marking, pins, flat Fuse search (both
// locales), flat keyboard cycling, the resize separator, and the
// per-key debounced localStorage persistence.
//
// Labels are NEVER pinned to English strings in expectations: they are
// resolved from the REAL settings.ftl / settings.id.ftl raw imports
// through the ftlResolve() helper below, so copy edits keep the suite
// green while a missing key fails loudly.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, act, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import SettingsNavTree, {
  NAV_ITEMS,
  NAV_L10N_KEYS,
} from '@/features/settings/SettingsNavTree';
import settingsFtl from '@/locales/settings.ftl?raw';
import settingsIdFtl from '@/locales/settings.id.ftl?raw';

// ── Mocks ────────────────────────────────────────────────────────

const { fluentState } = vi.hoisted(() => ({
  // Shared mock locale: 'en' by default; Indonesian scenario flips it to 'id'.
  fluentState: { locale: 'en' as string },
}));

vi.mock('@fluent/react', () => ({
  useLocalization: () => ({
    l10n: {
      getString: (key: string, args?: Record<string, unknown>) => {
        // Indonesian scenario: serve the id bundle so the component's
        // localized-search index is built from translated labels.
        if (fluentState.locale === 'id') {
          const idText = ftlResolve(
            settingsIdFtl,
            key,
            (args ?? {}) as Record<string, string | number>,
          );
          if (idText) return idText;
        }
        // Default: resolve from the REAL English bundle. Expectations are
        // computed with the same resolver, so no test pins English wording.
        return ftlResolve(settingsFtl, key, (args ?? {}) as Record<string, string | number>);
      },
    },
  }),
  Localized: ({
    children,
  }: {
    id?: string;
    children: React.ReactNode;
    vars?: Record<string, string | number>;
    attrs?: Record<string, boolean>;
  }) => <>{children}</>,
}));

vi.mock('@/hooks/useFocusTrap', () => ({
  useFocusTrap: vi.fn(),
}));

vi.mock('@/app/Tooltip', () => ({
  default: ({
    children,
  }: {
    children: React.ReactNode;
    content?: string;
    showDelay?: number;
    fit?: string;
    portal?: boolean;
  }) => <>{children}</>,
}));

// The sidebar reads the tenant tier for its plan badges. Mocked as a mutable
// holder so a test can pin the tier it is asserting about — the badge is
// CONDITIONAL on the subscription falling short, so "is it rendered" is only
// meaningful against a known tier.
const { subscriptionState } = vi.hoisted(() => ({
  subscriptionState: { tier: 'free' as string | null },
}));

vi.mock('@/contexts/SubscriptionContext', () => ({
  useSubscription: () => ({
    caps: subscriptionState.tier === null ? null : { tier: subscriptionState.tier },
    state: 'active',
  }),
}));

// ── Default props ────────────────────────────────────────────────

const defaultProps = {
  activeSection: 'general',
  onNavigate: vi.fn(),
  searchQuery: '',
  onSearchChange: vi.fn(),
  mobileSidebarOpen: false,
  onMobileClose: vi.fn(),
};

// ── FTL resolver helpers ─────────────────────────────────────────

/** Raw Fluent message body for a key (multi-line continuations joined). */
function ftlMessage(ftlRaw: string, key: string): string {
  const lines = ftlRaw.split('\n');
  const start = lines.findIndex((l) => l.startsWith(key + ' =') || l.startsWith(key + '='));
  if (start === -1) return '';
  const rawValue = lines[start]!.slice(key.length + 1).trim();
  // Drop the leading "=" produced when the message uses the "{key} = {value}"
  // form so the resolver mirrors what the real Fluent bundle returns.
  const parts = [rawValue.startsWith('=') ? rawValue.slice(1).trim() : rawValue];
  for (let i = start + 1; i < lines.length; i++) {
    const line = lines[i]!;
    if (line.startsWith('#') || /^\S/.test(line)) break;
    parts.push(line.trim());
  }
  return parts.join(' ');
}

/** Resolve a simple Fluent message: [one]/[other] selects on $count plus $var placeables. */
function ftlResolve(ftlRaw: string, key: string, vars: Record<string, string | number> = {}): string {
  let text = ftlMessage(ftlRaw, key);
  for (;;) {
    const open = text.search(/\{\s*\$\w+\s*->/);
    if (open === -1) break;
    let depth = 0;
    let close = open;
    for (let i = open; i < text.length; i++) {
      if (text[i] === '{') depth++;
      else if (text[i] === '}') { depth--; if (depth === 0) { close = i; break; } }
    }
    const expr = text.slice(open, close + 1);
    const m = /\{\s*\$(\w+)\s*->/.exec(expr)!;
    const body = expr.slice(m[0].length, -1);
    const wanted = Number(vars[m[1]!]) === 1 ? 'one' : 'other';
    const chunks = body.split(/\[([^\]]+)\]/); // [pre, key1, text1, *key2, text2, ...]
    let chosen = '';
    for (let k = 1; k < chunks.length; k += 2) {
      const rawKey = chunks[k]!.trim();
      const keyName = rawKey.replace(/^\*/, '');
      if (rawKey.startsWith('*')) chosen = chunks[k + 1] ?? '';
      if (keyName === wanted) { chosen = chunks[k + 1] ?? ''; break; }
    }
    text = text.slice(0, open) + chosen + text.slice(close + 1);
  }
  text = text.replace(/\{\s*\$(\w+)\s*\}/g, (_m, name: string) => String(vars[name] ?? ''));
  return text.replace(/\s+/g, ' ').trim();
}

/** Expected localized announcement text, resolved from the real English bundle. */
function announceFtl(key: string, vars: Record<string, string | number> = {}): string {
  return ftlResolve(settingsFtl, key, vars);
}

/** The English-locale accessible name the component gives a nav item. */
function labelOf(key: string): string {
  const l10nKey = NAV_L10N_KEYS[key] ?? '';
  return ftlResolve(settingsFtl, l10nKey);
}

/** The Indonesian accessible name for a nav item (id bundle). */
function idLabelOf(key: string): string {
  const l10nKey = NAV_L10N_KEYS[key] ?? '';
  return ftlResolve(settingsIdFtl, l10nKey);
}

/** Get all nav item buttons within the sidebar (flat disclosure items). */
function getNavItems(root: ParentNode = document): HTMLButtonElement[] {
  const sidebar = screen.getByTestId('settings-sidebar');
  const scope = root === document ? sidebar : (root.contains(sidebar) ? sidebar : root);
  return Array.from(scope.querySelectorAll<HTMLButtonElement>('button.settings-nav-item'));
}

/** Keys of the visible nav item buttons, in DOM order (matched via the
 *  bundle-resolved label of the locale the mock is currently serving). */
function visibleNavKeys(root: ParentNode = document): string[] {
  const names = getNavItems(root).map((b) => b.getAttribute('aria-label') ?? '');
  return names.map((name) => {
    const item = NAV_ITEMS.find((n) => {
      const label = fluentState.locale === 'id' ? idLabelOf(n.key) : labelOf(n.key);
      return label === name;
    });
    return item ? item.key : '(unknown)';
  });
}

/** Get the currently active nav item by aria-current="page". */
function getActiveNavItem(): HTMLElement {
  const el = document.querySelector<HTMLElement>('[data-testid="settings-sidebar"] [aria-current="page"]');
  if (!el) throw new Error('no nav item carries aria-current="page"');
  return el;
}

/** Fire a keyboard event on a target element (defaults to document).
 *  Events bubble to document, matching the component's document-level
 *  keydown listener. */
function fireKey(key: string, dispatchTarget: EventTarget = document) {
  const event = new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true });
  dispatchTarget.dispatchEvent(event);
  return event;
}

// ── Tests ────────────────────────────────────────────────────────

describe('SettingsNavTree (flat IA)', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    // Default to English for every test unless a scenario opts into 'id'.
    fluentState.locale = 'en';
  });

  // ── Render: the mandated flat list ───────────────────────────

  it('renders every nav item as ONE flat role=list in the mandated order', () => {
    render(<SettingsNavTree {...defaultProps} />);

    const sidebar = screen.getByTestId('settings-sidebar');

    // ONE flat list; every NAV_ITEMS entry visible without expanding anything.
    const lists = Array.from(sidebar.querySelectorAll('[role="list"]'));
    expect(lists).toHaveLength(1);
    const list = lists[0]!;
    // Derived from NAV_ITEMS, not a literal: the flat IA is expected to grow, and a
    // hardcoded length turns each added page into several red cases across this file
    // (round 155 added 'email-reports' and broke exactly that way). The ORDER
    // assertion below is the real contract.
    expect(list.querySelectorAll('[role="listitem"]')).toHaveLength(NAV_ITEMS.length);

    // The mandated key order, asserted against the DOM via bundle-resolved names.
    expect(NAV_ITEMS.map((n) => n.key)).toEqual([
      'general',
      'license-subscription',
      'devices-connectivity',
      'business-defaults',
      'features-modules',
      'security-account',
      'data-sync',
      'data-management',
      'sync-status',
      'sync-conflicts',
      'offline-queue',
      'tax-configuration',
      'exchange-rates',
      'system-diagnostics',
      // Round 155: the email-report scheduling screen, orphaned by the flat-IA
      // rebuild without a nav entry. Appended at the END rather than placed beside
      // its settings siblings, because every existing deep link and every test
      // that names a position refers to this order.
      'email-reports',
      // Round 158: the appearance section the flat-IA rebuild dropped, restored
      // with its screen. Appended at the end like email-reports, for the same reason.
      'appearance',
      // Round 159: the Local API section, dropped by the same rebuild and now restored.
      'local-api',
      // General Ledger: the ledger foundation screen, appended at the end
      // like the restored sections above so existing positions do not move.
      'general-ledger',
    ]);
    expect(visibleNavKeys()).toEqual(NAV_ITEMS.map((n) => n.key));

    // Each item is reachable by its accessible name (from settings.ftl, via
    // the same resolver the assertions use).
    for (const item of NAV_ITEMS) {
      expect(screen.getByRole('button', { name: labelOf(item.key) })).toBeInTheDocument();
    }
  });

  it('keeps every nav item key unique with a label key defined in BOTH locale bundles', () => {
    // NAV_ITEMS is the single registry; a duplicated key would render twice,
    // and a missing NAV_L10N_KEYS entry would render its raw key as the label.
    const itemKeys = NAV_ITEMS.map((item) => item.key);
    expect(itemKeys).toHaveLength(new Set(itemKeys).size);

    for (const key of itemKeys) {
      const l10nKey = NAV_L10N_KEYS[key];
      expect(l10nKey, key + ' has no NAV_L10N_KEYS entry').toBeTruthy();
      const pattern = new RegExp('^' + l10nKey + '\\s*=', 'm');
      expect(pattern.test(settingsFtl), l10nKey + ' missing from settings.ftl').toBe(true);
      expect(pattern.test(settingsIdFtl), l10nKey + ' missing from settings.id.ftl').toBe(true);
    }
  });

  it('leaves no category-accordion or tree residue anywhere in the sidebar', () => {
    render(<SettingsNavTree {...defaultProps} activeSection="exchange-rates" />);

    const sidebar = screen.getByTestId('settings-sidebar');
    // Category era: headers, chevrons, count badges, collapse-all control.
    expect(sidebar.querySelector('.settings-sidebar-section-header')).toBeNull();
    expect(sidebar.querySelector('.settings-sidebar-chevron')).toBeNull();
    expect(sidebar.querySelector('.settings-sidebar-count')).toBeNull();
    expect(sidebar.querySelector('.settings-sidebar-collapse-all')).toBeNull();
    expect(sidebar.querySelector('[aria-expanded]')).toBeNull();
    expect(sidebar.querySelector('[aria-controls]')).toBeNull();
    // Tree era: no tree roles or level/selection attributes survive.
    expect(screen.queryByRole('tree')).toBeNull();
    expect(screen.queryByRole('treegrid')).toBeNull();
    expect(screen.queryByRole('treeitem')).toBeNull();
    expect(screen.queryByRole('grid')).toBeNull();
    expect(screen.queryByRole('region')).toBeNull();
    expect(sidebar.querySelector('[aria-selected]')).toBeNull();
    expect(sidebar.querySelector('[aria-level]')).toBeNull();
    expect(sidebar.querySelector('[aria-posinset]')).toBeNull();
    expect(sidebar.querySelector('[aria-setsize]')).toBeNull();
    // aria-level on any heading (the old category headers used h2s inside buttons).
    expect(document.querySelector('[data-testid="settings-sidebar"] h2')).toBeNull();
  });

  it('marks the active section with aria-current="page" and nothing else', () => {
    render(<SettingsNavTree {...defaultProps} activeSection="tax-configuration" />);

    const active = getActiveNavItem();
    expect(active).toHaveAttribute('aria-label', labelOf('tax-configuration'));
    expect(active.classList.contains('settings-nav-item--active')).toBe(true);
    expect(getNavItems().filter((b) => b.hasAttribute('aria-current'))).toHaveLength(1);
  });

  it('marks drill-down pages with the --subpage class and top-level pages without it', () => {
    render(<SettingsNavTree {...defaultProps} />);

    const subpageKeys = ['data-management', 'sync-status', 'sync-conflicts', 'offline-queue'];
    for (const item of getNavItems()) {
      const key = visibleNavKeys().find((k) => labelOf(k) === item.getAttribute('aria-label'));
      if (!key) throw new Error('nav button did not map to a known key: ' + item.getAttribute('aria-label'));
      const hasClass = item.classList.contains('settings-nav-item--subpage');
      expect(hasClass, key + ' subpage class').toBe(subpageKeys.includes(key));
    }
  });

  it('marks exactly data-management and sync-status with a minimumTier', () => {
    const tierGated = NAV_ITEMS.filter((n) => n.minimumTier).map((n) => n.key);
    expect(tierGated).toEqual(['data-management', 'sync-status']);
    for (const key of tierGated) {
      expect(NAV_ITEMS.find((n) => n.key === key)?.minimumTier).toBe('plus');
    }
    // offline-queue is a subpage but NOT tier-gated — it is the LOCAL pending-
    // writes queue, which works on every tier. The two marks are independent.
    expect(NAV_ITEMS.find((n) => n.key === 'offline-queue')?.minimumTier).toBeUndefined();
  });

  it('shows the plan badge only for tiers BELOW the minimumTier', () => {
    // The badge means "you do not have this", not "this exists". Free sees
    // both; Plus and above see neither, because they already own the feature.
    const badgeCountFor = (tier: string | null) => {
      subscriptionState.tier = tier;
      const { unmount } = render(<SettingsNavTree {...defaultProps} />);
      const n = document.querySelectorAll('.settings-nav-tier-badge').length;
      unmount();
      return n;
    };

    expect(badgeCountFor('free')).toBe(2);
    expect(badgeCountFor('plus')).toBe(0);
    expect(badgeCountFor('pro')).toBe(0);
    expect(badgeCountFor('premium')).toBe(0);
    expect(badgeCountFor('enterprise')).toBe(0);
    // No capability payload at all fails closed — the badge stays, rather
    // than a failed read silently granting a paid feature.
    expect(badgeCountFor(null)).toBe(2);
  });

  it('renders the plan badge as tier ARTWORK with an accessible plan name', () => {
    subscriptionState.tier = 'free';
    render(<SettingsNavTree {...defaultProps} />);

    const badges = document.querySelectorAll('.settings-nav-tier-badge');
    expect(badges).toHaveLength(2);
    for (const badge of badges) {
      // The artwork is decorative; the plan is stated in text for assistive tech.
      const img = badge.querySelector('img');
      expect(img).not.toBeNull();
      expect(img!.getAttribute('aria-hidden')).toBe('true');
      const srText = badge.querySelector('.settings-nav-sr-only');
      expect(srText).not.toBeNull();
      expect(srText!.textContent).toContain('plus');
    }
  });

  it('renders the sidebar landmark with its accessible name', () => {
    render(<SettingsNavTree {...defaultProps} />);
    const sidebar = screen.getByTestId('settings-sidebar');
    expect(sidebar).toHaveAttribute('aria-label', ftlResolve(settingsFtl, 'settings-sidebar-nav-aria'));
  });

  it('navigates when a nav item is clicked', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} />);

    await user.click(screen.getByRole('button', { name: labelOf('system-diagnostics') }));
    expect(onNavigate).toHaveBeenCalledWith('system-diagnostics');

    onNavigate.mockClear();
    await user.click(screen.getByRole('button', { name: labelOf('general') }));
    expect(onNavigate).toHaveBeenCalledWith('general');
  });

  // ── Pinned group ──────────────────────────────────────────────

  it('pins any page: the pinned group is a labeled list rendered ABOVE the main list', async () => {
    const user = userEvent.setup();
    render(<SettingsNavTree {...defaultProps} activeSection="tax-configuration" />);

    // Pin a page from its row's pin button (aria-label resolves with the English label).
    await user.click(screen.getByRole('button', { name: 'Pin ' + NAV_ITEMS.find((n) => n.key === 'tax-configuration')!.label }));

    const group = document.querySelector('[data-testid="settings-sidebar"] .settings-sidebar-pinned');
    expect(group).not.toBeNull();
    expect(group).toHaveAttribute('role', 'list');
    expect(group).toHaveAttribute('aria-label', ftlResolve(settingsFtl, 'settings-sidebar-pinned-group-aria'));
    expect(group!.querySelectorAll('[role="listitem"]')).toHaveLength(1);

    // The pinned group renders ABOVE the flat list (it is a shortcut strip).
    const list = document.querySelector('[data-testid="settings-sidebar"] .settings-nav-list');
    expect(list).not.toBeNull();
    // The no-bitwise disable that stood here was reported unused by npm run lint
    // (60 warnings, 0 errors; the only one of its kind): the rule is not enabled
    // in this project's eslint config, so the directive suppressed nothing while
    // claiming to. A suppression that does not suppress is worse than none -- it
    // reads as a considered exemption and is not one.
    expect(group!.compareDocumentPosition(list!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    // aria-current mirrors inside the pinned group too.
    expect(group!.querySelector('[aria-current="page"]')).not.toBeNull();
    // The pin persists immediately (pins are not debounced).
    expect(JSON.parse(localStorage.getItem('settings-pinned-sections') ?? '[]')).toEqual(['tax-configuration']);
  });

  it('a PINNED gated section still states its plan requirement', () => {
    // The pinned group renders icon + label but used to omit the plan badge, so
    // pinning "Sync Status" on a tier that lacks it made the row look entitled
    // — the requirement vanished with the pin. Both lists now share one
    // renderTierBadge, and this pins that the pinned copy keeps its badge.
    subscriptionState.tier = 'free';
    localStorage.setItem('settings-pinned-sections', JSON.stringify(['sync-status']));
    render(<SettingsNavTree {...defaultProps} />);

    const group = document.querySelector('[data-testid="settings-sidebar"] .settings-sidebar-pinned');
    expect(group).not.toBeNull();
    const badge = group!.querySelector('.settings-nav-tier-badge');
    expect(badge, 'the pinned gated row must still carry its plan badge').not.toBeNull();
    expect(badge!.querySelector('img')).not.toBeNull();

    // And the same row in the MAIN list carries one too — i.e. both copies
    // agree, which is the drift this guards against.
    const mainList = document.querySelector('[data-testid="settings-sidebar"] .settings-nav-list');
    expect(mainList!.querySelectorAll('.settings-nav-tier-badge').length).toBeGreaterThan(0);
  });

  it('a PINNED ungated section carries no plan badge', () => {
    subscriptionState.tier = 'free';
    localStorage.setItem('settings-pinned-sections', JSON.stringify(['general']));
    render(<SettingsNavTree {...defaultProps} />);

    const group = document.querySelector('[data-testid="settings-sidebar"] .settings-sidebar-pinned');
    expect(group).not.toBeNull();
    expect(group!.querySelector('.settings-nav-tier-badge')).toBeNull();
  });

  it('unpins from the pinned group, restoring the plain flat list', async () => {
    const user = userEvent.setup();
    localStorage.setItem('settings-pinned-sections', JSON.stringify(['data-sync', 'exchange-rates']));
    render(<SettingsNavTree {...defaultProps} />);

    const group = document.querySelector('[data-testid="settings-sidebar"] .settings-sidebar-pinned');
    expect(group!.querySelectorAll('[role="listitem"]')).toHaveLength(2);

    // A pinned page shows the Unpin control in BOTH mirrors (pinned group +
    // main list row); unpinned from the group mirror here.
    const dataSyncLabel = NAV_ITEMS.find((n) => n.key === 'data-sync')!.label;
    expect(screen.getAllByRole('button', { name: 'Unpin ' + dataSyncLabel })).toHaveLength(2);
    await user.click(within(group as HTMLElement).getByRole('button', { name: 'Unpin ' + dataSyncLabel }));
    expect(JSON.parse(localStorage.getItem('settings-pinned-sections') ?? '[]')).toEqual(['exchange-rates']);
    const exchangeLabel = NAV_ITEMS.find((n) => n.key === 'exchange-rates')!.label;
    const groupNow = document.querySelector('.settings-sidebar-pinned');
    expect(groupNow).not.toBeNull();
    await user.click(within(groupNow as HTMLElement).getByRole('button', { name: 'Unpin ' + exchangeLabel }));
    expect(document.querySelector('.settings-sidebar-pinned')).toBeNull();
    expect(JSON.parse(localStorage.getItem('settings-pinned-sections') ?? 'x')).toEqual([]);
  });

  it('hides the pinned group while a search query is active', () => {
    localStorage.setItem('settings-pinned-sections', JSON.stringify(['general']));
    render(<SettingsNavTree {...defaultProps} searchQuery="general" />);

    expect(document.querySelector('.settings-sidebar-pinned')).toBeNull();
    // The flat search result itself still renders. "general" matches both
    // General and General Ledger, in NAV order.
    expect(visibleNavKeys()).toEqual(['general', 'general-ledger']);
  });

  it('drops stale pinned keys that no longer exist in the flat IA', async () => {
    // A key in NO list. This fixture has now been overtaken TWICE -- by 'appearance'
    // (restored round 158) and by 'local-api' (restored round 159) -- which is exactly
    // what the case is about, and why the replacement has to be a name no future round
    // would plausibly reintroduce. Reusing a real section name is the trap here: the
    // moment it comes back, this test silently starts proving the opposite of its claim.
    localStorage.setItem('settings-pinned-sections', JSON.stringify(['retired-settings-hub']));
    render(<SettingsNavTree {...defaultProps} />);
    const group = document.querySelector('[data-testid="settings-sidebar"] .settings-sidebar-pinned');
    expect(group).not.toBeNull();
    expect(group!.querySelectorAll('[role="listitem"]')).toHaveLength(0);
    // The stale pin does not pollute the main list: still exactly one item per page.
    expect(getNavItems()).toHaveLength(NAV_ITEMS.length);
  });

  // ── Flat search ───────────────────────────────────────────────

  it('filters to a single result and highlights the matched characters', () => {
    render(<SettingsNavTree {...defaultProps} searchQuery="management" />);

    expect(visibleNavKeys()).toEqual(['data-management']);
    const highlights = document.querySelectorAll('[data-testid="settings-sidebar"] mark.settings-nav-highlight');
    expect(highlights.length).toBeGreaterThan(0);
    // Every highlighted fragment is part of the query (case-insensitively).
    for (const h of highlights) {
      expect('management'.toLowerCase()).toContain((h.textContent ?? '').toLowerCase());
    }
  });

  it('filters case-insensitively', () => {
    render(<SettingsNavTree {...defaultProps} searchQuery="GENERAL" />);
    // Uppercase query, lowercase labels: both General pages match.
    expect(visibleNavKeys()).toEqual(['general', 'general-ledger']);
  });

  it('returns flat results in NAV order, never relevance order', () => {
    render(<SettingsNavTree {...defaultProps} searchQuery="sync" />);

    // Three sync pages match, and they render in NAV_ITEMS order.
    expect(visibleNavKeys()).toEqual(['data-sync', 'sync-status', 'sync-conflicts']);
  });

  it('shows the no-results state and clears via the clear button', async () => {
    const user = userEvent.setup();
    const onSearchChange = vi.fn();
    render(
      <SettingsNavTree
        {...defaultProps}
        searchQuery="xyznonexistent"
        onSearchChange={onSearchChange}
      />,
    );

    // The Localized fallback children render (the mock Localized passes them through).
    expect(screen.getByText('No matching sections')).toBeInTheDocument();
    expect(getNavItems()).toHaveLength(0);

    await user.click(screen.getByText('Clear search'));
    expect(onSearchChange).toHaveBeenCalledWith('');
  });

  it('navigating a search result calls onNavigate with the section key', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} searchQuery="management" />);

    await user.click(screen.getByRole('button', { name: labelOf('data-management') }));
    expect(onNavigate).toHaveBeenCalledWith('data-management');
  });

  // ── Localized (Indonesian) sidebar search ────────────────────

  describe('localized (Indonesian) sidebar search', () => {
    beforeEach(() => {
      // Flip the mocked bundle to Indonesian so the component builds its Fuse
      // index from translated labels.
      fluentState.locale = 'id';
    });

    it('finds a page by its Indonesian label', () => {
      // Expectation computed from settings.id.ftl — no hardcoded Indonesian.
      const query = 'kurs';
      const key = 'exchange-rates';
      render(<SettingsNavTree {...defaultProps} searchQuery={query} />);

      expect(visibleNavKeys()).toEqual([key]);
      expect(screen.getByRole('button', { name: idLabelOf(key) })).toBeInTheDocument();
    });

    it('keeps English search working while labels are Indonesian', () => {
      render(<SettingsNavTree {...defaultProps} searchQuery="exchange rates" />);

      // The englishLabel fallback must still resolve to the page, whose
      // accessible name stays the Indonesian translation.
      expect(visibleNavKeys()).toEqual(['exchange-rates']);
      expect(screen.getByRole('button', { name: idLabelOf('exchange-rates') })).toBeInTheDocument();
    });

    it('finds the data-management page by its Indonesian label', async () => {
      const user = userEvent.setup();
      const onNavigate = vi.fn();
      const idLabel = idLabelOf('data-management');
      render(
        <SettingsNavTree {...defaultProps} onNavigate={onNavigate} searchQuery="manajemen" />,
      );

      const item = screen.getByRole('button', { name: idLabel });
      expect(idLabel).not.toBe('data-management');
      await user.click(item);
      expect(onNavigate).toHaveBeenCalledWith('data-management');
    });
  });

  // ── Keyboard navigation (flat cycle) ─────────────────────────

  describe('keyboard navigation', () => {
    it('ArrowDown moves to the next item in flat order', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="general" />);

      fireKey('ArrowDown', screen.getByTestId('settings-sidebar'));
      expect(onNavigate).toHaveBeenCalledWith('license-subscription');
    });

    it('ArrowUp moves to the previous item in flat order', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="license-subscription" />);

      fireKey('ArrowUp', screen.getByTestId('settings-sidebar'));
      expect(onNavigate).toHaveBeenCalledWith('general');
    });

    it('ArrowDown wraps from the last page to the first', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection={NAV_ITEMS[NAV_ITEMS.length - 1]!.key} />);

      fireKey('ArrowDown', screen.getByTestId('settings-sidebar'));
      expect(onNavigate).toHaveBeenCalledWith('general');
    });

    it('ArrowUp wraps from the first page to the last', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="general" />);

      fireKey('ArrowUp', screen.getByTestId('settings-sidebar'));
      // The LAST nav item, read from the list rather than named: rounds add pages at the
      // end (round 155 appended 'email-reports'), and a hardcoded tail makes three
      // keyboard cases disagree with the tree they are testing.
      expect(onNavigate).toHaveBeenCalledWith(NAV_ITEMS[NAV_ITEMS.length - 1]!.key);
    });

    it('Home jumps to the first page and End to the last', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="security-account" />);

      const sidebar = screen.getByTestId('settings-sidebar');
      fireKey('Home', sidebar);
      expect(onNavigate).toHaveBeenCalledWith('general');
      onNavigate.mockClear();
      fireKey('End', sidebar);
      expect(onNavigate).toHaveBeenCalledWith(NAV_ITEMS[NAV_ITEMS.length - 1]!.key);
    });

    it('ArrowLeft/ArrowRight no longer expand or collapse anything', () => {
      // The accordion is gone; horizontal arrows must be inert for navigation.
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="business-defaults" />);

      const sidebar = screen.getByTestId('settings-sidebar');
      const collapsedBefore = sidebar.classList.contains('collapsed');
      fireKey('ArrowLeft', sidebar);
      fireKey('ArrowRight', sidebar);

      expect(onNavigate).not.toHaveBeenCalled();
      expect(sidebar.classList.contains('collapsed')).toBe(collapsedBefore);
    });

    it('ArrowDown is no-op when focused on an input element', () => {
      const onNavigate = vi.fn();
      render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} activeSection="general" />);

      // The input must live INSIDE the sidebar: the arrow handler is scoped
      // to events originating there (or on document/body).
      const sidebar = screen.getByTestId('settings-sidebar');
      const input = document.createElement('input');
      sidebar.appendChild(input);
      try {
        fireKey('ArrowDown', input);
      } finally {
        sidebar.removeChild(input);
      }

      expect(onNavigate).not.toHaveBeenCalled();
    });

    it('ArrowDown is no-op when search yields no results', () => {
      const onNavigate = vi.fn();
      render(
        <SettingsNavTree
          {...defaultProps}
          onNavigate={onNavigate}
          activeSection="general"
          searchQuery="xyznonexistent"
        />,
      );

      fireKey('ArrowDown', screen.getByTestId('settings-sidebar'));
      expect(onNavigate).not.toHaveBeenCalled();
    });

    it('arrows are no-op when the active page is not among the search results', () => {
      // The cycle walks the VISIBLE list; an active section hidden by the
      // filter yields no index, and the guard must not invent one.
      const onNavigate = vi.fn();
      render(
        <SettingsNavTree
          {...defaultProps}
          onNavigate={onNavigate}
          activeSection="general"
          searchQuery="sync"
        />,
      );

      const sidebar = screen.getByTestId('settings-sidebar');
      fireKey('ArrowDown', sidebar);
      fireKey('Home', sidebar);
      fireKey('End', sidebar);
      expect(onNavigate).not.toHaveBeenCalled();
    });

    it('Escape calls onMobileClose only when the mobile sidebar is open', () => {
      const onMobileClose = vi.fn();
      const { unmount } = render(
        <SettingsNavTree {...defaultProps} mobileSidebarOpen={true} onMobileClose={onMobileClose} />,
      );
      fireKey('Escape');
      expect(onMobileClose).toHaveBeenCalledTimes(1);

      // Re-render with the drawer CLOSED: Escape must no longer fire. The
      // open instance is unmounted first so its global listener is gone.
      unmount();
      onMobileClose.mockClear();
      render(<SettingsNavTree {...defaultProps} onMobileClose={onMobileClose} />);
      fireKey('Escape');
      expect(onMobileClose).not.toHaveBeenCalled();
    });
  });

  // ── Sidebar preference persistence (per-key debounce) ────────

  describe('sidebar preference persistence', () => {
    it('persists the collapsed toggle through the debounce window', () => {
      vi.useFakeTimers();
      try {
        const { getByRole } = render(<SettingsNavTree {...defaultProps} />);

        fireEvent.click(getByRole('button', { name: ftlResolve(settingsFtl, 'settings-sidebar-collapse-aria') }));

        expect(localStorage.getItem('settings-sidebar-collapsed')).toBeNull();
        // The timer is still pending; advance past the 100ms debounce window.
        act(() => { vi.advanceTimersByTime(100); });

        expect(localStorage.getItem('settings-sidebar-collapsed')).toBe('true');
      } finally {
        vi.useRealTimers();
      }
    });

    it('flushes pending preference writes on unmount instead of dropping them', () => {
      vi.useFakeTimers();
      try {
        const { unmount, getByRole } = render(<SettingsNavTree {...defaultProps} />);

        fireEvent.click(getByRole('button', { name: ftlResolve(settingsFtl, 'settings-sidebar-collapse-aria') }));
        // Unmount BEFORE the debounce timer fires → cleanup must flush the write.
        act(() => { unmount(); });

        expect(localStorage.getItem('settings-sidebar-collapsed')).toBe('true');
      } finally {
        vi.useRealTimers();
      }
    });

    it('collapses the sidebar via the toggle and hides the plan badges', async () => {
      subscriptionState.tier = 'free';
      const user = userEvent.setup();
      render(<SettingsNavTree {...defaultProps} />);

      const sidebar = screen.getByTestId('settings-sidebar');
      expect(sidebar.classList.contains('collapsed')).toBe(false);
      expect(document.querySelectorAll('.settings-nav-tier-badge')).toHaveLength(2);

      await user.click(screen.getByRole('button', { name: ftlResolve(settingsFtl, 'settings-sidebar-collapse-aria') }));

      expect(sidebar.classList.contains('collapsed')).toBe(true);
      // The badge is a label-level affordance: it is not rendered while
      // collapsed, where there is no label for it to sit beside.
      expect(document.querySelectorAll('.settings-nav-tier-badge')).toHaveLength(0);
      // And the toggle now offers the expand action.
      expect(screen.getByRole('button', { name: ftlResolve(settingsFtl, 'settings-sidebar-expand-aria') })).toBeInTheDocument();
    });

    it('restores the collapsed state from localStorage on mount', () => {
      localStorage.setItem('settings-sidebar-collapsed', 'true');
      render(<SettingsNavTree {...defaultProps} />);
      expect(screen.getByTestId('settings-sidebar').classList.contains('collapsed')).toBe(true);
    });

    it('sweeps the retired category-expanded localStorage key on mount', () => {
      localStorage.setItem('settings-sidebar-expanded', JSON.stringify(['Business']));
      render(<SettingsNavTree {...defaultProps} />);

      expect(localStorage.getItem('settings-sidebar-expanded')).toBeNull();
    });
  });

  // ── Mobile sidebar overlay ────────────────────────────────────

  describe('mobile overlay', () => {
    it('shows the backdrop when mobileSidebarOpen is true and dismisses on click', async () => {
      const user = userEvent.setup();
      const onMobileClose = vi.fn();
      render(
        <SettingsNavTree {...defaultProps} mobileSidebarOpen={true} onMobileClose={onMobileClose} />,
      );

      const backdrop = document.querySelector('.settings-sidebar-backdrop');
      expect(backdrop).toBeTruthy();
      expect(backdrop!.classList.contains('visible')).toBe(true);
      // Decorative click-to-dismiss surface: never in the a11y tree.
      expect(backdrop).toHaveAttribute('role', 'presentation');
      expect(backdrop).toHaveAttribute('aria-hidden', 'true');

      await user.click(backdrop!);
      expect(onMobileClose).toHaveBeenCalledTimes(1);
    });
  });

  // ── Resize separator ──────────────────────────────────────────

  describe('resize separator', () => {
    it('exposes the handle as a keyboard-operable vertical separator', async () => {
      const user = userEvent.setup();
      render(<SettingsNavTree {...defaultProps} />);

      const handle = document.querySelector<HTMLElement>('[data-testid="settings-sidebar"] [role="separator"]');
      expect(handle).not.toBeNull();
      expect(handle).toHaveAttribute('aria-orientation', 'vertical');
      expect(handle).toHaveAttribute('aria-label', ftlResolve(settingsFtl, 'settings-sidebar-resize-aria'));
      expect(handle).toHaveAttribute('aria-valuemin', '250');
      expect(handle).toHaveAttribute('aria-valuemax', '400');
      expect(handle).toHaveAttribute('aria-valuenow', '250'); // the CSS default width
      expect(handle).toHaveAttribute('tabindex', '0');

      handle!.focus();
      await user.keyboard('{ArrowRight}');
      expect(handle).toHaveAttribute('aria-valuenow', '260');
      // One ArrowLeft lands exactly on the minimum (the CSS default width);
      // a further press clamps there instead of undershooting the bound.
      await user.keyboard('{ArrowLeft}{ArrowLeft}');
      expect(handle).toHaveAttribute('aria-valuenow', '250');
    });

    it('clamps 260 -> 250 -> 250 from a persisted width of 260', async () => {
      const user = userEvent.setup();
      localStorage.setItem('settings-sidebar-width', '260');
      render(<SettingsNavTree {...defaultProps} />);

      const handle = document.querySelector<HTMLElement>('[data-testid="settings-sidebar"] [role="separator"]')!;
      expect(handle).toHaveAttribute('aria-valuenow', '260');

      handle.focus();
      await user.keyboard('{ArrowLeft}');
      expect(handle).toHaveAttribute('aria-valuenow', '250');
      await user.keyboard('{ArrowLeft}');
      expect(handle).toHaveAttribute('aria-valuenow', '250'); // clamped at min
    });

    it('clamps a persisted 395px width at the 400px maximum', async () => {
      const user = userEvent.setup();
      localStorage.setItem('settings-sidebar-width', '395');
      render(<SettingsNavTree {...defaultProps} />);

      const handle = document.querySelector<HTMLElement>('[data-testid="settings-sidebar"] [role="separator"]')!;
      expect(handle).toHaveAttribute('aria-valuenow', '395');
      handle.focus();
      await user.keyboard('{ArrowRight}');
      expect(handle).toHaveAttribute('aria-valuenow', '400');
      await user.keyboard('{ArrowRight}');
      expect(handle).toHaveAttribute('aria-valuenow', '400'); // clamped at max
    });

    it('rejects an out-of-range persisted width and falls back to the default', () => {
      localStorage.setItem('settings-sidebar-width', '999');
      render(<SettingsNavTree {...defaultProps} />);
      const handle = document.querySelector<HTMLElement>('[data-testid="settings-sidebar"] [role="separator"]');
      expect(handle).toHaveAttribute('aria-valuenow', '250');
    });
  });

  // ── Screen reader live region ─────────────────────────────────

  describe('accessibility live region', () => {
    /** Get the role="status" live region element. */
    function getLiveRegion() {
      return document.querySelector('[role="status"]');
    }

    it('renders a role="status" live region for screen reader announcements', () => {
      render(<SettingsNavTree {...defaultProps} />);

      const region = getLiveRegion();
      expect(region).toBeInTheDocument();
      expect(region).toHaveAttribute('aria-live', 'polite');
      expect(region).toHaveAttribute('aria-atomic', 'true');
      expect(region).toHaveClass('sr-only');
    });

    it('announces the section opened when activeSection changes', () => {
      const { rerender } = render(<SettingsNavTree {...defaultProps} activeSection="general" />);

      rerender(<SettingsNavTree {...defaultProps} activeSection="exchange-rates" />);

      // The component announces with the English display label; the sentence
      // itself comes from the bundle via the resolver.
      const label = NAV_ITEMS.find((n) => n.key === 'exchange-rates')!.label;
      expect(getLiveRegion()?.textContent).toBe(
        announceFtl('settings-announce-section-opened', { section: label }),
      );
    });

    it('announces the search result count when the query changes', () => {
      const { rerender } = render(<SettingsNavTree {...defaultProps} searchQuery="" />);

      rerender(<SettingsNavTree {...defaultProps} searchQuery="sync" />);

      expect(getLiveRegion()?.textContent).toBe(announceFtl('settings-announce-search-count', { count: 3 }));
    });

    it('announces the empty search state when no results match', () => {
      const { rerender } = render(<SettingsNavTree {...defaultProps} searchQuery="" />);

      rerender(<SettingsNavTree {...defaultProps} searchQuery="xyznonexistent" />);

      expect(getLiveRegion()?.textContent).toBe(announceFtl('settings-announce-search-none'));
    });

    it('announces search cleared when the query is reset to empty', () => {
      const { rerender } = render(<SettingsNavTree {...defaultProps} searchQuery="general" />);

      rerender(<SettingsNavTree {...defaultProps} searchQuery="" />);

      expect(getLiveRegion()?.textContent).toBe(announceFtl('settings-announce-search-cleared'));
    });

    it('resolves every announcement + shortcut key from BOTH locale bundles', () => {
      // Assertions above compute expectations from the same files, so the
      // pinned contract is key EXISTENCE + interpolation, not wording.
      const keys = [
        'settings-announce-section-opened',
        'settings-announce-search-none',
        'settings-announce-search-count',
        'settings-announce-search-cleared',
        'settings-shortcuts-desc-navigate',
        'settings-shortcuts-desc-firstlast',
        'settings-shortcuts-desc-close',
      ];
      const bundles = [
        ['settings.ftl', settingsFtl] as const,
        ['settings.id.ftl', settingsIdFtl] as const,
      ];
      for (const key of keys) {
        for (const [name, raw] of bundles) {
          expect(ftlResolve(raw, key, { section: 'X', count: 2 }), key + ' unresolvable in ' + name).not.toBe('');
        }
      }
    });
  });
});

// ── Coverage ceiling, measured (2026-12-26) ──────────────────────
// SettingsNavTree.tsx is at 226/230 statements, 60/60 functions, 180/202
// branches over this file plus SettingsPage.test.tsx. The four statements left
// are unreachable by construction, not by omission:
//   :353  the localStorage.removeItem arm of debouncedPersist's run() — the
//         only caller passes String(sidebarCollapsed), never null.
//   :559  highlightLabel's !q early return — it is only called from a branch
//         that already required a non-empty query.
//   :580  the substring fallback highlight — needs a label that CONTAINS the
//         query while Fuse reported no 'label' match; every label the index
//         holds produces one whenever it contains the query.
//   :670  the !nextKey guard after the modular index — flatKeys is non-empty
//         and idx is a valid member, so next is always in range.
// ─────────────────────────────────────────────────────────────────
// ── Chrome seams: the three interactive surfaces the reading tests never
//    drove — the resize separator's drag, the keyboard-hint popover, and a
//    pinned row's own click. Kept in this file (not a sibling) because the
//    harness above already resolves every label from the real bundles.
describe('SettingsNavTree — chrome seams (resize drag, shortcut hints, pinned rows)', () => {
  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    fluentState.locale = 'en';
  });

  it('opens the keyboard-hint popover from its toggle and dismisses it on an outside press', async () => {
    const user = userEvent.setup();
    render(<SettingsNavTree {...defaultProps} />);

    const toggle = screen.getByRole('button', { name: ftlResolve(settingsFtl, 'settings-shortcut-btn-aria') });
    await user.click(toggle);

    const popover = screen.getByRole('tooltip');
    expect(popover.classList.contains('settings-shortcuts-popover')).toBe(true);
    expect(popover.textContent).toContain(ftlResolve(settingsFtl, 'settings-shortcuts-title'));

    // One row per hint, each with its keycaps and the bundle-resolved sentence.
    const rows = Array.from(popover.querySelectorAll('.settings-shortcuts-row'));
    expect(rows).toHaveLength(3);
    const rowText = rows.map((r) => r.textContent ?? '');
    expect(rowText[0]).toContain('↑');
    expect(rowText[0]).toContain('↓');
    expect(rowText[0]).toContain(ftlResolve(settingsFtl, 'settings-shortcuts-desc-navigate'));
    expect(rowText[1]).toContain('Home');
    expect(rowText[1]).toContain('End');
    expect(rowText[1]).toContain(ftlResolve(settingsFtl, 'settings-shortcuts-desc-firstlast'));
    expect(rowText[2]).toContain('Esc');
    expect(rowText[2]).toContain(ftlResolve(settingsFtl, 'settings-shortcuts-desc-close'));

    // A press INSIDE the popover is not "outside": the hints stay up.
    fireEvent.mouseDown(popover.querySelector('.settings-shortcuts-title')!);
    expect(screen.getByRole('tooltip')).toBeInTheDocument();

    // A press anywhere else dismisses them.
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('tooltip')).toBeNull();

    // And the toggle itself still closes them when they are open.
    await user.click(toggle);
    expect(screen.getByRole('tooltip')).toBeInTheDocument();
    await user.click(toggle);
    expect(screen.queryByRole('tooltip')).toBeNull();
  });

  it('resizes the sidebar by dragging the separator and persists the released width', () => {
    render(<SettingsNavTree {...defaultProps} />);

    const sidebar = screen.getByTestId('settings-sidebar') as HTMLElement;
    const separator = screen.getByRole('separator');
    expect(separator.getAttribute('aria-valuenow')).toBe('250');
    expect(sidebar.style.width).toBe('');

    // Drag right 60px from the 250px default.
    fireEvent.mouseDown(separator, { clientX: 300 });
    fireEvent.mouseMove(document, { clientX: 360 });
    expect(separator.getAttribute('aria-valuenow')).toBe('310');
    expect(sidebar.style.width).toBe('310px');

    // Past the 400px maximum the geometry clamps.
    fireEvent.mouseMove(document, { clientX: 5000 });
    expect(separator.getAttribute('aria-valuenow')).toBe('400');

    // Nothing is written until the button comes up.
    expect(localStorage.getItem('settings-sidebar-width')).toBeNull();
    fireEvent.mouseUp(document);
    expect(localStorage.getItem('settings-sidebar-width')).toBe('400');

    // After release the drag is over: later pointer travel changes nothing.
    fireEvent.mouseMove(document, { clientX: 100 });
    expect(separator.getAttribute('aria-valuenow')).toBe('400');
  });

  it('ignores travel after the first release when a drag starts twice', () => {
    render(<SettingsNavTree {...defaultProps} />);

    const separator = screen.getByRole('separator');
    // Two presses without travel in between: the first mouseup releases the
    // drag at the width it started from and writes that width.
    fireEvent.mouseDown(separator, { clientX: 300 });
    fireEvent.mouseDown(separator, { clientX: 300 });
    fireEvent.mouseUp(document);
    expect(localStorage.getItem('settings-sidebar-width')).toBe('250');

    // The listener the second press registered is still attached, but the drag
    // is over: it must not resize, and its own mouseup must not write again.
    fireEvent.mouseMove(document, { clientX: 400 });
    expect(separator.getAttribute('aria-valuenow')).toBe('250');
    fireEvent.mouseUp(document);
    expect(localStorage.getItem('settings-sidebar-width')).toBe('250');
  });

  it('a drag still in flight when the sidebar unmounts cannot resize it', () => {
    const { unmount } = render(<SettingsNavTree {...defaultProps} />);
    const separator = screen.getByRole('separator');

    fireEvent.mouseDown(separator, { clientX: 300 });
    // The sidebar goes away mid-drag (route change, drawer close): the unmount
    // cleanup clears the drag flag, so the still-attached listener is inert.
    unmount();
    expect(() => fireEvent.mouseMove(document, { clientX: 380 })).not.toThrow();
    // Releasing afterwards finishes the cleanup it started.
    expect(() => fireEvent.mouseUp(document)).not.toThrow();
  });

  it('navigates from a pinned row and records the pin list in localStorage', () => {
    const onNavigate = vi.fn();
    render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} />);

    const firstPin = document.querySelector<HTMLButtonElement>('.settings-nav-pin-btn');
    expect(firstPin).toBeTruthy();
    fireEvent.click(firstPin!);

    const pinnedGroup = document.querySelector<HTMLElement>('.settings-sidebar-pinned');
    expect(pinnedGroup).toBeTruthy();
    expect(pinnedGroup!.getAttribute('role')).toBe('list');
    expect(localStorage.getItem('settings-pinned-sections')).toBe(JSON.stringify([NAV_ITEMS[0]!.key]));

    // The pinned copy of the row navigates exactly like the main-list copy.
    const pinnedRow = within(pinnedGroup!).getByRole('button', { name: labelOf(NAV_ITEMS[0]!.key) });
    fireEvent.click(pinnedRow);
    expect(onNavigate).toHaveBeenCalledWith(NAV_ITEMS[0]!.key);
  });

  it('keeps the arrow shortcuts off controls that live outside the sidebar', () => {
    const onNavigate = vi.fn();
    render(<SettingsNavTree {...defaultProps} onNavigate={onNavigate} />);

    const outside = document.createElement('button');
    outside.textContent = 'detail pane control';
    document.body.appendChild(outside);
    try {
      // A control in the detail pane keeps its own arrow keys.
      fireKey('ArrowDown', outside);
      expect(onNavigate).not.toHaveBeenCalled();

      // From the sidebar itself the flat order still cycles.
      fireKey('ArrowDown', screen.getByTestId('settings-sidebar'));
      expect(onNavigate).toHaveBeenCalledWith(NAV_ITEMS[1]!.key);
    } finally {
      outside.remove();
    }
  });
});

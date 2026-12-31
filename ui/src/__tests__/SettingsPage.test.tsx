// ── SettingsPage tests — flat-IA rebuild (role gate first) ───────
//
// The settings hub is now: roleAtLeast(session.role_name, 'admin') gates the
// whole shell (owner/admin see it, everyone else gets the locked card), and
// the shell renders the FLAT 14-page sidebar IA whose bodies are the blank
// screens in features/settings/screens/ (SettingsNavTree commit 3c76e6c97).
//
// Deliberately NOT covered here anymore (behavior removed with the old
// section bodies — see the rebuild commit):
//   * Store/Currency/Display/Receipt/About/Cloud-Sync form fields and their
//     validateField/markDirty errors (inputs left the page).
//   * dirty-dependent Revert visibility, beforeunload dirty prompts (nothing
//     on the page can become dirty; the guard itself is covered with direct
//     hook tests in useUnsavedChangesGuard.test.tsx).
//   * the category accordion toggle (categories are gone; flat-nav coverage
//     lives in SettingsNavTree.test.tsx).
//   * deep props into the old sync section (converted to direct SyncSection
//     mounts in CloudSyncSettings.test.tsx).
// What remains of the old save/load flow IS still on the page (handleSave,
// SettingsContext lifecycle, topbar) and stays covered below.

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { act, screen, waitFor, cleanup, fireEvent, within, configure } from '@testing-library/react';
import type { ReactNode } from 'react';
import { renderWithProvidersSync, rerenderWithProviders } from '@/__tests__/test-utils/render';

// The page mounts IPC-driven context + lazy screens; under parallel CI load a
// full render + microtask flush can exceed the default 1s waitFor timeout.
// Give this file's waitFor/findBy calls a comfortable 5s window.
configure({ asyncUtilTimeout: 5000 });

import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import SettingsPage, { PARTIAL_ERROR_TOAST_MS } from '@/features/settings/SettingsPage';
import { BrandProvider } from '@/contexts/BrandContext';
import { CurrencyProvider } from '@/contexts/CurrencyContext';
import { LocaleContext } from '@/i18n/locale-context';
import { getAvailableLocales, getLocaleLabel } from '@/i18n';
import { NAV_ITEMS, NAV_L10N_KEYS } from '@/features/settings/SettingsNavTree';
import { SETTINGS_SCREENS } from '@/features/settings/screens/registry';
import { KEPT_SECTIONS } from '@/features/settings/hooks/useSettingsHashSection';
import { INITIAL_LOAD_DEBOUNCE_MS, withSyncDefaults } from '@/contexts/SettingsContext';
import { setShellKind } from '@/utils/shellKind';
import type * as BrandingApi from '@/api/branding';
import type * as AuthContextModule from '@/contexts/AuthContext';

// KEPT_SECTIONS is imported, not copied: the sweep below compares it against the
// nav items and the screen registry rather than adding a fourth list of the 14
// section names to this file. The three lists stay independent (exporting the
// Set is not deriving one from another), which is what keeps that comparison a
// real assertion.

// Re-export the REAL @/api/branding module, overriding the global stub that
// test-setup.ts installs: the load/save error-path tests need branding to go
// through the per-file invokeMock so brand calls fail WITH the other commands.
vi.mock('@/api/branding', async (importOriginal) => ({
  ...(await importOriginal<typeof BrandingApi>()),
}));

// ── Session under test: the role gate reads session.role_name ──────
const { authState, sessions } = vi.hoisted(() => ({
  authState: {
    session: { username: 'ada', role_name: 'admin', display_name: 'Ada' } as
      { username: string; role_name: string; display_name: string } | null,
  },
  // Defaults map — every floor and the fail-closed spellings.
  sessions: {
    owner: { username: 'boss', role_name: 'owner', display_name: 'Boss' },
    admin: { username: 'ada', role_name: 'admin', display_name: 'Ada' },
    'role-admin': { username: 'preset', role_name: 'role-admin', display_name: 'Preset admin' },
    manager: { username: 'mo', role_name: 'manager', display_name: 'Mo' },
    'role-manager': { username: 'pm', role_name: 'role-manager', display_name: 'PM' },
    staff: { username: 'sam', role_name: 'staff', display_name: 'Sam' },
    auditor: { username: 'aud', role_name: 'auditor', display_name: 'Aud' },
    cashier: { username: 'retired', role_name: 'cashier', display_name: 'R' },
  },
}));

vi.mock('@/contexts/AuthContext', async (importOriginal) => ({
  ...(await importOriginal<typeof AuthContextModule>()),
  useAuth: () => ({
    session: authState.session,
    pickerTicket: null,
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    isManager: true,
    isOwner: false,
    swapSession: vi.fn(),
  }),
}));

const { invokeMock, defaultImpl, failCommands, failOnceCommands } = vi.hoisted(() => {
  const SAMPLE_CURRENCIES = [
    { code: 'USD', name: 'US Dollar', minor_exponent: 2, symbol: '$' },
    { code: 'EUR', name: 'Euro', minor_exponent: 2, symbol: '\u20ac' },
  ];
  const failCommands = new Set<string>();
  // Commands that reject only for their next N calls — the shape of the
  // tablet's cold-start race, where one fan-out source fails on the first
  // (fallback) token and succeeds once the workspace token replaces it.
  const failOnceCommands = new Map<string, number>();

  const impl = (_cmd: string, _args?: unknown): Promise<unknown> => {
    const cmd = _cmd;
    const onceLeft = failOnceCommands.get(cmd);
    if (onceLeft !== undefined && onceLeft > 0) {
      failOnceCommands.set(cmd, onceLeft - 1);
      return Promise.reject(new Error('Mock failure (once): ' + cmd));
    }
    if (failCommands.has(cmd)) {
      return Promise.reject(new Error('Mock failure: ' + cmd));
    }
    if (cmd === 'get_store_settings_scoped') {
      // currency: 'USD' matches get_default_currency below on purpose - the two
      // readers hit the SAME column (run_set_store_settings stamps
      // store.currency through Settings::set_default_currency,
      // crates/kasirmu-bridge/src/settings.rs:556), so a fixture that shows them
      // disagreeing hands Save one real diff to send on an untouched page and
      // the zero-write contract below stops being testable.
      return Promise.resolve({ name: '', address: '', taxId: '', currency: 'USD', branch: '' });
    }
    if (cmd === 'get_receipt_settings_scoped') {
      return Promise.resolve({
        showCurrency: false, decimalSeparator: 'dot', showTax: true, footer: '',
        paperWidth: 'standard', showTableNumber: false,
        marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
      });
    }
    if (cmd === 'list_currencies_scoped') {
      return Promise.resolve(SAMPLE_CURRENCIES);
    }
    if (cmd === 'get_license_status') {
      // No licence activated: LicenseSettings falls through to its own empty
      // state, which is what the migrated-section sweep asserts on.
      return Promise.resolve({ isActive: false, status: 'missing', tier: null, payload: null, message: null });
    }
    if (cmd === 'get_default_currency') {
      return Promise.resolve('USD');
    }
    if (cmd === 'get_sync_settings_scoped') {
      return Promise.resolve({ serverUrl: null, hasApiKey: false, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' });
    }
    if (cmd === 'get_user_preferences_scoped') {
      return Promise.resolve({ cardsize: '2', fontsize: '1', 'font-smoothing': 'antialiased' });
    }
    if (cmd === 'get_brand_settings_scoped') {
      return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
    }
    if (cmd === 'version_scoped') {
      return Promise.resolve({ name: 'kasirmu-app', version: '0.0.4', rustVersion: '1.80', target: 'x86_64' });
    }
    // Unscoped legacy twins — BrandProvider/SettingsContext hit these when no
    // session token is present (and BrandContext.tsx:54 always uses the
    // unscoped GET on boot). Returning undefined here crashes ThemeProvider.
    if (cmd === 'get_store_settings') {
      return Promise.resolve({ name: '', address: '', taxId: '', currency: 'IDR', branch: '' });
    }
    if (cmd === 'get_receipt_settings') {
      return Promise.resolve({
        showCurrency: false, decimalSeparator: 'dot', showTax: true, footer: '',
        paperWidth: 'standard', showTableNumber: false,
        marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
      });
    }
    if (cmd === 'list_currencies') {
      return Promise.resolve(SAMPLE_CURRENCIES);
    }
    if (cmd === 'get_sync_settings') {
      return Promise.resolve({ serverUrl: null, hasApiKey: false, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' });
    }
    if (cmd === 'get_user_preferences') {
      return Promise.resolve({ cardsize: '2', fontsize: '1', 'font-smoothing': 'antialiased' });
    }
    if (cmd === 'get_brand_settings') {
      return Promise.resolve({ primary_colour: '#4f46e5', logo_path: null, store_name: '' });
    }
    if (cmd === 'version') {
      return Promise.resolve({ name: 'kasirmu-app', version: '0.0.4', rustVersion: '1.80', target: 'x86_64' });
    }
    return Promise.resolve(undefined);
  };
  return { invokeMock: vi.fn(impl), defaultImpl: impl, failCommands, failOnceCommands };
});

vi.mock('@tauri-apps/api/core', () => ({
  invoke: invokeMock,
}));

vi.mock('@/contexts/ZoomContext', () => ({
  useAppZoom: () => ({ zoomLevel: 'auto', setZoomLevel: vi.fn() }),
  ZoomProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

const workspaceState = vi.hoisted(() => ({
  sessionToken: 'test-token' as string | null,
  availableWorkspaces: [] as Array<{ instance_id: string }>,
  loading: false,
  sessionError: null as string | null,
  retry: vi.fn(),
  retrySessionToken: vi.fn(),
}));

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    activeWorkspace: 'admin',
    setActiveWorkspace: vi.fn(),
    activeInstance: null,
    setActiveInstance: vi.fn(),
    availableWorkspaces: workspaceState.availableWorkspaces,
    workspaceScreens: [],
    loading: workspaceState.loading,
    error: null,
    retry: workspaceState.retry,
    retrySessionToken: workspaceState.retrySessionToken,
    sessionError: workspaceState.sessionError,
    lastWorkspace: null,
    switchStore: vi.fn(),
    resolvedStoreId: 'default',
    sessionToken: workspaceState.sessionToken,
    swapSessionToken: vi.fn(),
  }),
  useWorkspaceScope: () => null,
  WorkspaceProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

vi.mock('@/contexts/HardwareAccelContext', () => ({
  useHardwareAccel: () => ({ enabled: true, setEnabled: vi.fn() }),
  HardwareAccelProvider: ({ children }: { children: ReactNode }) => children,
}));

Element.prototype.scrollIntoView = vi.fn();

beforeEach(() => {
  cleanup();
  setShellKind('desktop');
  workspaceState.sessionToken = 'test-token';
  workspaceState.availableWorkspaces = [];
  workspaceState.loading = false;
  workspaceState.sessionError = null;
  workspaceState.retry.mockClear();
  workspaceState.retrySessionToken.mockClear();
  failCommands.clear();
  failOnceCommands.clear();
  invokeMock.mockReset();
  invokeMock.mockImplementation(defaultImpl);
  // Sidebar prefs must not leak between tests.
  localStorage.clear();
  // Default session: full-shell tests run as admin; gate tests override per case.
  authState.session = sessions.admin;
  window.location.hash = '';
  document.documentElement.removeAttribute('data-theme');
  document.documentElement.removeAttribute('data-font-smoothing');
});

afterEach(() => {
  cleanup();
  setShellKind('desktop');
});

function TestWrapper({ children }: { children: ReactNode }) {
  return (
    <LocaleContext.Provider
      value={{
        locale: 'en',
        setLocale: () => {},
        availableLocales: getAvailableLocales(),
        getLocaleLabel,
        orgDefaultLocale: null,
        setOrgDefaultLocale: () => {},
      }}
    >
      <BrandProvider>
        <CurrencyProvider>
          {children}
        </CurrencyProvider>
      </BrandProvider>
    </LocaleContext.Provider>
  );
}

function renderPage() {
  return renderWithProvidersSync(<TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
}

/** Single-line Fluent message value from the raw English bundle. */
function ftlValue(key: string): string {
  const m = new RegExp('^' + key + '\\s*=\\s*(.*)$', 'm').exec(settingsFtl);
  return m ? m[1]!.trim() : '';
}

/** Bundle-resolved nav label for a page key (the accessible name the nav uses). */
function navLabel(key: string): string {
  return ftlValue(NAV_L10N_KEYS[key] ?? '');
}

/** The section body container. */
function sectionRoot(): HTMLElement {
  const el = document.querySelector<HTMLElement>('.settings-section-content');
  if (!el) throw new Error('no .settings-section-content in the shell');
  return el;
}

/** Arguments of the LAST invoke call for a command ({ sessionToken, args? } envelope). */
function lastInvokeArgs(cmd: string): Record<string, unknown> | undefined {
  for (let i = invokeMock.mock.calls.length - 1; i >= 0; i--) {
    if (invokeMock.mock.calls[i]![0] === cmd) return invokeMock.mock.calls[i]![1] as Record<string, unknown>;
  }
  return undefined;
}

async function openShell() {
  renderPage();
  await waitFor(() => {
    expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
    expect(document.querySelector('.settings-page[data-initialized="true"]')).not.toBeNull();
  });
}

async function navigateByNav(key: string) {
  const label = navLabel(key);
  fireEvent.click(screen.getByRole('button', { name: label }));
  await waitFor(() => {
    expect(within(sectionRoot()).getByRole('heading', { level: 1, name: label })).toBeInTheDocument();
  });
}

async function navigateCheck(key: string) {
  const label = navLabel(key);
  await waitFor(() => {
    expect(within(sectionRoot()).getByRole('heading', { level: 1, name: label })).toBeInTheDocument();
  });
}

describe('SettingsPage on Android without an admin instance', () => {
  it('waits for a scoped token before mounting settings defaults or saving', async () => {
    setShellKind('tablet');
    workspaceState.sessionToken = null;
    workspaceState.availableWorkspaces = [{ instance_id: 'assigned-pos' }];
    const page = renderPage();
    expect(document.querySelector('.settings-loading')).toBeInTheDocument();
    expect(screen.queryByTestId('settings-sidebar')).not.toBeInTheDocument();
    expect(invokeMock).not.toHaveBeenCalledWith('get_store_settings_scoped', expect.anything());

    workspaceState.sessionToken = 'scoped-tablet-token';
    rerenderWithProviders(page, <TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
    await waitFor(() => expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument());
    expect(lastInvokeArgs('get_store_settings_scoped')).toEqual({ sessionToken: 'scoped-tablet-token' });
  });

  it('shows a retryable error instead of an editable form when no instance exists', async () => {
    setShellKind('tablet');
    workspaceState.sessionToken = null;
    renderPage();
    expect(screen.getByRole('alert')).toHaveTextContent(/Contact an administrator/i);
    expect(screen.queryByTestId('settings-sidebar')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /retry/i }));
    expect(workspaceState.retry).toHaveBeenCalledTimes(1);
  });
});

describe('SettingsPage role gate', () => {
  it('shows the locked card — not the shell — to a staff session', async () => {
    authState.session = sessions.staff;
    renderPage();

    const card = await screen.findByTestId('settings-locked-card');
    expect(card).toBeInTheDocument();
    expect(card).toHaveAttribute('aria-disabled', 'true');
    // The wrapper announces the restriction politely.
    expect(card.parentElement).toHaveAttribute('role', 'status');
    // Copy resolves from the real bundle (no pinned English).
    expect(within(card).getByRole('heading', { level: 1 })).toHaveTextContent(ftlValue('settings-locked-title'));
    expect(within(card).getByText(ftlValue('settings-locked-desc'))).toBeInTheDocument();
    // No shell surfaces: sidebar, topbar save, search input all absent.
    expect(screen.queryByTestId('settings-sidebar')).toBeNull();
    expect(screen.queryByRole('button', { name: /save settings/i })).toBeNull();
    expect(document.querySelector('.settings-topbar')).toBeNull();
  });

  it('locks every role below the manager floor, fail-closed', async () => {
    for (const role of ['staff', 'auditor', 'cashier', null] as const) {
      cleanup();
      authState.session = role === null ? null : { username: 'u', role_name: role, display_name: 'U' };
      renderPage();
      await waitFor(() => {
        expect(screen.getByTestId('settings-locked-card')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('settings-sidebar'), 'role_name=' + String(role) + ' must NOT see the shell').toBeNull();
    }
  });

  it('unlocks for owner, admin, role-admin, manager, and role-manager', async () => {
    for (const s of [sessions.owner, sessions.admin, sessions['role-admin'], sessions.manager, sessions['role-manager']]) {
      cleanup();
      authState.session = s;
      await openShell();
      expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
      expect(screen.queryByTestId('settings-locked-card')).toBeNull();
    }
  });
});

describe('SettingsPage admin shell — flat IA', () => {
  it('lists every flat page in the sidebar, defaulting to General', async () => {
    await openShell();

    const sidebar = screen.getByTestId('settings-sidebar');
    const navButtons = Array.from(sidebar.querySelectorAll<HTMLButtonElement>('button.settings-nav-item'));
    // Derived from NAV_ITEMS rather than a literal: a hardcoded count turns every
    // legitimately added page into a test failure, and this suite's job is to assert
    // that the sidebar matches the nav list -- not that the list has a particular length.
    // (Round 155 added 'email-reports', which is what surfaced the literal.)
    expect(navButtons).toHaveLength(NAV_ITEMS.length);
    expect(navButtons.map((b) => b.getAttribute('aria-label'))).toEqual(NAV_ITEMS.map((n) => navLabel(n.key)));

    // Default section renders the General placeholder and its breadcrumb.
    // AWAITED, not asserted synchronously: the section body is a React.lazy chunk,
    // and the assertion used to win its race only because the chunk resolved inside
    // the microtask the synchronous query ran on. Adding a fifteenth lazy screen
    // changed that timing and the section was still showing `Loading...` here --
    // a flaky assertion that happened to pass, not a passing one. waitFor states
    // the real contract: the body arrives after the chunk resolves.
    await waitFor(() => {
      expect(within(sectionRoot()).getByRole('heading', { level: 1, name: navLabel('general') })).toBeInTheDocument();
    });
    const topbar = document.querySelector('.settings-topbar') as HTMLElement;
    expect(within(topbar).getByRole('heading', { name: navLabel('general') })).toBeInTheDocument();
  });

  it('clicking a page updates aria-current, the breadcrumb, and the section body', async () => {
    await openShell();
    await navigateByNav('tax-configuration');

    const active = document.querySelector('[data-testid="settings-sidebar"] [aria-current="page"]');
    expect(active).toHaveAttribute('aria-label', navLabel('tax-configuration'));
    const topbar = document.querySelector('.settings-topbar') as HTMLElement;
    expect(within(topbar).getByRole('heading', { name: navLabel('tax-configuration') })).toBeInTheDocument();
  });

  it('every renderSection key mounts its own screen under the shared scaffold', async () => {
    // ── Named sync assertion (this coupling used to be implicit DOM only) ──
    // Three lists stay independent on purpose: NAV_ITEMS owns labels/icons/
    // order, KEPT_SECTIONS owns the accepted deep-link names, SETTINGS_SCREENS
    // owns key -> component. None derives from another, so dropping a key
    // from any one of them fails here instead of rendering a blank body.
    const registryKeys = Object.keys(SETTINGS_SCREENS).sort();
    expect(registryKeys).toEqual(NAV_ITEMS.map((n) => n.key).sort());
    const keptNames = [...KEPT_SECTIONS].sort();
    expect(registryKeys).toEqual(keptNames);

    await openShell();

    // Loop over the nav registry: one key must map to one screen. Most
    // screens are still the rebuild placeholder; a screen that has migrated
    // onto real content is listed in MIGRATED below and must mount THAT, so
    // the sweep keeps covering every key instead of skipping the built ones.
    const placeholder = ftlValue('settings-screen-placeholder');
    const migrating = ftlValue('settings-screen-migrating');
    expect(placeholder).not.toBe('');
    expect(migrating).not.toBe('');

    // key -> the markers its real screens own, asserted as class selectors
    // inside the section. Business Defaults hosts the four regional-slice
    // cards; with the mocked IPC (no location configured) each renders its
    // own empty/error state, which is the element that proves it mounted.
    const migrated: Record<string, string[]> = {
      // The numbering card lands on its EMPTY state, not its error state: the
      // shared IPC mock answers every unknown command with undefined, so the
      // legal-entity read returns no rows. 92049d721 made that state reachable
      // (the card used to spin on "Loading…" forever when an org had no entity),
      // so the marker is the empty copy — an error here would mean the read
      // rejected, which is a different claim.
      'business-defaults': [
        'regional-settings-empty',
        'localpay-empty',
        'rcptfmt-empty',
        'fiscalnum-empty',
      ],
      'sync-conflicts': ['sync-conflict-review'],
      // Migrated 2026-09-21: the screen composes the real LicenseSettings
      // component, whose empty state is what a device with no licence shows.
      'license-subscription': ['settings-license-empty'],
      // Migrated 2026-09-19: the screen composes sections/DiagnosticsSection,
      // whose feature list proves the body mounted (mocked IPC resolves each
      // verdict, so the <ul> is present).
      'system-diagnostics': ['settings-diagnostics-list'],
      // Migrated 2026-09-29: the screen composes the real EdcTerminalsCard, the
      // same way system-diagnostics composes DiagnosticsSection. The card's own
      // classes are what proves the body mounted; with the mocked IPC resolving
      // an empty terminal list, `.edc-terminals-card` is its root and
      // `.edc-terminals-empty` is the state a device with no terminals shows.
      'devices-connectivity': ['edc-terminals-card', 'edc-terminals-empty'],
      // Migrated 2026-10-06: the screen composes the real
      // features/currency/ExchangeRateScreen. With the mocked IPC resolving an
      // empty rate list (and no currencies configured), the body's empty state
      // is what proves it mounted; .exchange-rate-config is its root, so both
      // are asserted.
      'exchange-rates': ['exchange-rate-config', 'exchange-rate-empty'],
      // Migrated 2026-10-06: composes the real features/settings
      // DataManagementScreen. With the mocked IPC (and the admin gate open in
      // this session) the body's tab strip is what proves it mounted.
      'data-management': ['data-mgmt', 'data-mgmt-tabs'],
      // Migrated 2026-10-06: composes the real features/tax screen with
      // `embedded`, which suppresses its duplicate <h1>. Without that prop the
      // section carried TWO headings named "Tax Configuration", and the
      // `getByRole('heading', { name })` in navigateByNav throws on an
      // ambiguous match — retried inside waitFor until the worker died with
      // "Reached heap limit". `.tax-config` is the composed body.
      'tax-configuration': ['tax-config'],
      // Migrated 2026-10-06: composes the real feature-flag screen with
      // `embedded`. .feature-toggle is its root and always renders. The search
      // box is deliberately NOT asserted: it is gated on `!loading && !error`,
      // and this file's IPC mock resolves `undefined`, so the composed screen
      // legitimately lands in its error arm instead.
      'features-modules': ['feature-toggle'],
      // Migrated 2026-10-06: composes the real offline-queue screen with
      // `embedded`. .offline-queue-screen is its root and always renders.
      'offline-queue': ['offline-queue-screen'],

      // Migrated 2026-10-25 (round 155): the screen registers as 'email-reports' and
      // composes the existing EmailReportSettings component directly. Under the mocked
      // IPC the schedule read rejects and the screen falls back to its defaults, which is
      // the state that proves the body mounted: .settings-form is its root wrapper and
      // the SMTP host field is always rendered once loading clears.
      'email-reports': ['settings-form'],

      // Round 158: the appearance screen composes the surviving AppearanceSettings
      // component. .appearance-settings is its root wrapper; the zoom and acceleration
      // controls inside read contexts AppProviders mounts, so the body renders with the
      // mocked IPC.
      'appearance': ['appearance-colour-row'],

      // Round 159: the Local API screen composes sections/LocalApiSection, whose header
      // Card renders on either shell (the tablet gets a notice in place of the controls),
      // so .settings-section-title is what proves the body mounted.
      'local-api': ['settings-section-title'],

      // Phase 8: the General Ledger screen renders its own body — chart, mappings
      // and trial balance cards. With the mocked IPC answering `undefined`, every
      // list read is normalized to empty by `asArray`, so the intro paragraph and
      // the three card headings are the elements that prove it mounted.
      'general-ledger': ['general-ledger-intro'],
      // Migrated 2026-10-06: composes the real GeneralSection, driven by
      // hooks/useStoreDraft. The form is the body; there is no wrapper class of
      // its own, so the marker is the store-name field the rebuild dropped.
      'general': ['settings-general-save-btn'],
      // Migrated 2026-10-06: composes the real SyncSection, driven by
      // hooks/useDataSyncDraft. The Cloud Sync card is the body; the save button
      // is this screen's own (the section's own actions live inside the card).
      'data-sync': ['settings-data-sync-save-btn'],
      // Migrated 2026-10-06: composes the sync-status half of SyncSection as its
      // body, sharing hooks/useDataSyncDraft with Data Sync. The Cloud Sync card
      // ALWAYS renders; the status indicator inside it does NOT, because this
      // file's IPC mock resolves nothing, so the draft is unconfigured and the
      // "not configured" arm is the correct branch to land on.
      'sync-status': ['settings-sync-status'],
      // Migrated 2026-10-06: the LAST scaffold, and the only greenfield one — its
      // provenance named no source section. It renders the shared RoleBadge (the
      // desktop shell's own component, which the tablet shows nowhere) plus the
      // audit-trail scope note. `.settings-section-title` is the card heading;
      // RoleBadge itself returns null without a session, which is why the heading
      // — not the badge — is what proves the body mounted.
      'security-account': ['settings-security-trail-note'],
    };

    for (const item of NAV_ITEMS) {
      const label = navLabel(item.key);
      expect(label, item.key + ' has no bundle label').not.toBe('');

      await navigateByNav(item.key);

      const root = sectionRoot();
      const section = root.querySelector('section.settings-screen-placeholder');
      expect(section, item.key + ' body must be the shared placeholder section').not.toBeNull();
      const body = section as HTMLElement;

      const markers = migrated[item.key];
      if (markers) {
        // A migrated screen must NOT fall back to the placeholder copy.
        expect(within(body).queryByText(placeholder), item.key + ' still shows the placeholder').toBeNull();
        // WAIT for the composed body instead of reading it synchronously. A
        // migrated screen is a SECOND lazy hop — screens/registry lazy-imports
        // this scaffold, which then lazy-imports (or composes) the feature
        // screen — so the section can still be showing Suspense's
        // `.section-loading` when navigateByNav resolves: that helper waits on
        // the SCAFFOLD heading, which renders before the inner chunk does.
        // MEASURED 2026-10-06: the synchronous read caught "Loading…" for
        // tax-configuration, and when the chunk lost the race badly enough the
        // whole worker was killed mid-resolution instead of failing the assert.
        for (const marker of markers) {
          await waitFor(() => {
            expect(
              document.querySelector('.' + marker),
              item.key + ' must mount its .' + marker + ' screen',
            ).not.toBeNull();
          });
        }
      } else {
        await waitFor(() => {
          expect(within(sectionRoot()).getAllByText(placeholder)).toHaveLength(1);
        });
      }
      // The migration note belongs to the SCAFFOLD, not to a finished screen.
      //
      // This assertion used to require it on EVERY screen, migrated ones included —
      // which is why 11 built screens still told users "Existing settings content will
      // move here selectively" (SecurityAccountScreen carried a comment citing this
      // very line as the reason). The rule now matches the registry: an un-migrated
      // screen shows the note, a migrated one must NOT.
      if (markers) {
        expect(
          within(sectionRoot()).queryByText(migrating),
          item.key + ' is migrated onto real content but still shows the "will move here" note',
        ).toBeNull();
      } else {
        await waitFor(() => {
          expect(within(sectionRoot()).getByText(migrating)).toBeInTheDocument();
        });
      }
    }
  }, 30000);

  it('honours an accepted deep-link section on mount and consumes the hash', async () => {
    window.location.hash = '#/settings/sync-status';
    await openShell();
    await navigateCheck('sync-status');
    expect(window.location.hash).toBe('');
  });

  it('treats old-IA deep links as unknown: default section, hash untouched', async () => {
    // 'receipt', 'appearance', 'topology' etc. are no longer KEPT_SECTIONS.
    window.location.hash = '#/settings/receipt';
    await openShell();
    expect(within(sectionRoot()).getByRole('heading', { level: 1, name: navLabel('general') })).toBeInTheDocument();
    expect(window.location.hash).toBe('#/settings/receipt');
  });

  it('filters the sidebar flat from the topbar search box', async () => {
    await openShell();
    const input = screen.getByRole('textbox', { name: ftlValue('settings-sidebar-search-aria') });
    fireEvent.change(input, { target: { value: 'diagnostics' } });

    await waitFor(() => {
      const sidebar = screen.getByTestId('settings-sidebar');
      const visible = Array.from(sidebar.querySelectorAll<HTMLButtonElement>('button.settings-nav-item'));
      expect(visible).toHaveLength(1);
      expect(visible[0]).toHaveAttribute('aria-label', navLabel('system-diagnostics'));
    });
  });
});

describe('SettingsPage topbar save flow (kept)', () => {
  // CONTRACT REVERSAL, deliberately: this case used to assert that Save on an
  // UNTOUCHED page re-stamped all seven families. That was the old fan-out's
  // behaviour (every task sent its WHOLE DTO), and it is the data-loss path -
  // an untouched page is exactly the page whose draft may be stale (org switch,
  // partial load). The page can no longer express "edit a field": after the
  // flat-IA rebuild it owns no draft inputs, so the edit-then-write half of this
  // case moved to useSettingsSave.test.tsx (describe 'with genuine edits'), and
  // what stays here is the new page-level contract: nothing to write, nothing
  // sent, nothing claimed.
  it('Save on an untouched page sends no settings write at all', async () => {
    await openShell();
    invokeMock.mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save settings/i }));

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /saved!/i })).toBeNull();
    });
    const writes = invokeMock.mock.calls.map((c) => String(c[0])).filter((c) => c.startsWith('set_') || c === 'update_sync_settings_scoped');
    expect(writes).toEqual([]);
    expect(screen.queryByText(ftlValue('settings-save-error'))).toBeNull();
    expect(screen.queryByText(ftlValue('settings-save-partial'))).toBeNull();
  });

  // Second half of the reversal above, and the one that mattered: the old fan-
  // out pushed the CONTEXT'S withSyncDefaults fallback into update_sync_settings
  // _scoped, whose serverUrl write is unconditional (sync.rs:64-82), so a clean
  // Save could invent a sync target the operator never chose - and, with a
  // partial load, clear a configured one. Same-name payload coverage (an EDITED
  // sync still carries the server's URL) moved to useSettingsSave.test.tsx.
  it('an untouched page sends no sync write, so no URL is invented or cleared', async () => {
    await openShell();
    invokeMock.mockClear();
    fireEvent.click(screen.getByRole('button', { name: /save settings/i }));

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /saved!/i })).toBeNull();
    });
    expect(lastInvokeArgs('update_sync_settings_scoped')).toBeUndefined();
  });

  it('withSyncDefaults keeps configured URLs and states untouched', () => {
    // The contract the save-default test above relies on, pinned directly.
    const configured = { serverUrl: 'https://sync.example.com', hasApiKey: true, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' };
    expect(withSyncDefaults(configured)).toBe(configured);
    expect(withSyncDefaults({ serverUrl: '   ', hasApiKey: false, enabled: false, resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main' })).toEqual({
      serverUrl: 'https://license.kasir.mu', hasApiKey: false, enabled: true,
      resolvedOrigin: 'https://license.kasir.mu', resolvedOriginSource: 'main',
    });
  });

  // The all-fail toast itself needs seven REAL writes, which the page can no
  // longer produce; that case moved to useSettingsSave.test.tsx ('reports every
  // task failing as an error even when all seven fires'). What the page still
  // owns is the other half of the same UI promise, which the old code got wrong
  // in the loud direction: an omitted task used to read as a failed one
  // (findIndex -1 -> undefined -> false), so a do-nothing Save on a page whose
  // writes are down must NOT be reported as a save error.
  it('is silent when every write API is down and nothing needed writing', async () => {
    for (const cmd of [
      'set_receipt_settings_scoped', 'set_store_settings_scoped', 'set_default_currency',
      'set_user_preferences_scoped', 'update_sync_settings_scoped',
      'set_brand_primary_colour_scoped', 'set_brand_store_name_scoped',
    ]) failCommands.add(cmd);

    await openShell();
    fireEvent.click(screen.getByRole('button', { name: /save settings/i }));

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /saved!/i })).toBeNull();
    });
    expect(screen.queryByText(ftlValue('settings-save-error'))).toBeNull();
  });

  // Partial-toast-with-a-real-edit moved to useSettingsSave.test.tsx ('refreshes
  // the snapshot per task, not wholesale'). The page-level residual it replaces
  // is the rule that made the old lookup dangerous: SKIPPED must never render as
  // FAILED, so a failing receipt write on an untouched page is invisible.
  it('does not report a partial save for a task it never sent', async () => {
    failCommands.add('set_receipt_settings_scoped');
    await openShell();
    fireEvent.click(screen.getByRole('button', { name: /save settings/i }));

    await waitFor(() => {
      expect(screen.queryByRole('button', { name: /saved!/i })).toBeNull();
    });
    expect(screen.queryByText(ftlValue('settings-save-partial'))).toBeNull();
    expect(invokeMock).not.toHaveBeenCalledWith('set_receipt_settings_scoped', expect.any(Object));
  });

  // Still the keyboard wiring, now asserted on the path that reaches the fan-out
  // at all: the read-backs. The write assertion went with the contract above.
  it('Ctrl+S runs the same save path (it reads the server back)', async () => {
    await openShell();
    invokeMock.mockClear();
    fireEvent.keyDown(document, { key: 's', ctrlKey: true });

    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('get_store_settings_scoped', expect.any(Object));
    });
    expect(invokeMock).not.toHaveBeenCalledWith('set_store_settings_scoped', expect.any(Object));
  });

  // aria-busy is a STATE, so it survives the reversal - but it can now only be
  // reached by a save with something to write, which the flat-IA page cannot
  // produce. The in-flight half moved to useSettingsSave.test.tsx ('brackets
  // only real writes with the saving state'). What the page must guarantee
  // instead is the negative: the zero-task short-circuit resolves BEFORE
  // setSaving(true), so an untouched Save never flickers busy.
  it('Save never enters the busy state when there is nothing to write', async () => {
    await openShell();
    const saveBtn = screen.getByRole('button', { name: /save settings/i });
    fireEvent.click(saveBtn);

    await waitFor(() => {
      expect(saveBtn).toBeInTheDocument();
    });
    expect(saveBtn).not.toHaveAttribute('aria-busy', 'true');
    expect(saveBtn).toHaveTextContent(ftlValue('settings-btn-save'));
  });
});

describe('SettingsPage load lifecycle and chrome (kept)', () => {
  it('shows the loading skeleton before the APIs resolve', () => {
    renderPage();
    expect(document.querySelector('.settings-loading-card')).toBeInTheDocument();
  });

  it('renders a localized error with a working retry when all APIs fail', async () => {
    invokeMock.mockRejectedValue(new Error('IPC error'));
    renderPage();
    await waitFor(() => {
      expect(screen.getByRole('alert')).toBeInTheDocument();
    });
    expect(screen.getByText(ftlValue('settings-load-failed'))).toBeInTheDocument();

    const retry = screen.getByRole('button', { name: ftlValue('settings-retry') });
    invokeMock.mockImplementation(defaultImpl);
    fireEvent.click(retry);
    await waitFor(() => {
      expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
    });
  });

  it('treats an absent settings row as defaults, not a partial failure', async () => {
    // A fresh provisioned store has NO sync row: `get_sync_settings_scoped`
    // resolves null. That is absence, not failure — measured on the tablet
    // 2026-10-07, where loadAll counted a resolved null as a failed source
    // and every cold start toasted "Some settings could not be loaded" with
    // zero rejected invokes behind it.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      invokeMock.mockImplementation((cmd: string): Promise<unknown> => {
        if (cmd === 'get_sync_settings_scoped') return Promise.resolve(null);
        return defaultImpl(cmd);
      });
      renderPage();
      await waitFor(() => {
        expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
      });
      await act(async () => {
        await vi.advanceTimersByTimeAsync(PARTIAL_ERROR_TOAST_MS + 500);
      });
      expect(screen.queryByText(ftlValue('settings-load-partial'))).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('collapses a token-swap storm into one fan-out', async () => {
    // The tablet's cold start: the provider mounts on the first (fallback)
    // token and the workspace activation replaces it within moments. Firing
    // one full fan-out per token races the activation writes and rejected a
    // currency read mid-storm (walk-diag 2026-10-07). The initial load must
    // wait for the token to be quiet, then run ONCE with the final token.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const page = renderPage();
      workspaceState.sessionToken = 'token-b';
      rerenderWithProviders(page, <TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
      workspaceState.sessionToken = 'token-c';
      rerenderWithProviders(page, <TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
      await act(async () => {});

      const storeCalls = () => invokeMock.mock.calls.filter((c) => c[0] === 'get_store_settings_scoped');
      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS - 100); // inside the window
      });
      expect(storeCalls().length).toBe(0); // nothing fired mid-storm

      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 250); // past the quiet window
      });
      const calls = storeCalls();
      expect(calls.length).toBe(1);
      expect(calls[0]![1]).toEqual({ sessionToken: 'token-c' });
    } finally {
      vi.useRealTimers();
    }
  });

  it('toasts a partial-load warning that persists past the confirmation window', async () => {
    // The toast is confirmation-gated (see SettingsPage): a failure must still
    // be present PARTIAL_ERROR_TOAST_MS after initialization. A real failure
    // is — so it still surfaces, just not at the first paint.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      failCommands.add('get_sync_settings_scoped');
      await openShell();
      await act(async () => {
        await vi.advanceTimersByTimeAsync(PARTIAL_ERROR_TOAST_MS + 500);
      });
      expect(screen.getByText(ftlValue('settings-load-partial'))).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it('does not toast a partial load that the replacement token clears', async () => {
    // The tablet race, measured 2026-10-07: the provider mounts on the first
    // (fallback-instance) token, one source rejects, and the workspace
    // activation swaps the token — the initial-load effect then re-runs the
    // whole fan-out and every source succeeds. A toast fired at snapshot time
    // was already stale by the time anyone could read it.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      failOnceCommands.set('get_sync_settings_scoped', 1);
      const page = renderPage();
      // Both loads below are DEBOUNCED (SettingsContext.INITIAL_LOAD_DEBOUNCE_MS,
      // d8d6a6aa2). Under fake timers the quiet window only elapses when advanced,
      // so each render's load must be released explicitly.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50);
      });
      await waitFor(() => {
        expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
      });

      // The swap: WorkspaceContext hands out the real token and the page
      // rerenders — the provider's loadAll is keyed on sessionToken.
      workspaceState.sessionToken = 'swapped-token';
      rerenderWithProviders(page, <TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50);
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(PARTIAL_ERROR_TOAST_MS + 500);
      });
      expect(screen.queryByText(ftlValue('settings-load-partial'))).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('keeps the skeleton while a superseded load is still outstanding', async () => {
    // loadAll's finally must honour the same invariant loadScoped documents:
    // a load that a token swap superseded may NOT clear the CURRENT load's
    // spinner. If it does, the page initializes from DEFAULT_SETTINGS in the
    // gap — empty version, blank store — and B's real data lands into an
    // already-initialized snapshot that never adopts it.
    vi.useFakeTimers({ shouldAdvanceTime: true });
    // Manual deferreds: `Promise.withResolvers` needs the ES2024 lib, which
    // this package does not target.
    let releaseA: (v: unknown) => void = () => {};
    const gateA = new Promise<unknown>((resolve) => { releaseA = resolve; });
    let releaseB: (v: unknown) => void = () => {};
    const gateB = new Promise<unknown>((resolve) => { releaseB = resolve; });
    try {
      let storeCalls = 0;
      invokeMock.mockImplementation((cmd: string) => {
        if (cmd === 'get_store_settings_scoped') {
          const n = storeCalls;
          storeCalls += 1;
          if (n === 0) return gateA;
          if (n === 1) return gateB;
        }
        return defaultImpl(cmd);
      });

      const page = renderPage();
      // The initial load is DEBOUNCED (SettingsContext.INITIAL_LOAD_DEBOUNCE_MS,
      // added in d8d6a6aa2): nothing is in flight until the quiet window elapses,
      // so the deferred gate below is not reached until it does. Advancing here is
      // what makes "load A is in flight" true rather than assumed.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50);
      });
      // Load A (token A) is in flight and held: the hub is still a skeleton.
      expect(document.querySelector('.settings-loading')).not.toBeNull();

      // Swap the token: the provider starts load B (held via its own gate).
      workspaceState.sessionToken = 'swapped-token';
      rerenderWithProviders(page, <TestWrapper><SettingsPage /></TestWrapper>, settingsFtl, sharedFtl);
      // The token swap re-runs the same debounced effect, so load B is scheduled
      // rather than immediate. Advancing is what puts B in flight.
      await act(async () => {
        await vi.advanceTimersByTimeAsync(INITIAL_LOAD_DEBOUNCE_MS + 50);
      });

      // A resolves now. A is stale — it must NOT clear B's spinner.
      await act(async () => { releaseA({ name: '', address: '', taxId: '', currency: 'USD', branch: '' }); });
      expect(document.querySelector('.settings-loading')).not.toBeNull();
      expect(screen.queryByTestId('settings-sidebar')).not.toBeInTheDocument();

      // B resolves: the hub initializes from B's data.
      await act(async () => { releaseB({ name: '', address: '', taxId: '', currency: 'USD', branch: '' }); });
      expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
      expect(document.body.textContent).toContain('0.0.4');
    } finally {
      vi.useRealTimers();
    }
  });

  it('renders the footer theme toggle and app version', async () => {
    await openShell();
    expect(screen.getByRole('button', { name: /switch to light/i })).toBeInTheDocument();
    expect(document.body.textContent).toContain('0.0.4');
  });

  it('persists the sidebar collapsed toggle', async () => {
    await openShell();
    const collapse = ftlValue('settings-sidebar-collapse-aria');
    fireEvent.click(screen.getByRole('button', { name: collapse }));
    await waitFor(() => {
      expect(localStorage.getItem('settings-sidebar-collapsed')).toBe('true');
    });
  });

  it('opens mobile sidebar drawer when clicking the topbar menu button', async () => {
    await openShell();
    const sidebar = screen.getByTestId('settings-sidebar');
    expect(sidebar).not.toHaveClass('mobile-open');

    const expandAria = ftlValue('settings-sidebar-expand-aria');
    const menuBtn = screen.getByRole('button', { name: expandAria });
    expect(menuBtn).toHaveClass('settings-topbar-menu-btn');

    fireEvent.click(menuBtn);
    expect(sidebar).toHaveClass('mobile-open');
    const backdrop = document.querySelector('.settings-sidebar-backdrop');
    expect(backdrop).toHaveClass('visible');

    // Dismiss via backdrop click
    fireEvent.click(backdrop as HTMLElement);
    expect(sidebar).not.toHaveClass('mobile-open');
    expect(backdrop).not.toHaveClass('visible');
  });

  it('does not block window close while nothing is dirty', async () => {
    await openShell();
    const event = new Event('beforeunload', { cancelable: true, bubbles: true });
    const spy = vi.spyOn(event, 'preventDefault');
    window.dispatchEvent(event);
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});

// ── Shell seams (round 61) ─────────────────────────────────────────
// Four things the page owns that no earlier case reached: the PG
// dead-letter read and both of its badge arms, the heading focus
// hand-off, the shell's context-menu suppression and the form's own
// submit wiring.
describe('SettingsPage shell seams (round 61)', () => {
  it('feeds the PG dead-letter count into both nav badges', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'pg_sync_status_scoped') return Promise.resolve({ deadLetterCount: 4 });
      return defaultImpl(cmd);
    });
    await openShell();
    // Two rows carry the badge (Data & Sync, Sync Conflicts), each naming the
    // same count -- the badge is the nav's only signal that the queue holds
    // unrecoverable writes.
    const badges = Array.from(document.querySelectorAll('.settings-nav-count-badge'));
    await waitFor(() => {
      expect(Array.from(document.querySelectorAll('.settings-nav-count-badge'))).toHaveLength(2);
    });
    const settled = Array.from(document.querySelectorAll('.settings-nav-count-badge'));
    expect(settled.map((b) => b.textContent)).toEqual(['4', '4']);
    expect(badges.length).toBeGreaterThanOrEqual(0);
    expect(lastInvokeArgs('pg_sync_status_scoped')).toEqual({ sessionToken: 'test-token' });
  });

  it('shows no badge when the queue is empty, and still asks', async () => {
    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === 'pg_sync_status_scoped') return Promise.resolve({ deadLetterCount: 0 });
      return defaultImpl(cmd);
    });
    await openShell();
    await waitFor(() => {
      expect(lastInvokeArgs('pg_sync_status_scoped')).toEqual({ sessionToken: 'test-token' });
    });
    expect(document.querySelectorAll('.settings-nav-count-badge')).toHaveLength(0);
  });

  it('treats an unreadable PG status as no badge, not as a failure', async () => {
    failCommands.add('pg_sync_status_scoped');
    await openShell();
    await waitFor(() => {
      expect(within(sectionRoot()).getByRole('heading', { level: 1 })).toBeInTheDocument();
    });
    // The badge's absence is the whole contract: the nav must not invent a
    // count, and the failure must not reach the shell as a load error either.
    expect(document.querySelectorAll('.settings-nav-count-badge')).toHaveLength(0);
    expect(document.querySelector('.settings-page[data-initialized="true"]')).not.toBeNull();
  });

  it('skips the PG read entirely when no scoped token has been minted', async () => {
    workspaceState.sessionToken = null;
    renderPage();
    await waitFor(() => {
      expect(screen.getByTestId('settings-sidebar')).toBeInTheDocument();
    });
    const reads = invokeMock.mock.calls.filter((c) => String(c[0]) === 'pg_sync_status_scoped');
    expect(reads).toEqual([]);
  });

  it('focuses the section heading and gives its tabindex back on blur', async () => {
    await openShell();
    // Appearance renders its cards from the loaded settings alone, so its
    // headings exist without a location read (Business Defaults' cards each
    // show their own empty state instead, which is why the first attempt here
    // found no h2 at all). The body is still a lazy chunk, so this is also the
    // case that pins the hand-off's first-visit retry: before that fix the mark
    // landed only on a SECOND visit, once the chunk was cached.
    await navigateByNav('appearance');
    // Wait for the EFFECT's mark, not merely for an h2: the section body
    // re-renders when the settings fan-out settles, and a node captured before
    // that is replaced by one the effect never touched.
    const heading = await waitFor(() => {
      const el = document.querySelector<HTMLElement>('.settings-section-content h2[tabindex="-1"]');
      if (!el) throw new Error('the section heading never took focus');
      return el;
    });
    heading.focus({ preventScroll: true });
    expect(document.activeElement).toBe(heading);
    fireEvent.blur(heading);
    expect(heading).not.toHaveAttribute('tabindex');
  });

  it('gives up quietly in a section whose body has no heading', async () => {
    await openShell();
    await navigateByNav('business-defaults');
    // Business Defaults renders one empty state per card (no location yet), so
    // the section has no h2 at all: the hand-off must exhaust its retry window
    // without focusing something else, marking anything, or looping.
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 260));
    });
    expect(document.querySelector('.settings-section-content h2[tabindex]')).toBeNull();
    expect(within(sectionRoot()).getByRole('heading', { level: 1 })).toBeInTheDocument();
  });

  it('suppresses the shell context menu', async () => {
    await openShell();
    const page = document.querySelector('.settings-page');
    expect(page).not.toBeNull();
    expect(fireEvent.contextMenu(page as Element)).toBe(false);
  });

  it('renders the Revert control hidden, because nothing can dirty the page', async () => {
    await openShell();
    const revert = screen.getByRole('button', { name: /revert/i });
    // After the flat-IA rebuild this page owns no draft inputs and no section
    // reports an edit back, so isDirty never becomes true: the control keeps
    // its hidden class and its tabIndex of -1 for the life of the page, which
    // makes handleRevert unreachable from the UI (recorded as a ceiling, not
    // pretended to be covered).
    expect(revert).toHaveClass('settings-btn-revert--hidden');
    expect(revert).toHaveAttribute('tabindex', '-1');
  });

  it('runs the save path from the form submit, not only from the button', async () => {
    await openShell();
    invokeMock.mockClear();
    const form = document.querySelector('#settings-form');
    expect(form).not.toBeNull();
    fireEvent.submit(form as HTMLFormElement);
    await waitFor(() => {
      expect(invokeMock).toHaveBeenCalledWith('get_store_settings_scoped', expect.any(Object));
    });
  });
});
describe('SettingsPage shell seams (round 162)', () => {
  it('re-applies the saved accent palette when the always-rendered Revert control is clicked', async () => {
    await openShell();
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--color-accent')).toBe('#4f46e5');

    // Simulate drift away from the saved snapshot: the Revert path must put the
    // derived palette back (:281-282), not just clear the dirty flag (:283).
    root.style.setProperty('--color-accent', 'rgb(1, 2, 3)');
    fireEvent.click(document.querySelector('.settings-btn-revert') as HTMLElement);

    await waitFor(() => expect(root.style.getPropertyValue('--color-accent')).toBe('#4f46e5'));
    // With no unsaved change the confirm guard stays shut.
    expect(screen.queryByTestId('unsaved-changes-dialog')).toBeNull();
  });

  it('retries the token mint, not the workspace list, when the tablet session token errored', async () => {
    setShellKind('tablet');
    workspaceState.sessionToken = null;
    workspaceState.sessionError = 'mint failed';
    renderPage();

    const alert = await screen.findByRole('alert');
    // The token-mint failure, not the empty-home one.
    expect(alert).toHaveTextContent(/Could not start the session for this workspace/i);
    fireEvent.click(within(alert).getByRole('button', { name: /retry/i }));

    expect(workspaceState.retrySessionToken).toHaveBeenCalledTimes(1);
    expect(workspaceState.retry).not.toHaveBeenCalled();
  });
});

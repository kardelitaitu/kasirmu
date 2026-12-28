// ── AppShell boot gate: an unknown answer must never be written as a fact ────
//
// The desktop boot effect (ui/src/app/AppShell.tsx) used to decide
// three things from ONE try/catch around a Promise.all, and its catch wrote
// `hasActiveLicense = true` AND `hasCompletedSetup = true`. A single transient
// IPC throw therefore suppressed the activation screen, suppressed the setup
// wizard, and — because the !session branch offers owner creation whenever
// has_users answered `false` — could hand out first-run owner bootstrap. One
// boolean meant both "we checked" and "it is so".
//
// The model now separates AVAILABILITY (`bootAllowed`) from the TRUTH CLAIM
// (`licenseState`: active | grace | inactive | unknown) and from the
// setup-complete flag, and each boot read is caught on its own.
//
// INVARIANTS THIS FILE PINS (do not relax them by "simplifying" the flags back
// into one boolean):
//   (1) a read that threw yields `unknown` and writes true into nothing;
//   (2) `bootAllowed` may be true because of a completed-setup read ONLY when
//       that specific call succeeded — the pass that keeps a paying existing
//       install from being nagged into a second owner account is preserved
//       verbatim, which is the compatibility contract of this change;
//   (3) one failing call cannot forge another call's answer;
//   (4) only an unusable/unknown licence with no other evidence blocks;
//       inactive/unknown is otherwise surfaced by the non-blocking badge.
//
// Out of scope here, unchanged by design: the `import.meta.env.DEV` bypass
// (dev-only, no IPC), and the Rust-side trust decision
// (crates/kasirmu-bridge/src/auth.rs:611-621 is the only pre-activation gate).
//
// WHY `completed` CANNOT BE THE LICENCE FLAG: get_setup_status's `completed`
// is the SETUP-WIZARD DISMISSAL (crates/kasirmu-bridge/src/setup.rs reads
// keys::SHOW_SETUP_WIZARD), not activation — so it is reachable on a
// never-activated install. It may still open the door (rule 2), but it may no
// longer be reported as "the licence is valid", and it is never inferred from
// a call that failed.

import { describe, expect, it, vi, beforeEach, afterEach, type Mock } from 'vitest';
import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { act } from 'react';
import type { ReactNode } from 'react';
import { renderWithProviders } from '@/__tests__/test-utils/render';
import AppShell from '@/app/AppShell';
import { clearPages } from '@/registries/page-registry';
import settingsFtl from '@/locales/settings.ftl?raw';
import staffFtl from '@/locales/staff.ftl?raw';
import type * as BrowserModule from '@/api/browser';

// ── Boot IPC: per-test answers, including the ability to make a call THROW ──

const mockGetLicenseStatus: Mock<() => Promise<unknown>> = vi.fn();
const mockGetFirstRunState: Mock<() => Promise<unknown>> = vi.fn();
const mockHasUsers: Mock<() => Promise<unknown>> = vi.fn();

vi.mock('@/api/license', () => ({
  getLicenseStatus: () => mockGetLicenseStatus(),
  activateLicense: vi.fn(),
  renewLicense: vi.fn(),
  checkLicenseStatusScoped: vi.fn(),
  getMachineId: vi.fn(),
  getHardwareFingerprint: vi.fn(),
}));

// The boot gate resolves the terminal id before reading the first-run state
// (ADR #56 §2.1), so it must answer or the gate never settles.
vi.mock('@/api/system', () => ({
  getDeviceId: vi.fn(() => Promise.resolve('dev-1')),
}));

// The boot path reaches exactly ONE staff function: `hasUsers`
// (ui/src/app/AppShell.tsx:24, called at :201 and :215 — nothing
// else from `@/api/staff` is imported by anything this file renders). An earlier
// revision of this file also defined `listStaff`, `getStaff`, `createStaff`,
// `updateStaff` and `deleteStaff` — NONE of which `@/api/staff` exports (the
// live surface is `listStaffScoped` / `getStaffProfileScoped` /
// `createStaffScoped` / `updateStaffScoped` / `deleteRoleScoped`), so they
// answered calls the code under test can never make, and `bootstrapOwner`
// belongs to CreatePinScreen, which this file stubs outright. A phantom surface
// is the worst shape a mock can take: it looks like coverage while the real
// call runs unmocked, so the surface here is exactly the one call made.
vi.mock('@/api/staff', () => ({
  hasUsers: () => mockHasUsers(),
}));

vi.mock('@/api/settings', () => ({
  getFirstRunState: () => mockGetFirstRunState(),
  provisionDevice: vi.fn(() => Promise.resolve()),
  getEnabledFeatures: vi.fn(() => Promise.resolve({ features: [] })),
  getStoreSettings: vi.fn(() =>
    Promise.resolve({ name: '', address: '', taxId: '', currency: 'IDR', branch: '', logo: '' }),
  ),
  getReceiptSettings: vi.fn(() =>
    Promise.resolve({
      showCurrency: true, decimalSeparator: 'dot', showTax: true,
      footer: '', paperWidth: 'standard', showTableNumber: false,
      marginTop: 0, marginBottom: 0, marginLeft: 0, marginRight: 0,
    }),
  ),
  listCreditSales: vi.fn(() => Promise.resolve([])),
  settleCredit: vi.fn(),
}));

// ── Screens: stubs, so each test asserts WHICH gate the shell landed on ─────

vi.mock('@/features/auth/LicenseActivationScreen', () => ({
  // The stub exposes the callback so a case can walk the activation -> bootstrap
  // hand-off; the other cases only assert which gate rendered.
  default: ({ onActivated, initialError }: { onActivated?: () => void; initialError?: string | null }) => (
    <div data-testid="license-activation-screen">
      <span data-testid="activation-stub-error">{initialError ?? ''}</span>
      <button type="button" data-testid="activation-stub-activate" onClick={onActivated}>activate</button>
    </div>
  ),
}));
vi.mock('@/features/auth/CreatePinScreen', () => ({
  default: ({ onCreated }: { onCreated?: () => void }) => (
    <div data-testid="create-pin-screen">
      <button type="button" data-testid="create-pin-stub-created" onClick={onCreated}>created</button>
    </div>
  ),
}));
vi.mock('@/features/auth/StaffLoginScreen', () => ({
  default: () => <div data-testid="staff-login-screen" />,
}));
vi.mock('@/features/setup/ProvisioningFlow', () => ({
  default: ({ onProvisioned }: { onProvisioned?: () => void }) => (
    <div data-testid="provisioning-flow">
      <button type="button" data-testid="provisioning-stub-done" onClick={onProvisioned}>done</button>
    </div>
  ),
}));
vi.mock('@/features/workspaces/WorkspaceHome', () => ({
  default: () => <div data-testid="workspace-home" />,
}));
vi.mock('@/features/kds/KdsScreen', () => ({ default: () => <div data-testid="kds-screen" /> }));
vi.mock('@/features/retail/RetailPosScreen', () => ({ default: () => <div data-testid="retail-pos-screen" /> }));
vi.mock('@/features/sales/PosScreen', () => ({ default: () => <div data-testid="pos-screen" /> }));
vi.mock('@/features/settings/WorkspaceSettingsModal', () => ({ default: () => null }));
vi.mock('@/features/memo/MemoBanner', () => ({ default: () => <div data-testid="memo-banner" /> }));

// ── The dashboard hand-off: the badge names an action, so it must perform it ──
//
// The inactive-licence badge renders the BACKEND's sentence (crates/kasirmu-bridge/
// src/license.rs — "No license found. Please activate."), which told the operator
// to do something the shell offered no way to do. Settings cannot activate
// either: activation needs the merchant ACCOUNT, and this device is the thing
// being activated against. So the badge opens the web dashboard, and this mock
// is the seam the component calls through — `openDashboardActivation` is a named
// import, so replacing it here is exactly what the click resolves to. The URL it
// would build is pinned separately in dashboardActivationUrl.test.ts.
const activationOpened = vi.hoisted(() => ({ locales: [] as (string | null | undefined)[] }));
vi.mock('@/api/browser', async (importOriginal) => ({
  ...(await importOriginal<typeof BrowserModule>()),
  openDashboardActivation: (locale: string | null | undefined) => {
    activationOpened.locales.push(locale);
  },
}));

// ── Hooks / contexts the shell reads before it can decide ──────────────────

const mockAuth: Mock<() => unknown> = vi.fn();
vi.mock('@/contexts/AuthContext', () => ({ useAuth: () => mockAuth() }));

const mockWorkspace: Mock<() => unknown> = vi.fn();
vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => mockWorkspace(),
  WorkspaceProvider: ({ children }: { children: ReactNode }) => <>{children}</>,
}));

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: () => ({
    enabled: new Set<string>(),
    loading: false,
    isEnabled: () => true,
    loaded: true,
    filterRoutes: (routes: string[]) => routes,
    error: null,
  }),
  FEATURES: {
    KITCHEN_DISPLAY: 'kitchen-display',
    TABLE_MANAGEMENT: 'table-management',
    USB_SCALE: 'usb-scale',
    QUICK_RETURN: 'quick-return',
    SERIAL_TRACKING: 'serial-tracking',
  } as const,
}));

vi.mock('@/hooks/useTerminalProfile', () => ({
  useTerminalProfile: () => ({ profile: null, loading: false, isKdsKiosk: false, error: null }),
}));

// The real idle timer would lock the shell mid-test.
vi.mock('@/hooks/useIdleTimer', () => ({ useIdleTimer: (_cb: () => void) => {} }));

// ── Fixtures ───────────────────────────────────────────────────────────────

/** Licence verdicts use the camelCase LicenseStatusDto shape. */
const LICENCE_ACTIVE = { isActive: true, status: 'valid', tier: 'pro', payload: null, message: null };
const LICENCE_MISSING = { isActive: false, status: 'missing', tier: null, payload: null, message: null };
const LICENCE_EXPIRED = {
  isActive: false, status: 'expired', tier: 'pro', payload: null, message: 'License expired',
};
const LICENCE_GRACE = {
  isActive: true, status: 'gracePeriod', tier: 'pro', payload: null, message: null,
};
const SETUP_DONE = { state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null };
const SETUP_FRESH = { state: 'unprovisioned' };
const USERS_PRESENT = { has_users: true };
const USERS_NONE = { has_users: false };

const THROWS = () => Promise.reject(new Error('IPC unavailable'));

function authSession(signedIn: boolean) {
  mockAuth.mockReturnValue({
    session: signedIn
      ? {
        user_id: 'u1', role_name: 'owner', role_id: 'r1', display_name: 'Owner',
        permissions: ['*'],
      }
      : null,
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    swapSession: vi.fn(),
    pickerTicket: null,
    isManager: false,
    isOwner: true,
  });
}

/** `activeWorkspace: null` lands the shell on its WorkspaceHome branch. */
function workspaceHome() {
  mockWorkspace.mockReturnValue({
    activeWorkspace: null,
    setActiveWorkspace: vi.fn(),
    availableWorkspaces: [],
    workspaceScreens: [],
    loading: false,
  });
}

/** Mount, drain the boot IPC, and wait for the splash to clear. */
async function boot() {
  await renderWithProviders(<AppShell />, settingsFtl, staffFtl);
  await act(async () => {});
  await waitFor(() => { expect(document.querySelector('.app-splash')).toBeNull(); });
}

// ── Tests ──────────────────────────────────────────────────────────────────

describe('AppShell boot gate — unknown is not a licence', () => {
  beforeEach(() => {
    // The DEV bypass skips the boot IPC entirely; this file is about the IPC.
    vi.stubEnv('DEV', false);
    clearPages();
    window.location.hash = '';
    authSession(false);
    workspaceHome();
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    vi.clearAllMocks();
  });

  it('walks activation, the owner bootstrap and login once the flow reports success', async () => {
    // A fresh install the licence cannot vouch for: unactivated, unprovisioned and
    // with no accounts. Every gate points at ActivationFlow.
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    await boot();
    await waitFor(() => expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument());

    // Activation succeeded: ActivationFlow swaps to its own CreatePinScreen step.
    fireEvent.click(screen.getByTestId('activation-stub-activate'));
    await waitFor(() => expect(screen.getByTestId('create-pin-screen')).toBeInTheDocument());
    expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();

    // The owner PIN exists now, so the shell may boot — and with no session it lands
    // on the first-run bootstrap screen, whose own onCreated flips hasAnyUsers.
    fireEvent.click(screen.getByTestId('create-pin-stub-created'));
    await waitFor(() => expect(screen.getByTestId('create-pin-screen')).toBeInTheDocument());
    expect(screen.queryByTestId('boot-badge-license-unknown')).not.toBeInTheDocument();

    fireEvent.click(screen.getByTestId('create-pin-stub-created'));
    await waitFor(() => expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument());
  });

  it('hands the licence verdict to the activation screen as its initial error', async () => {
    // An EXPIRED licence on a fresh install: bootAllowed stays false, and the
    // verdict's message is what the activation screen opens with.
    mockGetLicenseStatus.mockResolvedValue(LICENCE_EXPIRED);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    await boot();
    await waitFor(() => expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument());
    expect(screen.getByTestId('activation-stub-error')).toHaveTextContent('License expired');
  });

  it('clears the provisioning gate and re-reads the subscription when setup reports done', async () => {
    // Licence fine, accounts present, session signed in — but the setup read still
    // says unprovisioned, so the shell holds ProvisioningFlow rather than a screen.
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);
    authSession(true);

    await boot();
    await waitFor(() => expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument());

    fireEvent.click(screen.getByTestId('provisioning-stub-done'));
    await waitFor(() => expect(screen.queryByTestId('provisioning-flow')).toBeNull());
    // WorkspaceHome is lazy(): the gate clears into the Suspense fallback
    // first, so wait for the screen itself, as the happy paths below do.
    await waitFor(() => expect(screen.getByTestId('workspace-home')).toBeInTheDocument());
  });

  it('ignores boot reads that settle after the shell unmounted', async () => {
    // The boot fan-out outlives an unmounted shell whenever the three reads are slow
    // (a tablet switching workspaces mid-boot). Their continuations must return before
    // touching state.
    let releaseLicense: (v: unknown) => void = () => {};
    mockGetLicenseStatus.mockImplementation(() => new Promise((resolve) => { releaseLicense = resolve; }));
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    const { unmount } = await renderWithProviders(<AppShell />, settingsFtl, staffFtl);
    await act(async () => {});
    unmount();

    await act(async () => {
      releaseLicense(LICENCE_ACTIVE);
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(document.querySelector('.app-splash')).toBeNull();
  });

  // (i) ── the whole boot round-trip throws on a fresh install ───────────────
  it('every boot read throws → activation screen is reachable, nothing is marked complete', async () => {
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockImplementation(THROWS);
    mockHasUsers.mockImplementation(THROWS);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument();
    });
    // The old catch rendered BOTH of these instead: it wrote true into the
    // licence flag AND into the setup flag, so an unactivated install skipped
    // activation, had its wizard suppressed, and went on to offer owner
    // creation. All three must be absent.
    expect(screen.queryByTestId('staff-login-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('workspace-home')).not.toBeInTheDocument();
    expect(screen.queryByTestId('provisioning-flow')).not.toBeInTheDocument();
  });

  it('setup read succeeds as fresh + licence read throws → still gated, wizard not forged', async () => {
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument();
    });
  });

  // (ii) ── the historical pass, kept, but the verdict no longer lies ────────
  it('setup.completed succeeded + licence read throws → login WITH the unknown badge, licence never claimed active', async () => {
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();
    // The badge only renders from licenseState === 'unknown'. Had the failed
    // read written 'active' (the old `setHasActiveLicense(true)`), no badge
    // would exist at all — that is the whole claim of this case.
    expect(screen.getByTestId('boot-badge-license-unknown')).toBeInTheDocument();
    expect(screen.getByTestId('boot-status-badges')).toBeInTheDocument();
    expect(screen.queryByTestId('boot-badge-license-inactive')).not.toBeInTheDocument();
  });

  it('licence read succeeded as INACTIVE + setup.completed succeeded → login + inactive badge', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_EXPIRED);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.getByTestId('boot-badge-license-inactive')).toBeInTheDocument();
    expect(screen.getByTestId('boot-badge-license-inactive')).toHaveTextContent('License expired');
  });

  it('licence read throws but accounts exist → boot allowed by the ANSWERED call, licence stays unknown', async () => {
    // The case the shared catch used to cover by forging two flags: the
    // settings key itself is unreadable, so `completed` is unavailable, yet
    // the install is plainly not fresh. Access is preserved — by evidence.
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockImplementation(THROWS);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.getByTestId('boot-badge-license-unknown')).toBeInTheDocument();
  });

  // (iv) ── has_users: unknown is not "no users" ────────────────────────────
  it('has_users REJECTS → no owner-bootstrap screen, login + users-unknown badge', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockImplementation(THROWS);

    await boot();

    // The rejected read used to write `false`, which is precisely the value
    // that opens first-run owner creation.
    expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.getByTestId('boot-badge-users-unknown')).toBeInTheDocument();
  });

  it('has_users answers "no accounts" on an activated install → bootstrap offered, no unknown badge', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('create-pin-screen')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('boot-badge-users-unknown')).not.toBeInTheDocument();
    expect(screen.queryByTestId('boot-status-badges')).not.toBeInTheDocument();
  });

  // (v) ── a fresh, never-activated install is still gated by the licence ────
  it('inactive licence + fresh setup + no accounts → activation screen, not owner creation', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_MISSING);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_NONE);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
  });

  // (iii) ── the happy paths, unchanged ─────────────────────────────────────
  it('happy path: active licence + completed setup + session → shell, no badge', async () => {
    authSession(true);
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('boot-status-badges')).not.toBeInTheDocument();
    expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('provisioning-flow')).not.toBeInTheDocument();
  });

  it('happy path: active licence + completed setup, nobody signed in → login, no badge', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('boot-status-badges')).not.toBeInTheDocument();
  });

  it('grace period on an existing install → login, no activation screen, no blocking badge', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_GRACE);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('boot-status-badges')).not.toBeInTheDocument();
  });

  it('active licence + signed-in + wizard NOT completed → the setup wizard really is live', async () => {
    // Rule (2)'s counterpart: `setupKnownComplete` is a real flag, not a
    // constant the catch can write. A successful `completed: false` read must
    // still reach the wizard.
    authSession(true);
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_FRESH);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
    });
  });

  // (vi) ── the one verdict no other case in this file can observe ──────────
  // Measured, not assumed: deleting the grace classification at AppShell.tsx:235
  // (a `gracePeriod` read then falls through to `isActive` and is classified
  // `active`) passes every other case in this file, because LICENCE_GRACE also
  // carries `isActive: true` and, like active, it neither blocks nor badges.
  // The gate's OUTCOME is identical for the two states, so the only observable
  // difference left is the warning the grace verdict raises at :255-256.
  // Without asserting that, "grace is tracked as its own state" is a comment
  // about the type, not a tested claim about the shell.
  it('grace period is classified GRACE, not folded into active — the warning is raised', async () => {
    mockGetLicenseStatus.mockResolvedValue(LICENCE_GRACE);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    // Non-blocking, exactly like `active` — that half the case above covers.
    expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();
    expect(screen.queryByTestId('boot-status-badges')).not.toBeInTheDocument();
    // This half is only true of `grace`: the verdict is reported, not swallowed.
    await waitFor(() => {
      expect(screen.getByText('License is in grace period.')).toBeInTheDocument();
    });
  });

});

// ── Session-token failure: the DURABLE surface ───────────────────────────────
//
// A rejected create_session raises one toast and then goes quiet: the toast
// expires, sessionToken stays null, and every token-taking command downstream
// fails or no-ops with nothing on screen to say why. `sessionError` is the
// context field that outlives the toast (WorkspaceContext.tsx:87) and
// `retrySessionToken` the action that re-plays the attempt (:93). These cases
// pin that AppShell renders them — inside the ONE `bootBadges` element, so all
// twelve of its post-login render sites, the !activeWorkspace picker branch
// included, inherit the banner from a single insertion.
//
// The copy is asserted as the RESOLVED en text of the EXISTING
// `workspace-session-token-error` key (shared.ftl:351) and of
// `error-state-retry` (shared.ftl:35) — `withFluent` auto-prepends shared.ftl,
// so a key missing from the loaded bundle fails here rather than passing on a
// raw string. No new Fluent key is introduced by this feature.
//
// Case (c) is the load-bearing guard: the global stub at test-setup.ts:148-163
// — and every other mock of this context across the suite — has NO sessionError
// key at all, so the read must tolerate undefined. A non-optional read would
// break 140 call sites in 119 files that have nothing to do with this change.

describe('AppShell — durable session-token failure banner', () => {
  /** Resolved en-US copy of `workspace-session-token-error` (shared.ftl:351). */
  const SESSION_ERROR_TITLE = 'Could not start the session for this workspace. Check the details and try again.';

  beforeEach(() => {
    vi.stubEnv('DEV', false);
    clearPages();
    window.location.hash = '';
    authSession(true);
    mockGetLicenseStatus.mockResolvedValue(LICENCE_ACTIVE);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    vi.clearAllMocks();
  });

  it('sessionError set → role=alert carries the localized copy and Retry re-runs the attempt', async () => {
    const retrySessionToken = vi.fn();
    mockWorkspace.mockReturnValue({
      activeWorkspace: null,
      setActiveWorkspace: vi.fn(),
      availableWorkspaces: [],
      workspaceScreens: [],
      loading: false,
      sessionError: 'create_session rejected: clock rollback',
      retrySessionToken,
    });

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });
    const alert = screen.getByRole('alert');
    // Title = the key resolved from the loaded bundle; message = the durable
    // reason that outlived the one-shot toast.
    expect(within(alert).getByText(SESSION_ERROR_TITLE)).toBeInTheDocument();
    expect(within(alert).getByText('create_session rejected: clock rollback')).toBeInTheDocument();

    fireEvent.click(within(alert).getByRole('button', { name: 'Retry' }));
    expect(retrySessionToken).toHaveBeenCalledTimes(1);
    // Durable, not one-shot: nothing here clears sessionError, so the banner
    // is still up after the retry is requested.
    expect(screen.getByRole('alert')).toBeInTheDocument();
  });

  it('sessionError null → no banner', async () => {
    mockWorkspace.mockReturnValue({
      activeWorkspace: null,
      setActiveWorkspace: vi.fn(),
      availableWorkspaces: [],
      workspaceScreens: [],
      loading: false,
      sessionError: null,
      retrySessionToken: vi.fn(),
    });

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.queryByText(SESSION_ERROR_TITLE)).not.toBeInTheDocument();
  });

  it('sessionError ABSENT (the global-stub shape) → no banner and no crash', async () => {
    // Exactly the keys test-setup.ts:148-163 hands every test that does not
    // override the context: neither sessionError nor retrySessionToken.
    workspaceHome();

    await boot();

    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});

// ── An actionable verdict must be actionable ───────────────────────────────
//
// The inactive badge carries the backend's sentence (crates/kasirmu-bridge/src/
// license.rs, release-only arm): "No license found. Please activate." — a plain
// instruction the shell offered no way to follow. Settings cannot activate
// either, because activation needs the merchant ACCOUNT and this terminal is
// the thing being activated against. So the badge opens the web dashboard.
//
// WHAT IS PINNED HERE, and why each part is load-bearing:
//   (a) the badge still renders the backend's sentence — the fix must ADD the
//       verb, not replace the reason;
//   (b) it is a <span role=button>, so the row keeps the badge shape the boot
//       gate's other assertions read. That means neither the role nor the tab
//       stop nor the key handling comes for free, so all three are asserted;
//   (c) the 'unknown' verdict is NOT given the handler: the licence was never
//       asked, so there is nothing to activate and a dashboard would only be
//       able to say it does not know either.
describe('AppShell boot badge — the licence verdict is a control', () => {
  beforeEach(() => {
    vi.stubEnv('DEV', false);
    clearPages();
    window.location.hash = '';
    activationOpened.locales = [];
    authSession(false);
  });

  afterEach(() => {
    vi.unstubAllEnvs();
    vi.clearAllMocks();
  });

  /** Boot to the login screen with an EXPIRED licence (the inactive verdict). */
  async function bootInactive() {
    workspaceHome();
    mockGetLicenseStatus.mockResolvedValue(LICENCE_EXPIRED);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);
    await boot();
    await waitFor(() => { expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument(); });
  }

  it('adds the verb to the backend sentence instead of replacing it', async () => {
    await bootInactive();
    const badge = screen.getByTestId('boot-badge-license-inactive');
    // The reason (backend) and the action (FTL) both have to survive: dropping
    // the sentence loses why the terminal is locked, dropping the verb puts the
    // reader back where they started.
    expect(badge).toHaveTextContent('License expired');
    expect(badge).toHaveTextContent('Activate in the web dashboard');
  });

  it('carries the role, tab stop and accessible name a control needs', async () => {
    await bootInactive();
    const badge = screen.getByTestId('boot-badge-license-inactive');
    expect(badge).toHaveAttribute('role', 'button');
    expect(badge).toHaveAttribute('tabindex', '0');
    // The visible text already says what it does; the title names the outcome
    // ("in your browser") for a pointer user who never reads the boot row.
    expect(badge).toHaveAttribute(
      'title',
      'Open the web dashboard in your browser to activate this terminal\'s licence',
    );
  });

  it('a click opens the dashboard through the shared helper', async () => {
    await bootInactive();
    fireEvent.click(screen.getByTestId('boot-badge-license-inactive'));
    // No LocaleProvider is mounted by renderWithProviders, so the CONTEXT
    // DEFAULT is what reaches the helper — and that default is the product
    // default, Indonesian ('id'), not a hardcoded English fallback. Asserting
    // 'en' here would pin a lie about which language the dashboard opens in.
    expect(activationOpened.locales).toEqual(['id']);
  });

  it('Enter and Space both open it, because a role=button span gets neither for free', async () => {
    await bootInactive();
    const badge = screen.getByTestId('boot-badge-license-inactive');
    fireEvent.keyDown(badge, { key: 'Enter' });
    fireEvent.keyDown(badge, { key: ' ' });
    expect(activationOpened.locales).toEqual(['id', 'id']);
  });

  it('leaves the unknown verdict inert — there is nothing to activate', async () => {
    workspaceHome();
    mockGetLicenseStatus.mockImplementation(THROWS);
    mockGetFirstRunState.mockResolvedValue(SETUP_DONE);
    mockHasUsers.mockResolvedValue(USERS_PRESENT);
    await boot();
    await waitFor(() => { expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument(); });

    const badge = screen.getByTestId('boot-badge-license-unknown');
    expect(badge).not.toHaveAttribute('role', 'button');
    fireEvent.click(badge);
    expect(activationOpened.locales).toEqual([]);
  });


});

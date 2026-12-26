// ── TabletAppShell routing tests (TAB-06) ─────────────────────────
//
// The tablet shell decides what renders based on four inputs:
//   setup status (getSetupStatus), auth session, active workspace,
//   and page-registry role gating. Each branch is exercised below:
//   loading → login → setup wizard → workspace picker → fullscreen
//   POS/KDS workspaces → sidebar workspaces → permission-denied.
//
// Mirrors the AppShell.test.tsx mocking conventions (dynamic auth +
// workspace mocks, lazy screen stubs, real page-registry seeded in
// beforeEach).

import { describe, expect, it, vi, beforeEach, afterEach, type Mock } from 'vitest';
import { screen, waitFor, fireEvent } from '@testing-library/react';
import { act } from 'react';
import { renderWithProviders, rerenderWithProviders } from '@/__tests__/test-utils/render';
import TabletAppShell from '@/app/tablet/TabletAppShell';
import type { AuthContextValue } from '@/contexts/AuthContext';
import { registerPage, clearPages } from '@/registries/page-registry';
import { getFirstRunState, type FirstRunState } from '@/api/settings';
import { getActiveRoute, setActiveRoute } from '@/utils/activeRoute';
import { bootRetryConfig } from '@/utils/boot-retry';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── Mock lazy screens (TabletAppShell lazy-imports these) ────────

vi.mock('@/features/auth/LicenseActivationScreen', () => ({
  default: ({ onActivated, initialError }: { onActivated: () => void; initialError?: string | null }) => (
    <div data-testid="license-activation-screen">
      <span>License Activation</span>
      {initialError && <span data-testid="initial-error">{initialError}</span>}
      <button type="button" onClick={onActivated}>Activate</button>
    </div>
  ),
}));

vi.mock('@/features/setup/ProvisioningFlow', () => ({
  // The callback is exposed as a button so the shell's post-provisioning transition is
  // assertable; the wizard's own steps belong to ProvisioningFlow.test.tsx.
  default: ({ onProvisioned }: { onProvisioned?: () => void } = {}) => (
    <div data-testid="provisioning-flow">
      Provisioning Flow
      {onProvisioned && <button type="button" onClick={onProvisioned}>provisioned</button>}
    </div>
  ),
}));

vi.mock('@/features/auth/RevokedScreen', () => ({
  default: () => <div data-testid="revoked-screen">Account suspended</div>,
}));

vi.mock('@/features/auth/StaffLoginScreen', () => ({
  default: () => <div data-testid="staff-login-screen">Login</div>,
}));

vi.mock('@/features/auth/CreatePinScreen', () => ({
  default: ({ onCreated }: { onCreated: () => void }) => (
    <div data-testid="create-pin-screen">
      <button type="button" onClick={onCreated}>created</button>
    </div>
  ),
}));

// Session lock stub — the shell lazy-loads the real screen only while locked.
// The stub exposes an unlock affordance so the round trip is assertable; the
// PIN keypad itself is SessionLockScreen.test.tsx's contract, not the shell's.
vi.mock('@/features/auth/SessionLockScreen', () => ({
  default: ({ onUnlock }: { onUnlock: () => void }) => (
    <div data-testid="session-lock-screen">
      <button type="button" onClick={onUnlock}>unlock</button>
    </div>
  ),
}));

vi.mock('@/features/workspaces/WorkspaceHome', () => ({
  default: () => <div data-testid="workspace-home">Workspace Home</div>,
}));

vi.mock('@/features/retail/RetailPosScreen', () => ({
  default: () => <div data-testid="retail-pos-screen">Retail POS</div>,
}));

vi.mock('@/features/sales/PosScreen', () => ({
  default: ({ onNavigate }: { onNavigate?: (route: string) => void }) => (
    <div data-testid="pos-screen">
      <span>POS</span>
      <button type="button" onClick={() => onNavigate?.('kds')}>Go KDS</button>
    </div>
  ),
}));

vi.mock('@/features/kds/KdsScreen', () => ({
  default: ({ onBack }: { onBack?: () => void } = {}) => (
    <div data-testid="kds-screen">
      KDS
      {onBack && <button onClick={onBack}>Back</button>}
    </div>
  ),
}));

// Workspace settings stub. TabletAppShell lazy-loads the real modal and only
// on F10. The stub reports the card type it was handed so the type_key →
// WorkspaceType mapping is assertable, and it declares aria-modal like the real
// one does (WorkspaceSettingsModal.tsx:169) — that matters, because the shell's
// handler is guarded by isAnyAriaModalOpen(), so an open modal suppresses the
// shortcut. A stub without aria-modal would make a second F10 look like a
// toggle when production cannot do that.
// The stub also exposes the modal's own close affordance: the shell's job is to
// wire onClose back to its own state, and without a control inside the modal
// that wiring is unpinnable (the real modal closes from its own header).
vi.mock('@/features/settings/WorkspaceSettingsModal', () => ({
  default: (props: { open: boolean; workspaceType?: string; onClose?: () => void }) =>
    props.open
      ? (
        <div data-testid="ws-settings-modal" aria-modal="true">
          {props.workspaceType}
          {props.onClose && (
            <button type="button" onClick={props.onClose}>close settings</button>
          )}
        </div>
      )
      : null,
}));

// Memo banner surface stub: pins WHERE the banner mounts (the shell's job),
// not memo content — MemoBanner.test.tsx owns that. Records the kds prop so
// the doubled-cadence variant is assertable per surface.
const memoBannerKds: boolean[] = [];

vi.mock('@/features/memo/MemoBanner', () => ({
  default: (props: { kds?: boolean }) => {
    memoBannerKds.push(Boolean(props.kds));
    return <div data-testid="memo-banner-mount" />;
  },
}));

// ── Mock orientation lock (side effect only, no UI impact) ───────

// Portrait cases (ADR-0001 Slice 1's rotation prompt) need the measured
// orientation to flip per test, so the factory reads a hoisted box instead of
// a literal. The default stays landscape: every pre-existing case was written
// against the 1024x1366 landscape stub and must not move.
const orientationState = vi.hoisted(() => ({ landscape: true }));

vi.mock('@/hooks/useOrientation', () => ({
  useOrientation: () => ({
    orientation: { isLandscape: orientationState.landscape, angle: 90, viewportWidth: 1024, viewportHeight: 1366 },
    locking: false,
    supported: false,
    lock: vi.fn(),
    unlock: vi.fn(),
  }),
}));

// ── Mock useFeatures ────────────────────────────────────────────

vi.mock('@/hooks/useFeatures', () => ({
  useFeatures: vi.fn(() => ({
    enabled: new Set<string>(),
    loading: false,
    isEnabled: () => true,
    loaded: true,
    filterRoutes: (routes: string[]) => routes,
    error: null,
  })),
}));

vi.mock('@/api/license', () => ({
  getLicenseStatus: vi.fn(() => Promise.resolve({
    isActive: true,
    status: 'valid' as const,
    tier: 'free',
    payload: null,
    message: null,
  })),
  activateLicense: vi.fn(),
}));

import { getLicenseStatus } from '@/api/license';

vi.mock('@/api/settings', () => ({
  getFirstRunState: vi.fn(() => Promise.resolve({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null })),
  provisionDevice: vi.fn(),
}));

// The boot gate resolves the terminal id before reading the first-run state
// (ADR #56 §2.1: the state is keyed per terminal), so the device id must answer
// or the gate never settles and every case renders the splash.
vi.mock('@/api/system', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  getDeviceId: vi.fn(() => Promise.resolve('dev-1')),
}));

// Extend the real module rather than replace it: StaffLoginScreen imports
// `checkUsername` from the same path, and a bare `{ hasUsers }` mock would
// hand it undefined. Only `hasUsers` — the read the shell boot gate makes —
// is overridden; the default `true` keeps every pre-existing test (users
// exist → login screen) exactly where it was.
vi.mock('@/api/staff', async (importOriginal) => ({
  ...(await importOriginal<Record<string, unknown>>()),
  hasUsers: vi.fn(() => Promise.resolve({ has_users: true })),
}));

import { hasUsers } from '@/api/staff';

// ── Mock auth context (dynamic per test) ───────────────────────

const mockAuthSession: Mock<() => AuthContextValue> = vi.fn(() => ({
  session: {
    user_id: 'user-1',
    role_name: 'owner',
    role_id: 'role-1',
    display_name: 'Test Owner',
    permissions: ['*'],
  },
  loading: false,
  error: null,
  login: vi.fn(),
  logout: vi.fn(),
  clearError: vi.fn(),
  swapSession: vi.fn(),
  pickerTicket: null,
  isManager: true,
  isOwner: true,
  // Mirrors AuthContext.hasPermission: the grant list decides when present.
  hasPermission: (_perm: string, fallback: boolean) => fallback,
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => mockAuthSession(),
}));

let mockSubscriptionState = 'active';

vi.mock('@/contexts/SubscriptionContext', async (importOriginal) => {
  const actual = await importOriginal<Record<string, unknown>>();
  return {
    ...actual,
    useSubscription: () => ({
      caps: null,
      state: mockSubscriptionState,
      loading: false,
      refresh: vi.fn(),
    }),
  };
});

// ── Mock workspace context (dynamic per test) ──────────────────

const mockWorkspace = vi.fn();

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => mockWorkspace(),
}));

// ── Helpers ────────────────────────────────────────────────────

function mockWorkspaceValue(overrides: Record<string, unknown> = {}) {
  mockWorkspace.mockReturnValue({
    activeWorkspace: null,
    workspaceScreens: [],
    loading: false,
    error: null,
    ...overrides,
  });
}

function mockOwnerSession() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-1',
      role_name: 'owner',
      role_id: 'role-1',
      display_name: 'Test Owner',
      permissions: ['*'],
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    swapSession: vi.fn(),
  pickerTicket: null,
    isManager: true,
    isOwner: true,
    // Mirrors AuthContext.hasPermission: the grant list decides when present.
    hasPermission: (_perm: string, fallback: boolean) => fallback,
  });
}

function mockCashierSession() {
  mockAuthSession.mockReturnValue({
    session: {
      user_id: 'user-2',
      role_name: 'cashier',
      role_id: 'role-cashier',
      display_name: 'Cashier',
      permissions: [],
    },
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    swapSession: vi.fn(),
  pickerTicket: null,
    isManager: false,
    isOwner: false,
    // Mirrors AuthContext.hasPermission: the grant list decides when present.
    hasPermission: (_perm: string, fallback: boolean) => fallback,
  });
}

function mockNoSession() {
  mockAuthSession.mockReturnValue({
    session: null,
    loading: false,
    error: null,
    login: vi.fn(),
    logout: vi.fn(),
    clearError: vi.fn(),
    swapSession: vi.fn(),
  pickerTicket: null,
    isManager: false,
    isOwner: false,
    // Mirrors AuthContext.hasPermission: the grant list decides when present.
    hasPermission: (_perm: string, fallback: boolean) => fallback,
  });
}

// ── Tests ───────────────────────────────────────────────────────

describe('TabletAppShell — routing', () => {
  beforeEach(() => {
    vi.mocked(getLicenseStatus).mockReset();
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: true,
      status: 'valid',
      tier: 'free',
      payload: null,
      message: null,
    });
    vi.mocked(getFirstRunState).mockReset();
    vi.mocked(getFirstRunState).mockResolvedValue({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null });
    vi.mocked(hasUsers).mockReset();
    vi.mocked(hasUsers).mockResolvedValue({ has_users: true });
    mockSubscriptionState = 'active';
    // Shrink the lost-response retry window so the recovery test below
    // exercises real timeouts without waiting seconds per attempt.
    bootRetryConfig.timeoutMs = 25;
    mockOwnerSession();
    mockWorkspaceValue();
    clearPages();
    // Default 'pos' page so the sidebar workspace branch has a
    // registered component to render.
    registerPage({ route: 'pos', component: () => null, label: 'POS Terminal' });
  });

  // ── Loading bootstrap ────────────────────────────────────────

  describe('setup bootstrap', () => {
    it('renders a loading state while getSetupStatus is in flight', async () => {
      // Keep the full retry window: this pin resolves the deferred promise
      // after render, and that resolution must win the attempt-1 race (a
      // shrunken window would let the timeout exhaust into the wizard branch
      // and make this test flaky).
      bootRetryConfig.timeoutMs = 5000;
      let resolveStatus!: (v: FirstRunState) => void;
      vi.mocked(getFirstRunState).mockReturnValue(
        new Promise((resolve) => { resolveStatus = resolve; }),
      );

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      expect(screen.getByText(/Loading/i)).toBeInTheDocument();

      // Resolve the pending setup-status promise; the shell transitions
      // from loading to the workspace picker.
      await act(async () => {
        resolveStatus({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null });
      });
      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });
    });

    it('renders the license activation screen on fresh unactivated install', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: false,
        status: 'missing',
        tier: null,
        payload: null,
        message: 'No license installed',
      });
      vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' as const });
      vi.mocked(hasUsers).mockResolvedValue({ has_users: false });
      mockNoSession();

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('provisioning-flow')).not.toBeInTheDocument();

      // Activating transitions to the provisioning flow
      fireEvent.click(screen.getByRole('button', { name: 'Activate' }));
      await waitFor(() => {
        expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
      });
    });

    it('bypasses license activation when device is already provisioned even if license is inactive', async () => {
      vi.mocked(getLicenseStatus).mockResolvedValue({
        isActive: false,
        status: 'expired',
        tier: null,
        payload: null,
        message: 'License expired',
      });
      vi.mocked(getFirstRunState).mockResolvedValue({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null });
      vi.mocked(hasUsers).mockResolvedValue({ has_users: true });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('license-activation-screen')).not.toBeInTheDocument();
    });

    it('renders the setup wizard when setup is incomplete', async () => {
      vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' as const });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
      });
    });

    it('falls back to the setup wizard when getSetupStatus rejects', async () => {
      vi.mocked(getFirstRunState).mockRejectedValue(new Error('boom'));

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
      });
    });

    it('prefers the setup wizard over login on a fresh install (no session)', async () => {
      // The combination the suite never covered, and the one a fresh device
      // actually boots into: setup incomplete AND no session. `!session` used
      // to be tested first, so an unconfigured terminal landed on
      // StaffLoginScreen — asking staff to authenticate against a terminal
      // nobody had set up.
      vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' as const });
      mockNoSession();

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('staff-login-screen')).not.toBeInTheDocument();
    });

    it('still prefers the setup wizard over login when getSetupStatus rejects', async () => {
      // The last cell of the boot cross-product, and the one the reorder
      // changed: a FAILED setup read (the catch pins the flag to `false`)
      // combined with no session. Before the reorder `!session` won and this
      // landed on login; now it reaches the wizard, which is the only route
      // forward on a device whose setup state is unknown. Pinned so that
      // flipping it back is a deliberate decision, not a silent cleanup.
      vi.mocked(getFirstRunState).mockRejectedValue(new Error('boom'));
      mockNoSession();

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('staff-login-screen')).not.toBeInTheDocument();
    });
  });

  // ── Auth gating ───────────────────────────────────────────────

  describe('auth gating', () => {
    it('renders the login screen when there is no session', async () => {
      mockNoSession();

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
      });
    });

    it('renders owner bootstrap when there is no session and no users', async () => {
      // The first-run dead end, pinned: setup completed but zero staff
      // accounts. Before the has_users gate this landed on StaffLoginScreen,
      // which can never succeed (no user exists) and had no route to
      // bootstrap_owner — the terminal was unrecoverable without adb.
      mockNoSession();
      vi.mocked(hasUsers).mockResolvedValue({ has_users: false });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('create-pin-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('staff-login-screen')).not.toBeInTheDocument();
    });

    it('recovers when a boot read is answered into the void (lost IPC response)', async () => {
      // The measured fresh-install failure mode on Android: the shell's boot
      // invokes fire while the backend is still applying migrations; the Rust
      // side resolves but the response never reaches the WebView, and the
      // pending promise neither resolves nor rejects — the shell hung on the
      // splash forever. The gate must re-issue the read and recover.
      vi.mocked(getFirstRunState)
        .mockImplementationOnce(() => new Promise(() => {})) // first call: never settles
        .mockResolvedValue({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null });
      mockNoSession();

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      // The shell must end on the login screen — not stranded on the splash.
      await waitFor(
        () => {
          expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
        },
        { timeout: 4000 },
      );
      // And it must have got there by re-issuing the swallowed read.
      expect(vi.mocked(getFirstRunState).mock.calls.length).toBeGreaterThanOrEqual(2);
    });

    it('falls through to login when the has_users read fails (unknown is not "no users")', async () => {
      // `false` is the value that opens CreatePinScreen, so a REJECTED read
      // must leave the gate's answer at unknown (null) — mirroring AppShell's
      // has_users discipline — and render the login screen, not bootstrap.
      mockNoSession();
      vi.mocked(hasUsers).mockRejectedValue(new Error('boom'));

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
    });

    it('replaces owner bootstrap with login after onCreated fires', async () => {
      // bootstrap_owner auto-logs-in via swapSession; the shell only has to
      // flip hasAnyUsers back to true. With a session still absent (the mock
      // does not model auto-login), the next render must be the login screen
      // — never a second bootstrap pass over a store that now has an owner.
      mockNoSession();
      vi.mocked(hasUsers).mockResolvedValue({ has_users: false });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('create-pin-screen')).toBeInTheDocument();
      });
      fireEvent.click(screen.getByRole('button', { name: /created/i }));
      await waitFor(() => {
        expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
    });
  });

  // ── Workspace picker ──────────────────────────────────────────

  describe('workspace picker', () => {
    it('renders WorkspaceHome when no workspace is active', async () => {
      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });
    });
  });

  // ── Fullscreen workspaces ─────────────────────────────────────

  describe('fullscreen workspaces', () => {
    it('renders RetailPosScreen for store-pos', async () => {
      mockWorkspaceValue({ activeWorkspace: 'store-pos' });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('retail-pos-screen')).toBeInTheDocument();
      });
    });

    it('renders PosScreen for restaurant-pos', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });
    });

    it('renders KdsScreen when restaurant-pos navigates to kds and returns to pos on back', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });

      fireEvent.click(screen.getByRole('button', { name: /go kds/i }));

      await waitFor(() => {
        expect(screen.getByTestId('kds-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('pos-screen')).not.toBeInTheDocument();

      fireEvent.click(screen.getByRole('button', { name: /back/i }));

      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('kds-screen')).not.toBeInTheDocument();
    });

    it('renders KdsScreen for the kds workspace', async () => {
      mockWorkspaceValue({ activeWorkspace: 'kds' });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('kds-screen')).toBeInTheDocument();
      });
    });
  });

  // ── Session lock (the `app:lock` contract shared with the desktop shell) ──
  //
  // The restaurant sidebar's "Lock Terminal" item and DevToolbar both fire
  // `app:lock`; the shell is the only place that owns the lock screen. Without
  // this listener the tablet button would lock nothing.

  describe('session lock', () => {
    it('swaps the restaurant-pos screen for the lock screen on app:lock, and back on unlock', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });

      await act(async () => {
        window.dispatchEvent(new CustomEvent('app:lock'));
      });
      // Lazy-loaded screen: findBy gives the Suspense boundary a tick.
      expect(await screen.findByTestId('session-lock-screen')).toBeInTheDocument();
      // A locked terminal renders nothing else — not the workspace, and not
      // the memo banner (same ruling as the desktop shell at AppShell.tsx).
      expect(screen.queryByTestId('pos-screen')).not.toBeInTheDocument();
      expect(screen.queryByTestId('memo-banner-mount')).not.toBeInTheDocument();

      await act(async () => {
        screen.getByRole('button', { name: 'unlock' }).click();
      });
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('session-lock-screen')).not.toBeInTheDocument();
    });

    it('ignores app:lock with no session, rather than rendering a lock screen nobody can leave', async () => {
      mockNoSession();
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
      });

      await act(async () => {
        window.dispatchEvent(new CustomEvent('app:lock'));
      });
      expect(screen.queryByTestId('session-lock-screen')).not.toBeInTheDocument();
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
  });

  // ── Hash routing (fullscreen pages via the page registry) ──────────
  //
  // Deep links and in-page navigation set window.location.hash directly rather
  // than calling handleNavigate — the hash producer lives in another component
  // and has no access to the shell. The desktop shell has listened for
  // hashchange since AppShell.tsx:350; the tablet shell had no listener, so on
  // a tablet a deep link changed the URL and rendered nothing. These pin three
  // halves: the live change, the mount-time deep link, and the cleared-hash
  // exit.

  describe('hash routing', () => {
    beforeEach(() => {
      clearPages();
      registerPage({ route: 'pos', component: () => null, label: 'POS Terminal' });
      registerPage({
        route: 'fullpage-stub',
        component: () => <div data-testid="fullpage-stub">Fullscreen Page</div>,
        label: 'Fullscreen Stub',
        fullscreen: true,
      });
      window.location.hash = '';
    });

    afterEach(() => {
      window.location.hash = '';
    });

    it('renders the fullscreen page when the hash changes to it', async () => {
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });

      await act(async () => {
        window.location.hash = '#/fullpage-stub';
        window.dispatchEvent(new HashChangeEvent('hashchange'));
      });

      expect(await screen.findByTestId('fullpage-stub')).toBeInTheDocument();
      // Fullscreen: no tab bar around it.
      expect(screen.queryByTestId('memo-banner-mount')).toBeInTheDocument();
    });

    it('reads a deep-linked hash on mount, not only on change', async () => {
      window.location.hash = '#/fullpage-stub';
      try {
        await renderWithProviders(<TabletAppShell />, sharedFtl);
        expect(await screen.findByTestId('fullpage-stub')).toBeInTheDocument();
      } finally {
        window.location.hash = '';
      }
    });

    // The tablet copy of syncFromHash used to `return` on an empty hash, so the
    // sequence below — enter a fullscreen page, then clear the hash — left the
    // merchant stranded there with no way back. AppShell's copy has handled a
    // cleared hash since the hash router was added; this pins the tablet to the
    // same contract.
    it('returns to the shell when the hash is cleared from a fullscreen page', async () => {
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });

      await act(async () => {
        window.location.hash = '#/fullpage-stub';
        window.dispatchEvent(new HashChangeEvent('hashchange'));
      });
      expect(await screen.findByTestId('fullpage-stub')).toBeInTheDocument();

      await act(async () => {
        window.location.hash = '';
        window.dispatchEvent(new HashChangeEvent('hashchange'));
      });

      expect(screen.queryByTestId('fullpage-stub')).not.toBeInTheDocument();
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });

    it('ignores an unregistered hash instead of blanking the screen', async () => {
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });

      await act(async () => {
        window.location.hash = '#/no-such-page';
        window.dispatchEvent(new HashChangeEvent('hashchange'));
      });

      // A typo in a deep link must not unmount the app; the current route
      // stands. Without the getPage() guard this would set currentRoute to a
      // route with no registration, and the shell would render null.
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });
  });

  // ── Sidebar workspaces ────────────────────────────────────────

  describe('sidebar workspaces', () => {
    it('renders TabletAppLayout with the registered page for admin', async () => {
      clearPages();
      // `admin` opens the `settings` route (see WORKSPACE_ROUTE in
      // TabletAppShell.tsx). This used to register `pos` and pass anyway,
      // because the hash effect's empty-hash fallback forced 'pos' no matter
      // which workspace was active — the very defect fixed 2026-10-04. The
      // page is registered under the route the workspace truly opens so the
      // assertion tracks the workspace, not the accident.
      registerPage({
        route: 'settings',
        component: () => <div data-testid="page-content">Page Content</div>,
        label: 'Settings',
      });
      mockWorkspaceValue({ activeWorkspace: 'admin', workspaceScreens: ['settings'] });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.getByTestId('page-content')).toBeInTheDocument();
      });
      // The sidebar branch renders the tab bar shell (no nav items are
      // registered in this test, so zero tabs is fine).
      expect(document.querySelector('.tablet-shell .tablet-tab-bar')).not.toBeNull();
    });
  });

  // ── Permission gating ─────────────────────────────────────────

  describe('permission gating', () => {
    it('renders PermissionDenied when the current page requires a higher role', async () => {
      clearPages();
      // Route must be the one `admin` opens, or the gate under test never
      // renders at all: with the workspace routed correctly (2026-10-04), an
      // unregistered 'settings' page yields no registration and therefore no
      // PermissionDenied — the test would pass vacuously.
      registerPage({
        route: 'settings',
        component: () => <div data-testid="page-content">Page Content</div>,
        label: 'Settings',
        requiredRole: 'owner',
      });
      mockCashierSession();
      mockWorkspaceValue({ activeWorkspace: 'admin' });

      await renderWithProviders(<TabletAppShell />, sharedFtl);

      await waitFor(() => {
        expect(screen.queryByTestId('page-content')).not.toBeInTheDocument();
      });
      // PermissionDenied falls back to its hardcoded English copy when the
      // FTL keys are absent (shared.ftl only in this test).
      expect(screen.getByText('Access Denied')).toBeInTheDocument();
    });
  });

  // ── Memo banner surface (owner ruling 2026-09-08) ──────────
  //
  // Same ruling as the desktop shell: app-wide on authenticated
  // surfaces, hidden on the login screen (and on the session lock screen —
  // see the `session lock` group above, which asserts the locked branch
  // renders the lock screen alone). The sidebar branch's mount lives in
  // TabletAppLayout and is pinned here too.

  describe('memo banner surface', () => {
    beforeEach(() => {
      memoBannerKds.length = 0;
    });

    it('mounts the banner on the workspace picker', async () => {
      // beforeEach leaves activeWorkspace null with an owner session.
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
      });
      expect(screen.getByTestId('memo-banner-mount')).toBeInTheDocument();
    });

    it('mounts the banner on the restaurant-pos workspace', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });
      expect(screen.getByTestId('memo-banner-mount')).toBeInTheDocument();
    });

    it('mounts the banner on the store-pos workspace', async () => {
      mockWorkspaceValue({ activeWorkspace: 'store-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('retail-pos-screen')).toBeInTheDocument();
      });
      expect(screen.getByTestId('memo-banner-mount')).toBeInTheDocument();
    });

    it('uses the doubled-cadence kds variant on the kds workspace', async () => {
      mockWorkspaceValue({ activeWorkspace: 'kds' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('kds-screen')).toBeInTheDocument();
      });
      expect(memoBannerKds.at(-1)).toBe(true);
    });

    it('mounts the banner inside the sidebar layout branch', async () => {
      mockWorkspaceValue({ activeWorkspace: 'admin', workspaceScreens: ['pos'] });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('memo-banner-mount')).toBeInTheDocument();
      });
    });

    it('keeps the banner off the login screen', async () => {
      mockNoSession();
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('memo-banner-mount')).not.toBeInTheDocument();
    });
  });

  // ── F10 workspace settings (parity with the desktop shell) ──────

  describe('F10 workspace settings modal', () => {
    function pressF10() {
      fireEvent.keyDown(document, { key: 'F10' });
    }

    it('opens the settings modal on F10 with the active workspace card', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });

      expect(screen.queryByTestId('ws-settings-modal')).not.toBeInTheDocument();

      pressF10();

      await waitFor(() => {
        expect(screen.getByTestId('ws-settings-modal')).toBeInTheDocument();
      });
      // The card is derived from the workspace type_key, not hardcoded — this
      // is the defect class PosScreen had before 3af8e2989.
      expect(screen.getByTestId('ws-settings-modal')).toHaveTextContent('restaurant-pos');
    });

    it('derives the card from the active workspace, so store-pos is not restaurant-pos', async () => {
      mockWorkspaceValue({ activeWorkspace: 'store-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('retail-pos-screen')).toBeInTheDocument();
      });

      pressF10();

      await waitFor(() => {
        expect(screen.getByTestId('ws-settings-modal')).toHaveTextContent('store-pos');
      });
    });

    it('leaves a second F10 to the open modal rather than toggling it shut', async () => {
      // Deliberate, and matching AppShell: once open, the modal's own
      // aria-modal makes isAnyAriaModalOpen() true, so the shell stands down.
      // Closing is the modal's job (its close button / focus trap).
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });

      pressF10();
      await waitFor(() => {
        expect(screen.getByTestId('ws-settings-modal')).toBeInTheDocument();
      });

      pressF10();

      expect(screen.getByTestId('ws-settings-modal')).toBeInTheDocument();
    });

    it('renders no modal for a workspace that has no settings card (admin)', async () => {
      mockWorkspaceValue({ activeWorkspace: 'admin', workspaceScreens: ['pos'] });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('memo-banner-mount')).toBeInTheDocument();
      });

      pressF10();

      // admin is a reachable type_key with no WorkspaceType card. The shell
      // must render nothing rather than fall back to a wrong card.
      expect(screen.queryByTestId('ws-settings-modal')).not.toBeInTheDocument();
    });

    it('ignores F10 while an unrelated modal already owns the screen', async () => {
      mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
      });

      const blocker = document.createElement('div');
      blocker.setAttribute('aria-modal', 'true');
      document.body.appendChild(blocker);
      try {
        pressF10();
        expect(screen.queryByTestId('ws-settings-modal')).not.toBeInTheDocument();
      } finally {
        blocker.remove();
      }
    });
  });

  describe('ADR #58 §2.6 — Revoked tenant gate', () => {
    it('renders RevokedScreen when subscriptionState is revoked on a provisioned tablet', async () => {
      mockSubscriptionState = 'revoked';
      await renderWithProviders(<TabletAppShell />, sharedFtl);
      await waitFor(() => {
        expect(screen.getByTestId('revoked-screen')).toBeInTheDocument();
      });
      expect(screen.queryByTestId('staff-login-screen')).not.toBeInTheDocument();
      expect(screen.queryByTestId('pos-screen')).not.toBeInTheDocument();
    });
  });
});

// ── Round 47: the Android hardware back button ──────────────────────────────
//
// The shell installs window.__onAndroidBackPressed for the Android WebView, and the
// five arms are ordered by how much the user would lose if the wrong one won: an open
// dialog, then the settings sheet, then a deep link, then the workspace, then nothing.
// None of these ran in any suite before this block.


describe('TabletAppShell — Android hardware back', () => {
  // The sibling describe owns the shell's seeding; this block renders the same shell, so
  // it needs the same answered boot reads or the shell never leaves the splash.
  beforeEach(() => {
    vi.mocked(getLicenseStatus).mockReset();
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: true,
      status: 'valid',
      tier: 'free',
      payload: null,
      message: null,
    });
    vi.mocked(getFirstRunState).mockReset();
    vi.mocked(getFirstRunState).mockResolvedValue({ state: 'provisioned', location_id: 'loc-1', owner_user_id: 'user-1', mode: 'local', home_region: 'global', tenant_id: null });
    vi.mocked(hasUsers).mockReset();
    vi.mocked(hasUsers).mockResolvedValue({ has_users: true });
    mockSubscriptionState = 'active';
    bootRetryConfig.timeoutMs = 25;
    mockOwnerSession();
    mockWorkspaceValue();
    clearPages();
    registerPage({ route: 'pos', component: () => null, label: 'POS Terminal' });
  });

  type BackHost = { __onAndroidBackPressed?: () => boolean };

  const backPressed = () => {
    const fn = (window as unknown as BackHost).__onAndroidBackPressed;
    expect(fn, 'the shell never installed the hardware back handler').toBeTypeOf('function');
    return fn!();
  };

  afterEach(() => {
    delete (window as unknown as BackHost).__onAndroidBackPressed;
    window.location.hash = '';
  });

  it('reports false at the root so Android can show its own exit hint', async () => {
    // Returning true at the picker would swallow the press and the user would be stuck
    // with an app they cannot exit by the normal gesture. false hands the event back to
    // the platform, which is what draws the double-tap-to-exit toast.
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });

    expect(backPressed()).toBe(false);
  });

  it('clears a deep-link hash before it touches the workspace', async () => {
    // Step 3 of the handler. A hash route (#/settings/topology, #/pos/...) is the
    // shallowest thing on screen: back must undo the deep link and leave the workspace
    // exactly where it was, not eject the cashier to the picker.
    const setActiveWorkspace = vi.fn();
    mockWorkspaceValue({ activeWorkspace: 'restaurant-pos', workspaceScreens: ['pos'], setActiveWorkspace });
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
    });

    window.location.hash = '#/settings/topology';

    expect(backPressed()).toBe(true);
    expect(window.location.hash).toBe('');
    expect(
      setActiveWorkspace,
      'back from a deep link left the workspace; the hash arm must win before the workspace arm',
    ).not.toHaveBeenCalled();
  });

  it('returns an active workspace to the picker', async () => {
    const setActiveWorkspace = vi.fn();
    mockWorkspaceValue({ activeWorkspace: 'restaurant-pos', workspaceScreens: ['pos'], setActiveWorkspace });
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
    });

    expect(backPressed()).toBe(true);
    expect(setActiveWorkspace).toHaveBeenCalledWith(null);
  });

  it('dismisses whatever dialog is open with an Escape first', async () => {
    // A modal owns the screen: back must close the DIALOG, not the app underneath it.
    // The handler synthesises a keydown on document because every dialog in the repo
    // closes on Escape through its focus trap (the same contract Escape uses), so this
    // arm reuses that path instead of reaching into component state.
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    });

    const blocker = document.createElement('div');
    blocker.setAttribute('aria-modal', 'true');
    document.body.appendChild(blocker);
    const onEscape = vi.fn();
    document.addEventListener('keydown', onEscape);
    try {
      expect(backPressed()).toBe(true);
      expect(onEscape).toHaveBeenCalledTimes(1);
      expect(onEscape.mock.calls[0]?.[0]).toMatchObject({ key: 'Escape' });
      // Nothing deeper was touched: no workspace was cleared on the way past the dialog.
      expect(screen.getByTestId('workspace-home')).toBeInTheDocument();
    } finally {
      document.removeEventListener('keydown', onEscape);
      blocker.remove();
    }
  });

  it('reaches the settings sheet through Escape, so the shell flag arm is dead code', async () => {
    // MEASURED, not assumed: step 2 of the handler (setSettingsModalOpen(false)) cannot
    // run while the settings sheet is open. The real sheet renders aria-modal="true"
    // (WorkspaceSettingsModal.tsx:206) and installs a focus trap whose onEscape calls
    // exit.requestClose() (:135), so step 1 always wins and the Escape it dispatches is
    // the one that closes the sheet.
    //
    // The stub below deliberately declares aria-modal WITHOUT an Escape listener, which
    // is what makes the ordering visible: back still reports true (it took step 1) and
    // the sheet is still mounted afterwards, because a dialog that ignores Escape cannot
    // be closed by this handler either. Step 2 stays recorded as a ceiling.
    mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
    });

    fireEvent.keyDown(document, { key: 'F10' });
    await waitFor(() => {
      expect(screen.getByTestId('ws-settings-modal')).toBeInTheDocument();
    });

    expect(backPressed()).toBe(true);
    // The sheet carries aria-modal, so the Escape went to step 1 and no workspace was
    // cleared underneath it.
        expect(screen.getByTestId('ws-settings-modal')).toBeInTheDocument();
    expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
  });
  it('leaves the provisioning flow for the login screen once setup completes', async () => {
    // First-run journey on a fresh install: no licence, no data, no users. The shell boots
    // into activation, activation unlocks provisioning, and provisioning must hand back to
    // IDENTITY -- not to the create-owner-PIN screen and not back into the wizard. The owner
    // is created inside the provisioning transaction (ADR #56 2.2), so hasAnyUsers has to
    // flip with it; leaving it at its boot-time false is what once sent a merchant round the
    // loop to create the account they had just created.
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: false,
      status: 'missing',
      tier: null,
      payload: null,
      message: 'No license installed',
    });
    vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' as const });
    vi.mocked(hasUsers).mockResolvedValue({ has_users: false });
    mockNoSession();

    await renderWithProviders(<TabletAppShell />, sharedFtl);
    await waitFor(() => {
      expect(screen.getByTestId('license-activation-screen')).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Activate' }));
    await waitFor(() => {
      expect(screen.getByTestId('provisioning-flow')).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: 'provisioned' }));

    await waitFor(() => {
      expect(screen.getByTestId('staff-login-screen')).toBeInTheDocument();
    });
    // And it does NOT fall back into the wizard it just left.
    expect(screen.queryByTestId('provisioning-flow')).not.toBeInTheDocument();
    expect(screen.queryByTestId('create-pin-screen')).not.toBeInTheDocument();
  });
});

// ── Page layout, deep links and the shell's own guards (round 52) ─────
//
// Everything below was measured DARK on TabletAppShell.tsx (180/207 statements)
// before this block existed. Each case names the branch it lights and why that
// branch deserves a test rather than a stub: the layout wrapper is the only
// consumer of a page's declared `layout` (ADR-0001 Slice 1), the settings deep
// links are the only fallback the hash router has, and the licence message is
// the only text a merchant sees when the terminal will not boot.
//
// This describe carries its OWN beforeEach: the outer one belongs to a sibling
// block and its seeding does not reach here.

describe('TabletAppShell — page layout and shell guards', () => {
  beforeEach(() => {
    orientationState.landscape = true;
    window.location.hash = '';
    vi.mocked(getLicenseStatus).mockReset();
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: true,
      status: 'valid',
      tier: 'free',
      payload: null,
      message: null,
    });
    vi.mocked(getFirstRunState).mockReset();
    vi.mocked(getFirstRunState).mockResolvedValue({
      state: 'provisioned',
      location_id: 'loc-1',
      owner_user_id: 'user-1',
      mode: 'local',
      home_region: 'global',
      tenant_id: null,
    });
    vi.mocked(hasUsers).mockReset();
    vi.mocked(hasUsers).mockResolvedValue({ has_users: true });
    mockSubscriptionState = 'active';
    bootRetryConfig.timeoutMs = 25;
    mockOwnerSession();
    mockWorkspaceValue();
    clearPages();
    registerPage({ route: 'pos', component: () => null, label: 'POS Terminal' });
  });

  afterEach(() => {
    window.location.hash = '';
    orientationState.landscape = true;
  });

  it('prompts for landscape when a landscape-locked page is shown in portrait', async () => {
    orientationState.landscape = false;
    registerPage({
      route: 'rotate',
      component: () => <div data-testid="rotate-page">Rotate Page</div>,
      label: 'Rotate',
      layout: 'landscape-locked',
    });
    mockWorkspaceValue({ activeWorkspace: 'admin' });
    window.location.hash = '#/rotate';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    // The page stays mounted and usable; the prompt is an overlay only, which
    // is the portrait fallback the layout contract asks for (there is no lock
    // to request in an Android WebView).
    expect(await screen.findByTestId('rotate-page')).toBeInTheDocument();
    const prompt = document.querySelector('.page-rotate-prompt');
    expect(prompt).not.toBeNull();
    expect(prompt?.getAttribute('data-layout')).toBe('landscape-locked');
  });

  it('does not prompt for landscape when the viewport already is landscape', async () => {
    registerPage({
      route: 'rotate',
      component: () => <div data-testid="rotate-page">Rotate Page</div>,
      label: 'Rotate',
      layout: 'landscape-locked',
    });
    mockWorkspaceValue({ activeWorkspace: 'admin' });
    window.location.hash = '#/rotate';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('rotate-page')).toBeInTheDocument();
    expect(document.querySelector('.page-rotate-prompt')).toBeNull();
  });

  it('wraps a custom-layout page in the marker CSS keys off', async () => {
    registerPage({
      route: 'custom',
      component: () => <div data-testid="custom-page">Custom Page</div>,
      label: 'Custom',
      layout: 'custom',
    });
    mockWorkspaceValue({ activeWorkspace: 'admin' });
    window.location.hash = '#/custom';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('custom-page')).toBeInTheDocument();
    expect(document.querySelector('.page-layout-custom')?.getAttribute('data-layout')).toBe(
      'custom',
    );
  });

  it('routes a topology deep link to settings when no topology page is registered', async () => {
    registerPage({
      route: 'settings',
      component: () => <div data-testid="settings-page">Settings</div>,
      label: 'Settings',
    });
    mockWorkspaceValue({ activeWorkspace: 'admin' });
    window.location.hash = '#/settings/topology';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    // The nested route falls back one level: topology absent, settings the
    // parent. A hash the registry does not know must still land somewhere.
    expect(await screen.findByTestId('settings-page')).toBeInTheDocument();
  });

  it('routes any other settings deep link to the settings page', async () => {
    registerPage({
      route: 'settings',
      component: () => <div data-testid="settings-page">Settings</div>,
      label: 'Settings',
    });
    mockWorkspaceValue({ activeWorkspace: 'admin' });
    window.location.hash = '#/settings/general';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('settings-page')).toBeInTheDocument();
  });

  it('shows the activation screen with the licence reason when activation is required', async () => {
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: false,
      status: 'expired',
      tier: 'free',
      payload: null,
      message: 'Licence expired on 2026-12-01',
    });
    vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' });
    vi.mocked(hasUsers).mockResolvedValue({ has_users: false });
    mockNoSession();

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('license-activation-screen')).toBeInTheDocument();
    expect(screen.getByTestId('initial-error')).toHaveTextContent('Licence expired on 2026-12-01');
  });

  it('stays silent about the licence when the server only says it is missing', async () => {
    // status 'missing' means nothing was ever installed, which is the ordinary
    // first-boot answer: printing its message would greet every new merchant
    // with an error before they have done anything.
    vi.mocked(getLicenseStatus).mockResolvedValue({
      isActive: false,
      status: 'missing',
      tier: 'free',
      payload: null,
      message: 'No licence found',
    });
    vi.mocked(getFirstRunState).mockResolvedValue({ state: 'unprovisioned' });
    vi.mocked(hasUsers).mockResolvedValue({ has_users: false });
    mockNoSession();

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('license-activation-screen')).toBeInTheDocument();
    expect(screen.queryByTestId('initial-error')).toBeNull();
  });

  it('ignores a boot gate that answers after the shell unmounted', async () => {
    // The gate's cancelled flag: the read is issued at mount and can answer
    // long after the shell is gone (a slow backend on a fresh install). Without
    // the flag that is a state update on an unmounted tree.
    const box: { release: ((v: unknown) => void) | null } = { release: null };
    const held = new Promise((resolve) => {
      box.release = resolve;
    });
    vi.mocked(getLicenseStatus).mockImplementation(() => held as never);

    const view = await renderWithProviders(<TabletAppShell />, sharedFtl);
    view.unmount();
    await act(async () => {
      box.release?.({
        isActive: true,
        status: 'valid',
        tier: 'free',
        payload: null,
        message: null,
      });
    });

    expect(screen.queryByTestId('workspace-home')).toBeNull();
    expect(screen.queryByTestId('license-activation-screen')).toBeNull();
  });

  it('clears the hash and returns to POS when the workspace is released', async () => {
    mockWorkspaceValue({ activeWorkspace: 'store-pos' });
    const view = await renderWithProviders(<TabletAppShell />, sharedFtl);
    expect(await screen.findByTestId('retail-pos-screen')).toBeInTheDocument();

    window.location.hash = '#/pos';
    mockWorkspaceValue({ activeWorkspace: null });
    await act(async () => {
      rerenderWithProviders(view, <TabletAppShell />, sharedFtl);
    });

    // The rebind effect treats 'workspace gone' as 'back to the picker at the
    // default route', so a deep link must not survive it.
    expect(window.location.hash).toBe('');
  });

  it('denies a fullscreen page the session may not open', async () => {
    registerPage({
      route: 'locked',
      component: () => <div data-testid="locked-page">Locked</div>,
      label: 'Locked',
      fullscreen: true,
      requiredPermission: 'reports:read',
    });
    mockCashierSession();
    window.location.hash = '#/locked';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByText('Access Denied')).toBeInTheDocument();
    expect(screen.queryByTestId('locked-page')).toBeNull();
  });

  it('hands a fullscreen page back to POS after it signals provisioning', async () => {
    registerPage({
      route: 'setup-page',
      component: (({ onProvisioned }: { onProvisioned?: () => void }) => (
        <button type="button" onClick={onProvisioned}>
          finish setup
        </button>
      )) as never,
      label: 'Setup',
      fullscreen: true,
    });
    window.location.hash = '#/setup-page';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    fireEvent.click(await screen.findByText('finish setup'));

    // Route goes to POS and the setup hash is cleared, so a reload does not
    // drop the merchant back into the wizard they just finished.
    await waitFor(() => {
      expect(window.location.hash).toBe('');
    });
    expect(screen.queryByText('finish setup')).toBeNull();
  });

  it('renders KDS for a store-pos workspace on the kds route and backs out to POS', async () => {
    registerPage({ route: 'kds', component: () => null, label: 'KDS' });
    mockWorkspaceValue({ activeWorkspace: 'store-pos' });
    window.location.hash = '#/kds';

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    expect(await screen.findByTestId('kds-screen')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Back'));

    expect(await screen.findByTestId('retail-pos-screen')).toBeInTheDocument();
  });

  it('falls back to an accessible page when navigation is refused', async () => {
    registerPage({
      route: 'kds',
      component: () => <div data-testid="kds-page">KDS Page</div>,
      label: 'KDS',
      requiredPermission: 'kds:operate',
    });
    mockCashierSession();
    mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
    // Seed the published route so the fallback is observable: it must REPLACE
    // this value, not merely leave the previous one in place.
    setActiveRoute('kds');

    await renderWithProviders(<TabletAppShell />, sharedFtl);

    fireEvent.click(await screen.findByText('Go KDS'));

    await waitFor(() => {
      expect(getActiveRoute()).toBe('pos');
    });
    expect(screen.getByTestId('pos-screen')).toBeInTheDocument();
    expect(screen.queryByTestId('kds-page')).toBeNull();
  });

  it('closes the workspace settings modal through its own close control', async () => {
    mockWorkspaceValue({ activeWorkspace: 'restaurant-pos' });
    await renderWithProviders(<TabletAppShell />, sharedFtl);
    expect(await screen.findByTestId('pos-screen')).toBeInTheDocument();

    // F10 is the tablet's only keyboard route into workspace settings.
    fireEvent.keyDown(document, { key: 'F10' });
    expect(await screen.findByTestId('ws-settings-modal')).toBeInTheDocument();

    fireEvent.click(screen.getByText('close settings'));

    // The shell owns the open flag; the modal only asks to close.
    await waitFor(() => {
      expect(screen.queryByTestId('ws-settings-modal')).toBeNull();
    });
  });
});

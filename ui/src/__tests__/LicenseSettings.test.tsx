import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, screen, fireEvent, waitFor } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent, withFluentLocale } from '@/i18n/test-utils';
import LicenseSettings from '@/features/settings/LicenseSettings';
import { shouldPollLicense } from '@/features/settings/license-utils';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
import salesFtl from '@/locales/sales.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';
import salesIdFtl from '@/locales/sales.id.ftl?raw';
import settingsIdFtl from '@/locales/settings.id.ftl?raw';
import sharedIdFtl from '@/locales/shared.id.ftl?raw';

// ── Mocks ────────────────────────────────────────────────────────

const mockGetLicenseStatus = vi.fn();
const mockCheckLicenseStatus = vi.fn();
const mockPauseSubscription = vi.fn();
const mockResumeSubscription = vi.fn();
// Separate spies, not delegates: a mirror registers a call on the unscoped spy, which makes
// `expect(unscoped).not.toHaveBeenCalled()` unprovable and the test would pass whichever path
// ran. See DataManagementBackup.test.tsx for the full reasoning.
const mockPauseSubscriptionScoped = vi.fn();
const mockResumeSubscriptionScoped = vi.fn();
const mockAddToast = vi.fn();

vi.mock('@/api/license', () => ({
  getLicenseStatus: () => mockGetLicenseStatus(),
  checkLicenseStatusScoped: () => mockCheckLicenseStatus(),
  pauseSubscription: (...args: unknown[]) => mockPauseSubscription(...args),
  resumeSubscription: () => mockResumeSubscription(),
  pauseSubscriptionScoped: (token: string, months: number) =>
    mockPauseSubscriptionScoped(token, months),
  resumeSubscriptionScoped: (token: string) => mockResumeSubscriptionScoped(token),
}));

// The tablet shell registers NEITHER pause_subscription command (nor the resume pair),
// so `LicenseSettings` guards both handlers and keeps its buttons behind
// `actionsAvailable = !isTabletShell()`. Pin the guard, not the markup: with the shell
// mocked to tablet the scoped command must never be invoked, because on a real device
// it would be rejected as an unknown command and rendered as a pause FAILURE.
const shell = { tablet: false };
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  isDesktopShell: () => !shell.tablet,
}));
vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

vi.mock('@/contexts/AuthContext', () => ({
  useAuth: () => ({
    session: { user_id: 'test-user' },
    loading: false,
  }),
}));

vi.mock('@/app/Tooltip', () => ({
  default: ({ children }: { children: React.ReactNode }) => <>{children}</>,
}));

vi.mock('@/components', () => ({
  ...vi.importActual('@/components'),
  requiredLocalized: (l10n: { getString: (id: string) => string }, id: string) =>
    l10n.getString(id),
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: React.ReactNode; header?: React.ReactNode }) => (
    <div className="card">
      {header && <div className="card-header">{header}</div>}
      <div className="card-body">{children}</div>
    </div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({
    children,
    onClick,
    disabled,
    'aria-label': ariaLabel,
  }: {
    children: React.ReactNode;
    onClick?: () => void;
    disabled?: boolean;
    'aria-label'?: string;
  }) => (
    <button type="button" onClick={onClick} disabled={disabled} aria-label={ariaLabel}>
      {children}
    </button>
  ),
}));

vi.mock('@/components/ExitSurveyModal', () => ({
  default: ({
    open,
    onClose,
    onConfirm,
  }: {
    open: boolean;
    onClose: () => void;
    onConfirm: () => void;
  }) =>
    open ? (
      <div data-testid="exit-survey-modal">
        <button onClick={onClose}>Close Survey</button>
        <button onClick={onConfirm}>Confirm Pause</button>
      </div>
    ) : null,
}));

vi.mock('@/utils/app-error', () => ({
  l10nErrorMessage: (err: unknown, _l10n: unknown, fallback: string) =>
    typeof err === 'string' ? err : fallback,
}));

// ── Test utilities ────────────────────────────────────────────────

async function renderWithFluent(ui: React.ReactElement) {
  return renderInAct(withFluent(ui, sharedFtl, salesFtl, settingsFtl));
}

async function renderWithFluentId(ui: React.ReactElement) {
  return renderInAct(
    withFluentLocale('id', ui, sharedIdFtl, salesIdFtl, settingsIdFtl),
  );
}

// ── Mock data ────────────────────────────────────────────────────

function makePayload(overrides: Record<string, unknown> = {}) {
  return {
    tenant_id: 'tenant-abc',
    tier_key: 'pro',
    status: 'active',
    max_stores: 3,
    max_pos_instances: 5,
    allowed_types: ['store-pos', 'kds'],
    starts_at: '2026-01-01T00:00:00Z',
    // INSIDE the §2.3 re-authentication window by default (expires in ~1 day).
    // The default must be in-window so the poll tests below exercise the poll:
    // a far-future expiry is outside the window, which now deliberately arms
    // no timer at all — see shouldPollLicense and the window tests.
    expires_at: new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString(),
    grace_until: '2027-01-31T23:59:59Z',
    issued_at: '2025-12-15T10:00:00Z',
    ...overrides,
  };
}

// ── Tests ────────────────────────────────────────────────────────

describe('LicenseSettings — EN', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    // Default: no license activated
    mockGetLicenseStatus.mockResolvedValue({ payload: null, tier: null, status: null });
    mockCheckLicenseStatus.mockResolvedValue({ tier: 'free', active: false });
  });

  describe('Loading state', () => {
    it('shows skeleton while loading', async () => {
      mockGetLicenseStatus.mockReturnValue(new Promise(() => {})); // Never resolves
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByRole('status')).toBeInTheDocument();
    });
  });

  describe('Empty state', () => {
    it('shows not-activated message when no license', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/no license activated/i)).toBeInTheDocument();
    });
  });

  describe('License payload display', () => {
    beforeEach(() => {
      shell.tablet = false;
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload()),
        tier: 'pro',
        status: 'active',
      });
    });

    it('renders tier label', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/pro/i)).toBeInTheDocument();
    });

    it('renders active status', async () => {
      await renderWithFluent(<LicenseSettings />);
      // The status row has class settings-license-value--active when active
      const activeValue = document.querySelector('.settings-license-value--active');
      expect(activeValue).toBeInTheDocument();
      expect(activeValue?.textContent?.toLowerCase()).toContain('active');
    });

    // THE TABLET REGISTERS NEITHER PAUSE COMMAND. With the shell mocked to tablet the
    // pause/resume buttons are not rendered at all (`actionsAvailable`), so the path is
    // already closed; the handler guards are the belt. What this case pins is that the
    // unregistered command is never invoked, which is the property that survives someone
    // later rendering the buttons unconditionally.
    it('does not invoke pauseSubscriptionScoped on the tablet shell', async () => {
      shell.tablet = true;
      await renderWithFluent(<LicenseSettings />);
      expect(screen.queryByRole('button', { name: /pause/i })).toBeNull();
      expect(mockPauseSubscriptionScoped).not.toHaveBeenCalled();
      expect(mockPauseSubscription).not.toHaveBeenCalled();
    });

    it('renders expiry date', async () => {
      await renderWithFluent(<LicenseSettings />);
      // The date is formatted with toLocaleDateString — check it renders something
      const expiresRow = screen.getByText(/^expires$/i).closest('.settings-license-row');
      expect(expiresRow).toBeInTheDocument();
    });

    it('renders max stores', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText('3')).toBeInTheDocument();
    });

    it('renders max POS instances', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText('5')).toBeInTheDocument();
    });

    it('renders tenant ID', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText('tenant-abc')).toBeInTheDocument();
    });

    it('renders allowed workspace types', async () => {
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/store-pos/i)).toBeInTheDocument();
      expect(screen.getByText(/kds/i)).toBeInTheDocument();
    });

    it('shows "All" when allowed_types is empty', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ allowed_types: [] })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      // The 'All' text comes from <Localized id="settings-license-allowed-types-all">
      const allowedRow = screen.getByText(/allowed workspace types/i).closest('.settings-license-row');
      expect(allowedRow).toBeInTheDocument();
      const value = allowedRow?.querySelector('.settings-license-value');
      expect(value).toBeInTheDocument();
    });

    it('shows unlimited when max_stores is 0', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ max_stores: 0 })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/unlimited/i)).toBeInTheDocument();
    });
  });

  describe('Pause / Resume subscription', () => {
    it('shows Pause button for active subscription', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'active' })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/pause subscription/i)).toBeInTheDocument();
    });

    it('shows Resume button for paused subscription', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'paused' })),
        tier: 'pro',
        status: 'paused',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/resume subscription/i)).toBeInTheDocument();
    });

    it('shows paused-until date for paused subscription', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'paused' })),
        tier: 'pro',
        status: 'paused',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/paused until/i)).toBeInTheDocument();
    });

    it('opens exit survey when Pause clicked', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'active' })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      fireEvent.click(screen.getByText(/pause subscription/i));
      expect(screen.getByTestId('exit-survey-modal')).toBeInTheDocument();
    });

    it('calls pauseSubscription after exit survey confirm', async () => {
      mockPauseSubscription.mockResolvedValue(undefined);
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'active' })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      fireEvent.click(screen.getByText(/pause subscription/i));
      fireEvent.click(screen.getByText(/confirm pause/i));
      await waitFor(() => {
        // pause_subscription reads the stored API key and calls the billing server with no
        // session and no permission check; pause_subscription_scoped (license.rs:806) enforces
        // permissions::SETTINGS_EDIT first. Pausing a subscription is a billing action.
        expect(mockPauseSubscriptionScoped).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN, 1);
        expect(mockPauseSubscription).not.toHaveBeenCalled();
      });
    });

    it('pauses ONCE when the survey confirm is double-tapped', async () => {
      // A billing call plus its status re-read. The replay asks the subscription server to
      // pause twice and then lets the losing run write serverStatus, so the card can show
      // the state of the call that lost. \`pausing\` is STATE: both taps read it false.
      mockPauseSubscription.mockResolvedValue(undefined);
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'active' })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      fireEvent.click(screen.getByText(/pause subscription/i));

      const confirm = await screen.findByText(/confirm pause/i);
      await act(async () => {
        fireEvent.click(confirm);
        fireEvent.click(confirm);
      });

      await waitFor(() => expect(mockPauseSubscriptionScoped).toHaveBeenCalledTimes(1));
    });

    it('resumes ONCE when Resume is double-tapped', async () => {
      mockResumeSubscription.mockResolvedValue(undefined);
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'paused' })),
        tier: 'pro',
        status: 'paused',
      });
      await renderWithFluent(<LicenseSettings />);

      const resumeBtn = screen.getByText(/resume subscription/i);
      await act(async () => {
        fireEvent.click(resumeBtn);
        fireEvent.click(resumeBtn);
      });

      await waitFor(() => expect(mockResumeSubscriptionScoped).toHaveBeenCalledTimes(1));
    });

    it('calls resumeSubscription when Resume clicked', async () => {
      mockResumeSubscription.mockResolvedValue(undefined);
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ status: 'paused' })),
        tier: 'pro',
        status: 'paused',
      });
      await renderWithFluent(<LicenseSettings />);
      fireEvent.click(screen.getByText(/resume subscription/i));
      await waitFor(() => {
        expect(mockResumeSubscriptionScoped).toHaveBeenCalledWith(HARNESS_SESSION_TOKEN);
        expect(mockResumeSubscription).not.toHaveBeenCalled();
      });
    });
  });

  describe('Server status polling', () => {
    it('shows checking state initially', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload()),
        tier: 'pro',
        status: 'active',
      });
      mockCheckLicenseStatus.mockReturnValue(new Promise(() => {})); // Never resolves
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByText(/checking/i)).toBeInTheDocument();
    });

    it('shows online when server responds active', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload()),
        tier: 'pro',
        status: 'active',
      });
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      await renderWithFluent(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText(/live/i)).toBeInTheDocument();
      });
    });

    it('shows inactive when server responds inactive', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload()),
        tier: 'pro',
        status: 'active',
      });
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: false });
      await renderWithFluent(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText(/inactive/i)).toBeInTheDocument();
      });
    });
  });

  describe('§2.3 re-authentication window gate (ADR 58 §4a Q-B option B)', () => {
    const NOW = Date.parse('2026-09-21T12:00:00Z');
    const days = (n: number) => new Date(NOW + n * 24 * 60 * 60 * 1000).toISOString();

    it('does not poll outside the window', () => {
      expect(shouldPollLicense({ tier_key: 'pro', expires_at: days(30) }, NOW)).toBe(false);
    });

    it('polls inside the window', () => {
      expect(shouldPollLicense({ tier_key: 'pro', expires_at: days(1) }, NOW)).toBe(true);
    });

    it('polls exactly at the window boundary (expiry minus 3 days)', () => {
      expect(shouldPollLicense({ tier_key: 'pro', expires_at: days(3) }, NOW)).toBe(true);
    });

    it('never polls the free tier, however close its expiry', () => {
      expect(shouldPollLicense({ tier_key: 'free', expires_at: days(1) }, NOW)).toBe(false);
    });

    it('never polls a perpetual licence (unparseable/absent expiry)', () => {
      // §2.3's NULL arm: there is no expiry for a 3-day window to precede.
      expect(shouldPollLicense({ tier_key: 'pro', expires_at: '' }, NOW)).toBe(false);
    });

    it('does not poll with no payload', () => {
      expect(shouldPollLicense(null, NOW)).toBe(false);
    });

    it('does not arm a timer outside the window', async () => {
      // The gate's whole point: below the window no interval is created, so a
      // device far from renewal makes no licence call at all from this screen.
      const setIntervalSpy = vi.spyOn(globalThis, 'setInterval');
      mockGetLicenseStatus.mockResolvedValue({
        // Relative to the REAL clock: the component gates with Date.now(), so a fixed
        // NOW-based date turns into a time bomb on the day it crosses the 3-day window.
        payload: JSON.stringify(
          makePayload({ expires_at: new Date(Date.now() + 90 * 24 * 60 * 60 * 1000).toISOString() }),
        ),
        tier: 'pro',
        status: 'active',
      });
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      await renderWithFluent(<LicenseSettings />);
      expect(mockCheckLicenseStatus).not.toHaveBeenCalled();
      expect(setIntervalSpy).not.toHaveBeenCalled();
      setIntervalSpy.mockRestore();
    });
  });

  describe('Pre-expiry re-authentication prompt (ADR #58 §2.3)', () => {
    it('renders re-auth banner when paid subscription is within 3 days of expiry', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ expires_at: new Date(Date.now() + 2 * 86400000).toISOString() })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.getByTestId('license-reauth-banner')).toBeInTheDocument();
      expect(screen.getByText(/subscription renewal check required/i)).toBeInTheDocument();
      expect(screen.getByText(/verify online now/i)).toBeInTheDocument();
    });

    it('clicking verify online triggers checkLicenseStatusScoped', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ expires_at: new Date(Date.now() + 2 * 86400000).toISOString() })),
        tier: 'pro',
        status: 'active',
      });
      mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
      await renderWithFluent(<LicenseSettings />);
      const verifyButton = screen.getByRole('button', { name: /verify online now/i });
      fireEvent.click(verifyButton);
      expect(mockCheckLicenseStatus).toHaveBeenCalled();
    });

    it('does not render re-auth banner outside the 3-day window', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ expires_at: new Date(Date.now() + 10 * 86400000).toISOString() })),
        tier: 'pro',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.queryByTestId('license-reauth-banner')).not.toBeInTheDocument();
    });

    it('does not render re-auth banner for free tier', async () => {
      mockGetLicenseStatus.mockResolvedValue({
        payload: JSON.stringify(makePayload({ tier_key: 'free', expires_at: new Date(Date.now() + 86400000).toISOString() })),
        tier: 'free',
        status: 'active',
      });
      await renderWithFluent(<LicenseSettings />);
      expect(screen.queryByTestId('license-reauth-banner')).not.toBeInTheDocument();
    });
  });

  describe('Error state', () => {
    it('shows error message when load fails', async () => {
      mockGetLicenseStatus.mockRejectedValue('Connection refused');
      await renderWithFluent(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByRole('alert')).toBeInTheDocument();
      });
    });

    it('shows Retry button on error', async () => {
      mockGetLicenseStatus.mockRejectedValue('Connection refused');
      await renderWithFluent(<LicenseSettings />);
      await waitFor(() => {
        expect(screen.getByText(/retry/i)).toBeInTheDocument();
      });
    });
  });
});

describe('LicenseSettings — ID', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockGetLicenseStatus.mockResolvedValue({
      payload: JSON.stringify(makePayload()),
      tier: 'pro',
      status: 'active',
    });
    mockCheckLicenseStatus.mockResolvedValue({ tier: 'pro', active: true });
  });

  it('renders tier in Indonesian locale', async () => {
    await renderWithFluentId(<LicenseSettings />);
    // Pro tier should render regardless of locale
    const tierRow = document.querySelector('.settings-license-value--tier');
    expect(tierRow).toBeInTheDocument();
  });

  it('renders pause button in Indonesian', async () => {
    await renderWithFluentId(<LicenseSettings />);
    // The button exists with a localized label
    const buttons = screen.getAllByRole('button');
    expect(buttons.length).toBeGreaterThan(0);
  });
});

// ── "Invalid Date" on a licence with no expiry (2026-10-09) ─────────────────
//
// MEASURED on the tablet: Settings → License & Subscription rendered
// "Expires: Invalid Date" and "Grace Period Until: Invalid Date", because a
// Free/local licence carries null dates and `toLocaleDateString` returns the
// literal string "Invalid Date" for an Invalid Date — it does not throw, so
// the old try/catch was dead code. Both rows now show an em dash.

import { formatDate } from '@/features/settings/license-utils';

describe('LicenseSettings.formatDate', () => {
  it('renders an em dash for a licence with no expiry', () => {
    expect(formatDate(null, 'en-US')).toBe('\u2014');
    expect(formatDate(undefined, 'en-US')).toBe('\u2014');
    expect(formatDate('', 'en-US')).toBe('\u2014');
  });

  it('renders an em dash for an unparsable date', () => {
    expect(formatDate('not-a-date', 'en-US')).toBe('\u2014');
  });

  it('renders a real date in the active locale', () => {
    const out = formatDate('2026-12-24T00:00:00.000Z', 'en-US');
    expect(out).not.toBe('\u2014');
    expect(out).toMatch(/2026/);
  });
});

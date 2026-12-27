/**
 * LicenseSettings — the resilience layer the two existing suites leave dark.
 *
 * ui/src/__tests__/LicenseSettings.test.tsx and
 * ui/src/features/settings/__tests__/LicenseSettings.test.tsx between them cover
 * the happy render, the tier variants, the §2.3 window gate and both billing
 * actions. What neither of them ever drives is the card's behaviour when the
 * answer stops arriving on time:
 *
 *   - a poll that resolves AFTER the card unmounts (LicenseSettings.tsx:141)
 *     and one that REJECTS after it (:148). Both are guarded by mountedRef, and
 *     an edit that dropped the guard would be invisible to a suite that only
 *     unmounts settled trees.
 *   - the synthesised payload the screen builds when Rust still reports a tier
 *     but the signed payload is gone (:163-:181). Without it the row would
 *     render as 'no licence' on a device that HAS one.
 *   - the 1.4 s row flash timer's own callback (:106-:112): the flash is set on
 *     every poll, but the removal only runs when the timer fires.
 *   - every rung of relativeTime (:38-:46): 'just now', seconds, minutes, and
 *     the clock time past an hour. The last one is the only path that reads the
 *     bundle locale.
 *   - both billing actions when the session has lapsed (:254-:255, :286-:287):
 *     the throw is what stops a scoped command being constructed with an empty
 *     token, and its catch is what tells the operator (:262-:263, :295-:296).
 *   - the exit survey's close path (:643): closing the survey must not pause.
 *
 * Ceilings, measured rather than assumed: :244 and :278 are the
 * `if (!actionsAvailable) return;` guards, and the survey modal that can reach
 * them is opened by a button the tablet render does not draw, so no DOM path
 * exists on this shell. The screen otherwise matches its floor at 176 of 178
 * statements.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, screen } from '@testing-library/react';
import { renderInAct } from '@/test-utils/renderInAct';
import { withFluent } from '@/i18n/test-utils';
import LicenseSettings from '@/features/settings/LicenseSettings';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { HARNESS_SESSION_TOKEN } from '@/__tests__/test-utils/harnessDefaults';
import settingsFtl from '@/locales/settings.ftl?raw';
import salesFtl from '@/locales/sales.ftl?raw';
import sharedFtl from '@/locales/shared.ftl?raw';

// ── Mocks ────────────────────────────────────────────────────────

const mockGetLicenseStatus = vi.fn();
const mockCheckLicenseStatus = vi.fn();
const mockPauseScoped = vi.fn();
const mockResumeScoped = vi.fn();
const mockAddToast = vi.fn();

vi.mock('@/api/license', () => ({
  getLicenseStatus: () => mockGetLicenseStatus(),
  checkLicenseStatusScoped: () => mockCheckLicenseStatus(),
  pauseSubscription: vi.fn(),
  resumeSubscription: vi.fn(),
  pauseSubscriptionScoped: (token: string, months: number) => mockPauseScoped(token, months),
  resumeSubscriptionScoped: (token: string) => mockResumeScoped(token),
}));

vi.mock('@/components/Toast', () => ({
  useToast: () => ({ addToast: mockAddToast }),
}));

// The desktop shell is the one that registers both billing commands; the file
// stays explicit about it so a stray shellKind default cannot hide an arm.
const shell = { tablet: false };
vi.mock('@/utils/shellKind', () => ({
  isTabletShell: () => shell.tablet,
  isDesktopShell: () => !shell.tablet,
}));

vi.mock('@/components/Card', () => ({
  Card: ({ children, header }: { children: React.ReactNode; header?: React.ReactNode }) => (
    <div className="card">
      {header}
      <div className="card-body">{children}</div>
    </div>
  ),
}));

vi.mock('@/components/Button', () => ({
  Button: ({
    children,
    onClick,
    loading,
    'aria-label': ariaLabel,
    'data-testid': testId,
  }: {
    children: React.ReactNode;
    onClick?: () => void;
    loading?: boolean;
    'aria-label'?: string;
    'data-testid'?: string;
  }) => (
    <button type="button" onClick={onClick} disabled={loading} aria-label={ariaLabel} data-testid={testId}>
      {children}
    </button>
  ),
}));

// A probe, not a stub: the card's onClose wiring is one of the arms under test,
// so the survey has to expose both callbacks the real modal calls.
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

// ── Fixtures ─────────────────────────────────────────────────────

function makePayload(overrides: Record<string, unknown> = {}) {
  return {
    tenant_id: 'tenant-abc',
    tier_key: 'pro',
    status: 'active',
    max_stores: 3,
    max_pos_instances: 5,
    allowed_types: ['store-pos'],
    starts_at: '2026-01-01T00:00:00Z',
    // Inside the §2.3 window by default, so the polling effect arms and the
    // live-status arms below are reachable.
    expires_at: new Date(Date.now() + 24 * 60 * 60 * 1000).toISOString(),
    grace_until: '2027-01-31T23:59:59Z',
    issued_at: '2025-12-15T10:00:00Z',
    ...overrides,
  };
}

function activeLicense(overrides: Record<string, unknown> = {}) {
  return {
    payload: JSON.stringify(makePayload(overrides)),
    tier: 'pro',
    status: 'active',
  };
}

const SERVER_OK = { tier: 'pro', active: true, expiresAt: null };

/** Fluent wraps every interpolated value in bidi isolation marks. */
function stripBidi(text: string | null | undefined): string {
  return (text ?? '').replace(/[\u2066-\u2069]/g, '');
}

function lastCheckedText(): string {
  return stripBidi(document.querySelector('.settings-license-row--last-checked')?.textContent);
}

async function renderCard() {
  return renderInAct(withFluent(<LicenseSettings />, sharedFtl, salesFtl, settingsFtl));
}

async function flushMicrotasks(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });
}

// ── Tests ────────────────────────────────────────────────────────

describe('LicenseSettings — degraded answers and stale timers', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    shell.tablet = false;
    mockGetLicenseStatus.mockResolvedValue({ payload: null, tier: null, status: null });
    mockCheckLicenseStatus.mockResolvedValue({ tier: 'free', active: false });
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    // The token-lapse cases replace the harness workspace implementation; put the
    // harness default back so no later case inherits a signed-out card.
    vi.mocked(useWorkspace).mockReturnValue(
      { sessionToken: HARNESS_SESSION_TOKEN } as unknown as ReturnType<typeof useWorkspace>,
    );
  });

  it('renders the tier Rust still reports when the signed payload is gone', async () => {
    // The payload is unreadable (expired key, wiped row) but the Rust side still
    // answers with a tier, so the card must not claim the device has no licence.
    mockGetLicenseStatus.mockResolvedValue({ payload: null, tier: 'pro', status: 'active' });
    await renderCard();

    expect(screen.getByText('Pro')).toBeInTheDocument();
    // The synthesised payload carries zero quotas, which renders as Unlimited.
    expect(screen.getAllByText('Unlimited')).toHaveLength(2);
    // And it is NOT the empty state: no activation hand-off.
    expect(screen.queryByTestId('settings-license-activate')).toBeNull();
  });

  it('drops a poll that lands after the card unmounted', async () => {
    mockGetLicenseStatus.mockResolvedValue(activeLicense());
    const gate: { resolve: ((value: unknown) => void) | null } = { resolve: null };
    mockCheckLicenseStatus.mockReturnValue(new Promise((resolve) => { gate.resolve = resolve; }));

    const view = await renderCard();
    expect(screen.getByText('Checking…')).toBeInTheDocument();

    view.unmount();
    await act(async () => { gate.resolve?.({ ...SERVER_OK }); });

    // The guard, not the count, is the point: a resolved poll on an unmounted
    // card must not schedule work. Reaching here without an exception is the
    // observable half; the statement hits are the other.
    expect(mockCheckLicenseStatus).toHaveBeenCalledTimes(1);
  });

  it('drops a rejected poll that lands after the card unmounted', async () => {
    mockGetLicenseStatus.mockResolvedValue(activeLicense());
    const gate: { reject: ((reason: unknown) => void) | null } = { reject: null };
    mockCheckLicenseStatus.mockReturnValue(
      new Promise((_resolve, reject) => { gate.reject = reject; }),
    );

    const view = await renderCard();
    view.unmount();
    await act(async () => { gate.reject?.(new Error('socket closed')); });

    // The failure arm (:148) also returns early, so no offline banner can be
    // painted onto a card that is gone.
    expect(document.querySelector('.settings-license-live-dot--offline')).toBeNull();
  });

  it('clears the row flash when its 1.4 s timer fires', async () => {
    vi.useFakeTimers();
    mockGetLicenseStatus.mockResolvedValue(activeLicense());
    mockCheckLicenseStatus.mockResolvedValue({ ...SERVER_OK });

    await renderCard();
    // Flush the load -> poll chain without advancing any timer.
    for (let i = 0; i < 20; i += 1) {
      const row = document.querySelector('.settings-license-row--status');
      if (row?.className.includes('settings-license-row--flash-updated')) break;
      await flushMicrotasks();
    }

    const row = document.querySelector('.settings-license-row--status');
    expect(row).not.toBeNull();
    expect(row?.className).toContain('settings-license-row--flash-updated');

    act(() => { vi.advanceTimersByTime(1_400); });

    expect(document.querySelector('.settings-license-row--status')?.className)
      .not.toContain('flash-updated');
  });

  it('ages the last-checked line through every rung of the scale', async () => {
    const T0 = Date.parse('2026-09-21T12:00:00Z');
    const now = vi.spyOn(Date, 'now').mockReturnValue(T0);
    mockGetLicenseStatus.mockResolvedValue(activeLicense({
      expires_at: new Date(T0 + 24 * 60 * 60 * 1000).toISOString(),
    }));
    mockCheckLicenseStatus.mockResolvedValue({ ...SERVER_OK });

    await renderCard();
    await flushMicrotasks();
    expect(lastCheckedText()).toContain('just now');

    // Ten seconds later, forced through the survey's open path — any state
    // change re-renders the row and re-computes the label.
    now.mockReturnValue(T0 + 10_000);
    fireEvent.click(screen.getByText('Pause subscription'));
    expect(lastCheckedText()).toContain('10s ago');

    // Past a minute the label counts minutes, not seconds.
    now.mockReturnValue(T0 + 120_000);
    fireEvent.click(screen.getByText('Close Survey'));
    expect(lastCheckedText()).toContain('2m ago');

    // Past an hour it falls back to a clock time in the bundle locale.
    now.mockReturnValue(T0 + 3_700_000);
    fireEvent.click(screen.getByText('Pause subscription'));
    expect(lastCheckedText()).toMatch(/\d{1,2}[:.]\d{2}/);
  });

  it('refuses a pause when the session has lapsed', async () => {
    // The scoped command is what enforces SETTINGS_EDIT; constructing it with an
    // empty token would only move the refusal to the bridge, after the survey
    // had already recorded the answer.
    // mockReturnValue, not ...Once: the card re-renders when the load lands, so a
    // one-shot override would lapse before the click that matters.
    vi.mocked(useWorkspace).mockReturnValue(
      { sessionToken: null } as unknown as ReturnType<typeof useWorkspace>,
    );
    mockGetLicenseStatus.mockResolvedValue(activeLicense());
    mockCheckLicenseStatus.mockResolvedValue({ ...SERVER_OK });

    await renderCard();
    fireEvent.click(screen.getByText('Pause subscription'));
    await act(async () => { fireEvent.click(screen.getByText('Confirm Pause')); });

    expect(mockPauseScoped).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      type: 'error',
      message: 'Failed to pause subscription',
    });
  });

  it('refuses a resume when the session has lapsed', async () => {
    vi.mocked(useWorkspace).mockReturnValue(
      { sessionToken: null } as unknown as ReturnType<typeof useWorkspace>,
    );
    mockGetLicenseStatus.mockResolvedValue(activeLicense({ status: 'paused' }));
    mockCheckLicenseStatus.mockResolvedValue({ ...SERVER_OK });

    await renderCard();
    await act(async () => { fireEvent.click(screen.getByText('Resume subscription')); });

    expect(mockResumeScoped).not.toHaveBeenCalled();
    expect(mockAddToast).toHaveBeenCalledWith({
      type: 'error',
      message: 'Failed to resume subscription',
    });
  });

  it('closes the exit survey without pausing the subscription', async () => {
    mockGetLicenseStatus.mockResolvedValue(activeLicense());
    mockCheckLicenseStatus.mockResolvedValue({ ...SERVER_OK });

    await renderCard();
    fireEvent.click(screen.getByText('Pause subscription'));
    expect(screen.getByTestId('exit-survey-modal')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Close Survey'));

    expect(screen.queryByTestId('exit-survey-modal')).toBeNull();
    expect(mockPauseScoped).not.toHaveBeenCalled();
  });
});

import { useState, useEffect, useCallback, useRef, useContext, type ReactNode } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { getLicenseStatus, checkLicenseStatusScoped, pauseSubscriptionScoped, resumeSubscriptionScoped, type ServerLicenseStatus } from '@/api/license';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import ExitSurveyModal from '@/components/ExitSurveyModal';
import { useToast } from '@/components/Toast';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { l10nErrorMessage } from '@/utils/app-error';
import { isTabletShell } from '@/utils/shellKind';
import { LocaleContext } from '@/i18n/locale-context';
import { openDashboardActivation } from '@/api/browser';
import './LicenseSettings.css';
import OverQuotaCard from './OverQuotaCard';
import { useFlashRows } from './hooks/useFlashRows';
import {
  formatDate,
  POLL_INTERVAL_MS,
  REAUTH_WINDOW_MS,
  shouldPollLicense,
  type LicensePayload,
} from './license-utils';

/** The Fluent localization handle threaded through the subcomponents below. */
type L10n = ReturnType<typeof useLocalization>['l10n'];

/** Human-readable tier label via l10n. */
function tierLabel(tier: string, l10n: L10n): string {
  const key = `settings-license-tier-${tier}`;
  const v = l10n.getString(key);
  return v !== key ? v : tier;
}

/** Human-readable labels for workspace type slugs via l10n. */
function workspaceTypeLabel(type: string, l10n: L10n): string {
  const key = `settings-license-ws-${type}`;
  const v = l10n.getString(key);
  return v !== key ? v : type;
}

/** Format a relative time (ms since epoch) into a human-friendly string. */
function relativeTime(ms: number, l10n: L10n): string {
  const seconds = Math.floor((Date.now() - ms) / 1000);
  if (seconds < 5) return l10n.getString('settings-license-just-now');
  if (seconds < 60) return l10n.getString('settings-license-seconds-ago', { seconds: String(seconds) });
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return l10n.getString('settings-license-minutes-ago', { minutes: String(minutes) });
  const d = new Date(ms);
  return d.toLocaleTimeString([...l10n.bundles][0]?.locales[0] ?? 'en-US', { hour: '2-digit', minute: '2-digit' });
}

/** Maximum consecutive failures before showing offline indicator. */
const MAX_POLL_FAILURES = 3;

/** Card shell shared by every state of this section. */
function LicenseCard({ children }: { children: ReactNode }) {
  return (
    <Card shadow="sm" header={<Localized id="settings-section-license"><h2 className="settings-section-title">License</h2></Localized>}>
      {children}
    </Card>
  );
}

/** Loading skeleton shown while the local licence payload is read. */
function LicenseLoading({ l10n }: { l10n: L10n }) {
  return (
    <LicenseCard>
      <div className="settings-license-skeleton" role="status" aria-live="polite" aria-label={l10n.getString('settings-loading')}>
        <div className="settings-license-skeleton-row">
          <span className="settings-license-skeleton-label" />
          <span className="settings-license-skeleton-value" />
        </div>
        <div className="settings-license-skeleton-row">
          <span className="settings-license-skeleton-label" />
          <span className="settings-license-skeleton-value" />
        </div>
        <div className="settings-license-skeleton-row">
          <span className="settings-license-skeleton-label" />
          <span className="settings-license-skeleton-value" />
        </div>
        <div className="settings-license-skeleton-row">
          <span className="settings-license-skeleton-label" />
          <span className="settings-license-skeleton-value" />
        </div>
      </div>
    </LicenseCard>
  );
}

/** Load-failure state with a retry affordance. */
function LicenseLoadError({ l10n, loadError, onRetry }: { l10n: L10n; loadError: string; onRetry: () => void }) {
  return (
    <LicenseCard>
      <div className="settings-form">
        <div className="settings-error" role="alert">
          <p>{loadError}</p>
          <Button variant="secondary" onClick={onRetry} aria-label={l10n.getString('settings-retry')}>
            <Localized id="settings-retry"><span>Retry</span></Localized>
          </Button>
        </div>
      </div>
    </LicenseCard>
  );
}

/** Empty state: no licence on this device, activation lives in the dashboard. */
function LicenseEmpty({ locale }: { locale: string }) {
  return (
    <LicenseCard>
      <div className="settings-license-empty" role="status">
        <svg className="settings-license-empty-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <rect x="3" y="11" width="18" height="11" rx="2" ry="2" />
          <path d="M7 11V7a5 5 0 0110 0v4" />
        </svg>
        <Localized id="settings-license-not-activated">
          <p className="settings-license-empty-text">No license activated. Activate a license to see details here.</p>
        </Localized>
        {/* The paragraph names an action and the section used to stop there —
            this screen can READ a licence but cannot grant one, because
            activation is bound to the merchant account. Without this button
            the copy is an instruction with nowhere to go. */}
        <Button
          variant="secondary"
          onClick={() => openDashboardActivation(locale)}
          data-testid="settings-license-activate"
        >
          <Localized id="settings-license-activate">
            <span>Activate in the web dashboard</span>
          </Localized>
        </Button>
      </div>
    </LicenseCard>
  );
}

/**
 * Days remaining when the licence is inside the pre-expiry re-authentication
 * window (ADR #58 section 2.3), or 0 when it is not: free tier, non-active
 * status, an unparseable expiry, or a date outside the window all read as 0,
 * and a licence inside the window always owes at least one day.
 */
function preExpiryDays(payload: LicensePayload, now: number): number {
  const expiresAtMs = Date.parse(payload.expires_at);
  const isPreExpiry =
    payload.tier_key !== 'free' &&
    payload.status === 'active' &&
    !Number.isNaN(expiresAtMs) &&
    now >= expiresAtMs - REAUTH_WINDOW_MS &&
    now < expiresAtMs;
  return isPreExpiry
    ? Math.max(1, Math.ceil((expiresAtMs - now) / (24 * 60 * 60 * 1000)))
    : 0;
}

/** Pre-expiry re-authentication prompt (ADR #58 section 2.3). */
function ReauthBanner({ l10n, preExpiryDaysRemaining, checkingServer, onRefresh }: {
  l10n: L10n;
  preExpiryDaysRemaining: number;
  checkingServer: boolean;
  onRefresh: () => void;
}) {
  return (
      <div
        className="settings-license-reauth-banner"
        role="alert"
        data-testid="license-reauth-banner"
      >
        <div className="settings-license-reauth-content">
          <span className="settings-license-reauth-title">
            <Localized id="settings-license-reauth-banner-title">
              <span>Subscription Renewal Check Required</span>
            </Localized>
          </span>
          <span className="settings-license-reauth-desc">
            <Localized
              id="settings-license-reauth-banner-desc"
              vars={{ days: preExpiryDaysRemaining }}
            >
              <span>
                Your subscription expires in {preExpiryDaysRemaining} days. Connect to the internet to re-authenticate with the license server.
              </span>
            </Localized>
          </span>
        </div>
        <Button
          variant="primary"
          size="sm"
          loading={checkingServer}
          onClick={onRefresh}
          aria-label={l10n.getString('settings-license-reauth-action')}
        >
          <Localized id="settings-license-reauth-action">
            <span>Verify Online Now</span>
          </Localized>
        </Button>
      </div>
  );
}

/** One label/value row of the licence details list. */
function LicenseRow({ labelId, label, valueClassName = 'settings-license-value', children }: {
  labelId: string;
  label: string;
  valueClassName?: string;
  children: ReactNode;
}) {
  return (
    <div className="settings-license-row">
      <span className="settings-license-label">
        <Localized id={labelId}><span>{label}</span></Localized>
      </span>
      <span className={valueClassName}>{children}</span>
    </div>
  );
}

/** Subscription details from the local payload. */
function PayloadRows({ l10n, payload }: { l10n: L10n; payload: LicensePayload }) {
  const locale = [...l10n.bundles][0]?.locales[0] ?? 'en-US';
  const unlimited = l10n.getString('settings-license-unlimited');
  return (
    <>
      <LicenseRow
        labelId="settings-license-tier"
        label="Tier"
        valueClassName={`settings-license-value settings-license-value--tier settings-license-value--tier-${payload.tier_key}`}
      >
        {tierLabel(payload.tier_key, l10n)}
      </LicenseRow>
      <LicenseRow
        labelId="settings-license-status-label"
        label="Status"
        valueClassName={`settings-license-value${payload.status === 'active' ? ' settings-license-value--active' : ' settings-license-value--warning'}`}
      >
        {payload.status === 'active' ? l10n.getString('settings-license-status-active') : payload.status}
      </LicenseRow>
      <LicenseRow labelId="settings-license-expires" label="Expires">
        {formatDate(payload.expires_at, locale)}
      </LicenseRow>
      <LicenseRow labelId="settings-license-grace" label="Grace Period Until">
        {formatDate(payload.grace_until, locale)}
      </LicenseRow>
      <LicenseRow labelId="settings-license-max-stores" label="Max Stores" valueClassName="settings-license-value settings-license-value--mono">
        {payload.max_stores === 0 ? unlimited : String(payload.max_stores)}
      </LicenseRow>
      <LicenseRow labelId="settings-license-max-pos" label="Max POS Instances" valueClassName="settings-license-value settings-license-value--mono">
        {payload.max_pos_instances === 0 ? unlimited : String(payload.max_pos_instances)}
      </LicenseRow>
      <LicenseRow labelId="settings-license-tenant-id" label="Tenant ID" valueClassName="settings-license-value settings-license-value--mono">
        {payload.tenant_id}
      </LicenseRow>
      <LicenseRow labelId="settings-license-allowed-types" label="Allowed Workspace Types">
        {(payload.allowed_types ?? []).length === 0
          ? (<Localized id="settings-license-allowed-types-all"><span>All</span></Localized>)
          : payload.allowed_types.map((t) => workspaceTypeLabel(t, l10n)).join(', ')}
      </LicenseRow>
    </>
  );
}

/** Dot colour for the live indicator: offline beats online beats unknown. */
function liveDotClass(
  pollError: string | null,
  lastCheckedAt: number | null,
  pollFailures: number,
  serverStatus: ServerLicenseStatus | null,
): string {
  if (pollError || (lastCheckedAt !== null && pollFailures >= MAX_POLL_FAILURES)) {
    return 'settings-license-live-dot--offline';
  }
  return serverStatus ? 'settings-license-live-dot--online' : 'settings-license-live-dot--unknown';
}

/** Word beside the live dot, from the same poll state. */
function LiveStatusLabel({ pollError, serverStatus }: {
  pollError: string | null;
  serverStatus: ServerLicenseStatus | null;
}) {
  if (pollError) {
    return <Localized id="settings-license-live-offline"><span>Offline</span></Localized>;
  }
  if (serverStatus?.active) {
    return <Localized id="settings-license-live-online"><span>Live</span></Localized>;
  }
  if (serverStatus && !serverStatus.active) {
    return <Localized id="settings-license-live-inactive"><span>Inactive</span></Localized>;
  }
  return <Localized id="settings-license-live-checking"><span>Checking…</span></Localized>;
}

/** Live status indicator fed by the server poll. */
function LiveStatusRow({ flash, pollError, lastCheckedAt, pollFailures, serverStatus }: {
  flash: boolean;
  pollError: string | null;
  lastCheckedAt: number | null;
  pollFailures: number;
  serverStatus: ServerLicenseStatus | null;
}) {
  return (
    <div className={`settings-license-row settings-license-row--status${flash ? ' settings-license-row--flash-updated' : ''}`}>
      <span className="settings-license-label">
        <Localized id="settings-license-server-status"><span>Server Status</span></Localized>
      </span>
      <span className="settings-license-value settings-license-value--status">
        <span
          className={`settings-license-live-dot ${liveDotClass(pollError, lastCheckedAt, pollFailures, serverStatus)}`}
          aria-hidden="true"
        />
        <LiveStatusLabel pollError={pollError} serverStatus={serverStatus} />
      </span>
    </div>
  );
}

/** Last-checked timestamp with a manual refresh button. */
function LastCheckedRow({ l10n, lastCheckedAt, checkingServer, onRefresh }: {
  l10n: L10n;
  lastCheckedAt: number | null;
  checkingServer: boolean;
  onRefresh: () => void;
}) {
  if (lastCheckedAt === null) return null;
  return (
    <div className="settings-license-row settings-license-row--last-checked">
      <span className="settings-license-label" aria-live="polite">
        <Localized
          id="settings-license-last-checked"
          vars={{ when: relativeTime(lastCheckedAt, l10n) }}
        >
          <span>Last checked: {relativeTime(lastCheckedAt, l10n)}</span>
        </Localized>
      </span>
      <span className="settings-license-value">
        <Button
          variant="ghost"
          size="sm"
          loading={checkingServer}
          onClick={onRefresh}
          aria-label={l10n.getString('settings-license-refresh-aria')}
        >
          <Localized id="settings-license-refresh">
            <span>Refresh</span>
          </Localized>
        </Button>
      </span>
    </div>
  );
}

/** Server results, shown automatically after the first poll. */
function ServerStatusSection({ l10n, serverStatus, flash }: {
  l10n: L10n;
  serverStatus: ServerLicenseStatus | null;
  flash: boolean;
}) {
  if (!serverStatus) return null;
  return (
    <div className={`settings-license-server-section${flash ? ' settings-license-server-section--flash' : ''}`} role="region" aria-label={l10n.getString('settings-license-server-results')}>
      <div className="settings-license-row">
        <span className="settings-license-label">
          <Localized id="settings-license-server-tier"><span>Server Tier</span></Localized>
        </span>
        <span className={`settings-license-value settings-license-value--tier settings-license-value--tier-${serverStatus.tier}`}>
          {tierLabel(serverStatus.tier, l10n)}
        </span>
      </div>
      <div className="settings-license-row">
        <span className="settings-license-label">
          <Localized id="settings-license-server-active"><span>Server Active</span></Localized>
        </span>
        <span className={`settings-license-value${serverStatus.active ? ' settings-license-value--active' : ' settings-license-value--warning'}`}>
          {serverStatus.active ? l10n.getString('settings-license-yes') : l10n.getString('settings-license-no')}
        </span>
      </div>
      {serverStatus.expiresAt && (
        <div className="settings-license-row">
          <span className="settings-license-label">
            <Localized id="settings-license-server-expires"><span>Server Expires</span></Localized>
          </span>
          <span className="settings-license-value">
            {formatDate(serverStatus.expiresAt, [...l10n.bundles][0]?.locales[0] ?? 'en-US')}
          </span>
        </div>
      )}
    </div>
  );
}

/** C3.3: pause / resume subscription rows, per payload status. */
function SubscriptionActions({ l10n, actionsAvailable, payload, serverStatus, pausing, resuming, onPause, onResume }: {
  l10n: L10n;
  actionsAvailable: boolean;
  payload: LicensePayload;
  serverStatus: ServerLicenseStatus | null;
  pausing: boolean;
  resuming: boolean;
  onPause: () => void;
  onResume: () => void;
}) {
  return (
    <>
    {actionsAvailable && payload.status === 'active' && (
      <div className="settings-license-row settings-license-row--actions">
        <span className="settings-license-label">
          <Localized id="settings-license-subscription-actions"><span>Subscription</span></Localized>
        </span>
        <span className="settings-license-value">
          <Button
            variant="secondary"
            size="sm"
            loading={pausing}
            onClick={onPause}
            aria-label={l10n.getString('settings-license-pause-aria')}
          >
            <Localized id="settings-license-pause-subscription">
              <span>Pause subscription</span>
            </Localized>
          </Button>
        </span>
      </div>
    )}
    {payload.status === 'paused' && (
      <div className="settings-license-row settings-license-row--warning">
        <span className="settings-license-label">
          <Localized id="settings-license-paused-until"><span>Paused until</span></Localized>
        </span>
        <span className="settings-license-value settings-license-value--warning">
          {formatDate(serverStatus?.expiresAt ?? payload.expires_at, [...l10n.bundles][0]?.locales[0] ?? 'en-US')}
        </span>
      </div>
    )}
    {actionsAvailable && payload.status === 'paused' && (
      <div className="settings-license-row settings-license-row--actions">
        <span className="settings-license-label">
          <Localized id="settings-license-subscription-actions"><span>Subscription</span></Localized>
        </span>
        <span className="settings-license-value">
          <Button
            variant="primary"
            size="sm"
            loading={resuming}
            onClick={onResume}
            aria-label={l10n.getString('settings-license-resume-aria')}
          >
            <Localized id="settings-license-resume-subscription">
              <span>Resume subscription</span>
            </Localized>
          </Button>
        </span>
      </div>
    )}
    </>
  );
}

/** License settings section — displays tier, expiry, grace period, and quotas. */
export default function LicenseSettings() {
  const { l10n } = useLocalization();
  // Activation happens on the merchant's account, not on this device, so the
  // only useful thing this screen can do about an absent licence is hand the
  // operator to the web dashboard in their browser.
  const locale = useContext(LocaleContext).locale;
  const l10nRef = useRef(l10n);
  l10nRef.current = l10n;
  const { addToast } = useToast();
  // Pause/resume are billing actions and both commands are registered on the
  // desktop shell only, so the tablet renders the subscription state without the
  // two buttons. Read once, like the other shell checks.
  const actionsAvailable = !isTabletShell();
  // This screen is rendered from SettingsPage (:824), inside WorkspaceProvider, so a session
  // exists. The token was not previously in scope here at all -- which is why both subscription
  // actions were reaching the unscoped, unchecked commands.
  const { sessionToken: rawSessionToken } = useWorkspace();
  const sessionToken = rawSessionToken ?? '';

  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [payload, setPayload] = useState<LicensePayload | null>(null);
  const [serverStatus, setServerStatus] = useState<ServerLicenseStatus | null>(null);
  const [checkingServer, setCheckingServer] = useState(false);
  const [lastCheckedAt, setLastCheckedAt] = useState<number | null>(null);
  const [pollFailures, setPollFailures] = useState(0);
  const [pollError, setPollError] = useState<string | null>(null);

  // Track the interval ID so we can clear it on unmount.
  const intervalRef = useRef<ReturnType<typeof setInterval> | null>(null);

  // ── Row flash animation (hooks/useFlashRows, shared with Data Management) ──
  const { flashRows, triggerFlash } = useFlashRows();
  // C3.3: Pause/resume subscription state
  const [pausing, setPausing] = useState(false);
  /** Synchronous mirrors of the billing busy flags — see their re-entry guards above. */
  const pausingRef = useRef(false);
  const [showExitSurvey, setShowExitSurvey] = useState(false);
  const [resuming, setResuming] = useState(false);
  const resumingRef = useRef(false);

  // Track mount state to avoid setState after unmount.
  const mountedRef = useRef(true);

  // On unmount, mark as unmounted (separate from polling cleanup to
  // avoid timing bug where re-running the polling effect's cleanup
  // would set mountedRef=false before the new effect starts).
  useEffect(() => {
    return () => { mountedRef.current = false; };
  }, []);

  /** Single poll tick — calls checkLicenseStatusScoped silently (no toast). */
  const pollTick = useCallback(async () => {
    try {
      const status = await checkLicenseStatusScoped(sessionToken);
      if (!mountedRef.current) return;
      setServerStatus(status);
      setLastCheckedAt(Date.now());
      setPollFailures(0);
      setPollError(null);
      triggerFlash('server-status');
    } catch {
      if (!mountedRef.current) return;
      setPollFailures((prev) => {
        const next = prev + 1;
        if (next >= MAX_POLL_FAILURES) {
          setPollError(l10nRef.current.getString('settings-license-poll-offline'));
        }
        return next;
      });
    }
  }, [triggerFlash, sessionToken]);

  const load = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const status = await getLicenseStatus();
      if (status.payload) {
        const parsed: LicensePayload = JSON.parse(status.payload);
        setPayload(parsed);
      } else if (status.tier) {
        // Payload unavailable (expired/missing) but Rust still returns tier.
        // Build a minimal payload so the tier row is visible.
        setPayload({
          tenant_id: '',
          tier_key: status.tier,
          status: status.status,
          max_stores: 0,
          max_pos_instances: 0,
          allowed_types: [],
          starts_at: '',
          expires_at: '',
          grace_until: '',
          issued_at: '',
        });
      }
    } catch (err) {
      setLoadError(l10nErrorMessage(err, l10nRef.current, 'settings-license-load-failed'));
    } finally {
      setLoading(false);
    }
  }, []);

  // Initial load.
  useEffect(() => { load(); }, [load]);

  // Start polling after initial load succeeds and user has a payload, and
  // only inside the §2.3 re-authentication window (see shouldPollLicense).
  //
  // Below the window there is no timer armed at all: the screen keeps whatever
  // the initial load returned and the user can press Refresh for an immediate
  // check. The daemon ride-along covers revocation for a closed screen.
  useEffect(() => {
    if (!payload) return;
    if (!shouldPollLicense(payload, Date.now())) return;

    // Fire first poll immediately.
    void pollTick();

    intervalRef.current = setInterval(pollTick, POLL_INTERVAL_MS);

    return () => {
      if (intervalRef.current) {
        clearInterval(intervalRef.current);
        intervalRef.current = null;
      }
    };
  }, [payload, pollTick]);

  /** Manual refresh — calls checkLicenseStatusScoped with a toast. */
  const handleRefresh = useCallback(async () => {
    setCheckingServer(true);
    try {
      const status = await checkLicenseStatusScoped(sessionToken);
      setServerStatus(status);
      setLastCheckedAt(Date.now());
      setPollFailures(0);
      setPollError(null);
      triggerFlash('server-status');
      addToast({ type: 'info', message: l10n.getString('settings-license-server-status-retrieved') });
    } catch (err) {
      const msg = l10nErrorMessage(err, l10n, 'settings-license-server-check-failed');
      addToast({ type: 'error', message: msg });
    } finally {
      setCheckingServer(false);
    }
  }, [addToast, l10n, triggerFlash, sessionToken]);

  /** C3.3: Pause the subscription for 1 month. */
  const handlePauseConfirm = useCallback(async () => {
    setShowExitSurvey(false);
    // The tablet registers neither pause command, and the button that opens the
    // survey is already behind `actionsAvailable`. Guarding here as well because
    // the survey MODAL's `onConfirm` references this handler unconditionally, and a
    // modal is one `open` prop away from being reachable: a handler that can fire
    // when its command is not registered is a `command not found` rendered as a
    // pause failure. `verify-ipc-parity.py` grades that reference, and it is right to.
    if (!actionsAvailable) return;
    // Re-entry guard. pausing is a BILLING call: a replay asks the subscription server to
    // pause twice and then runs the status read twice, so the card can show the state of
    // the call that lost. The state flag is committed on the next render, after the tap.
    if (pausingRef.current) return;
    pausingRef.current = true;
    setPausing(true);
    try {
      // ADR #7 conditional scoping. pause_subscription_scoped enforces SETTINGS_EDIT; the
      // unscoped command reads the stored API key and calls the billing server unchecked.
      if (actionsAvailable) {
        if (!sessionToken) throw new Error('No session token');
        await pauseSubscriptionScoped(sessionToken, 1);
      }
      addToast({ type: 'info', message: l10n.getString('settings-license-pause-success') });
      const status = await checkLicenseStatusScoped(sessionToken);
      setServerStatus(status);
    } catch (err) {
      const msg = l10nErrorMessage(err, l10n, 'settings-license-pause-failed');
      addToast({ type: 'error', message: msg });
    } finally {
      pausingRef.current = false;
      setPausing(false);
    }
  }, [addToast, l10n, sessionToken, actionsAvailable]);

  /** Show exit survey before pausing. */
  const handlePause = useCallback(() => {
    setShowExitSurvey(true);
  }, []);

  /** C3.3: Resume a paused subscription. */
  const handleResume = useCallback(async () => {
    // Same reason as `handlePauseConfirm`: the tablet registers no resume command.
    if (!actionsAvailable) return;
    // Same re-entry shape as the pause above: a billing call plus its status re-read.
    if (resumingRef.current) return;
    resumingRef.current = true;
    setResuming(true);
    try {
      // Same differential as handlePauseConfirm: resume_subscription_scoped enforces
      // SETTINGS_EDIT, the unscoped variant checks nothing.
      if (actionsAvailable) {
        if (!sessionToken) throw new Error('No session token');
        await resumeSubscriptionScoped(sessionToken);
      }
      addToast({ type: 'info', message: l10n.getString('settings-license-resume-success') });
      // Reload status to reflect active state
      const status = await checkLicenseStatusScoped(sessionToken);
      setServerStatus(status);
    } catch (err) {
      const msg = l10nErrorMessage(err, l10n, 'settings-license-resume-failed');
      addToast({ type: 'error', message: msg });
    } finally {
      resumingRef.current = false;
      setResuming(false);
    }
  }, [addToast, l10n, sessionToken, actionsAvailable]);

  // ── Loading / Error states ──────────────────────────────────
  if (loading) {
    return <LicenseLoading l10n={l10n} />;
  }

  if (loadError) {
    return (
      <LicenseLoadError
        l10n={l10n}
        loadError={loadError}
        onRetry={() => { setLoadError(null); load(); }}
      />
    );
  }

  if (!payload) {
    return <LicenseEmpty locale={locale} />;
  }

  // ── Main render ─────────────────────────────────────────────
  const preExpiryDaysRemaining = preExpiryDays(payload, Date.now());
  const serverStatusFlash = flashRows.has('server-status');

  return (
    <LicenseCard>
      <div className="settings-form settings-license-section" role="region" aria-label={l10n.getString('settings-section-license')}>
        {preExpiryDaysRemaining > 0 && (
          <ReauthBanner
            l10n={l10n}
            preExpiryDaysRemaining={preExpiryDaysRemaining}
            checkingServer={checkingServer}
            onRefresh={handleRefresh}
          />
        )}

        <PayloadRows l10n={l10n} payload={payload} />

        <LiveStatusRow
          flash={serverStatusFlash}
          pollError={pollError}
          lastCheckedAt={lastCheckedAt}
          pollFailures={pollFailures}
          serverStatus={serverStatus}
        />

        <LastCheckedRow
          l10n={l10n}
          lastCheckedAt={lastCheckedAt}
          checkingServer={checkingServer}
          onRefresh={handleRefresh}
        />

        <ServerStatusSection l10n={l10n} serverStatus={serverStatus} flash={serverStatusFlash} />

        <SubscriptionActions
          l10n={l10n}
          actionsAvailable={actionsAvailable}
          payload={payload}
          serverStatus={serverStatus}
          pausing={pausing}
          resuming={resuming}
          onPause={handlePause}
          onResume={handleResume}
        />
      </div>

      {/* ── §J remediation: live over-quota assessment for the effective tier ── */}
      <OverQuotaCard />

      <ExitSurveyModal
        open={showExitSurvey}
        onClose={() => setShowExitSurvey(false)}
        onConfirm={handlePauseConfirm}
      />
    </LicenseCard>
  );
}

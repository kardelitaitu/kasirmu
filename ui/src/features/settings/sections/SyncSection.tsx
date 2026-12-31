import { useRef, useState } from 'react';
import { Localized } from '@fluent/react';
import { requiredLocalized } from '@/components';
import type { ReactLocalization } from '@fluent/react';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { SyncConflictsPanel } from '../SyncConflictsPanel';
import type {
  SyncSettingsDto,
  SyncAttemptResult,
  PullResult,
  PingResult,
  TokenResult,
  OfflineQueueSummaryDto,
  SyncPlanResult,
} from '@/api/offline';

/** Structured expiry info for a JWT token. */
interface ExpiryInfo {
  fluentKey: string;
  fluentArgs: Record<string, number | string>;
  tone: 'good' | 'warn' | 'critical';
}

/** Compute a localisable expiry label and urgency colour for a JWT token. */
function formatTokenExpiry(expiresAt: string | null): ExpiryInfo | null {
  if (!expiresAt) return null;
  const now = Date.now();
  const expiry = Date.parse(expiresAt);
  if (Number.isNaN(expiry)) {
    return { fluentKey: 'settings-sync-expiry-fallback', fluentArgs: { iso: expiresAt }, tone: 'warn' };
  }
  const diffMs = expiry - now;
  if (diffMs <= 0) {
    return { fluentKey: 'settings-sync-expiry-expired', fluentArgs: {}, tone: 'critical' };
  }
  const mins = Math.floor(diffMs / 60_000);
  const hours = Math.floor(diffMs / 3_600_000);
  const days = Math.floor(diffMs / 86_400_000);
  const tone: 'good' | 'warn' | 'critical' =
    hours < 1 ? 'critical' : hours < 24 ? 'warn' : 'good';
  if (days >= 1) {
    return { fluentKey: 'settings-sync-expiry-in-days', fluentArgs: { count: days }, tone };
  }
  if (hours >= 1) {
    return { fluentKey: 'settings-sync-expiry-in-hours', fluentArgs: { count: hours }, tone };
  }
  if (mins >= 1) {
    return { fluentKey: 'settings-sync-expiry-in-minutes', fluentArgs: { count: mins }, tone };
  }
  return { fluentKey: 'settings-sync-expiry-less-than-minute', fluentArgs: {}, tone: 'critical' };
}

/** Relative-time label for the detailed status panel ("just now", "12m ago", …). */
function formatRelativeTime(iso: string | null): { fluentKey: string; fluentArgs: Record<string, number | string> } | null {
  if (!iso) return null;
  const ts = Date.parse(iso);
  if (Number.isNaN(ts)) return null;
  // Future timestamps (clock skew) count as "just now".
  const diffMs = Math.max(0, Date.now() - ts);
  if (diffMs < 60_000) {
    return { fluentKey: 'settings-sync-time-just-now', fluentArgs: {} };
  }
  const mins = Math.floor(diffMs / 60_000);
  const hours = Math.floor(diffMs / 3_600_000);
  const days = Math.floor(diffMs / 86_400_000);
  if (days >= 1) {
    return { fluentKey: 'settings-sync-time-days-ago', fluentArgs: { count: days } };
  }
  if (hours >= 1) {
    return { fluentKey: 'settings-sync-time-hours-ago', fluentArgs: { count: hours } };
  }
  return { fluentKey: 'settings-sync-time-minutes-ago', fluentArgs: { count: mins } };
}

export interface SyncSectionProps {
  sync: SyncSettingsDto;
  setSync: (s: SyncSettingsDto | ((prev: SyncSettingsDto) => SyncSettingsDto)) => void;
  syncServerUrl: string;
  setSyncServerUrl: (v: string) => void;
  syncApiKey: string;
  setSyncApiKey: (v: string) => void;
  syncApiKeyVisible: boolean;
  setSyncApiKeyVisible: (v: boolean | ((prev: boolean) => boolean)) => void;
  syncing: boolean;
  setSyncing: (v: boolean) => void;
  pulling: boolean;
  setPulling: (v: boolean) => void;
  syncResult: SyncAttemptResult | null;
  setSyncResult: (r: SyncAttemptResult | null) => void;
  pullResult: PullResult | null;
  setPullResult: (r: PullResult | null) => void;
  queueSummary: OfflineQueueSummaryDto | null;
  /** The tenant's sync plan read from the server (ADR sync-plan-gating). */
  syncPlan: SyncPlanResult | null;
  testing: boolean;
  setTesting: (v: boolean) => void;
  pingResult: PingResult | null;
  setPingResult: (r: PingResult | null) => void;
  requesting: boolean;
  setRequesting: (v: boolean) => void;
  tokenExpiresAt: string | null;
  setTokenExpiresAt: (v: string | null) => void;
   
  cmInput: React.HTMLAttributes<HTMLInputElement>;
  markDirty: () => void;
  refreshQueueSummary: () => Promise<void>;
  testSyncConnection: () => Promise<PingResult>;
  syncRun: () => Promise<SyncAttemptResult>;
  syncPull: (args: { confirmDestructive: boolean }) => Promise<PullResult>;
  requestSyncToken: () => Promise<TokenResult>;
  l10n: ReactLocalization;
  addToast: (opts: { message: string; type: 'success' | 'error' | 'info' }) => void;
}


// skipcq: JS-0067 -- ES module scope, not the global scope
function SyncApiKeyField({ sync, tokenExpiresAt, syncApiKey, setSyncApiKey, syncApiKeyVisible, setSyncApiKeyVisible, requesting, setRequesting, requestSyncToken, setTokenExpiresAt, cmInput, markDirty, l10n, addToast }:
  Pick<SyncSectionProps, 'sync' | 'syncApiKey' | 'setSyncApiKey' | 'syncApiKeyVisible' | 'setSyncApiKeyVisible' | 'requesting' | 'setRequesting' | 'requestSyncToken' | 'setTokenExpiresAt' | 'cmInput' | 'markDirty' | 'l10n' | 'addToast'> & {
    tokenExpiresAt: string | null;
  }) {
  return (
  <div className="settings-field settings-field--horizontal">
    <label htmlFor="settings-field-api-key" className="settings-label">
      {l10n.getString('settings-sync-api-key')}
    </label>
    <span className="settings-field-input-wrap">
      <div className="settings-input-wrap">
        <Localized id={sync.hasApiKey ? 'settings-api-key-masked' : 'settings-api-key-placeholder'} attrs={{ placeholder: true }}>
          <input
            className="settings-input" {...cmInput}
            type={syncApiKeyVisible ? 'text' : 'password'}
            id="settings-field-api-key"
            placeholder={sync.hasApiKey ? '••••••••' : 'Enter API key'}
            value={syncApiKey}
            onChange={(e) => { setSyncApiKey(e.target.value); markDirty(); }}
          />
        </Localized>
        {/* Only show the eye toggle when there is text to reveal. */}
        {syncApiKey && (
        <button
          type="button"
          className="settings-input-toggle"
          onClick={() => setSyncApiKeyVisible((v) => !v)}
          aria-label={l10n.getString(syncApiKeyVisible ? 'settings-api-key-hide-aria' : 'settings-api-key-show-aria')}
          tabIndex={-1}
        >
          {syncApiKeyVisible ? (
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94" />
              <path d="M9.9 4.24A9.12 9.12 0 0 1 12 4c7 0 11 8 11 8a18.5 18.5 0 0 1-2.16 3.19" />
              <line x1="1" y1="1" x2="23" y2="23" />
            </svg>
          ) : (
            <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" width="16" height="16" aria-hidden="true">
              <path d="M1 12s4-8 11-8 11 8 11 8-4 8-11 8-11-8-11-8z" />
              <circle cx="12" cy="12" r="3" />
            </svg>
          )}
        </button>
        )}
      </div>
      <p className="settings-hint">
        <Localized id="settings-sync-token-hint">
          <span>Enter a JWT token from the cloud server. Generate one via POST /api/v1/tokens</span>
        </Localized>
      </p>
      <div className="settings-sync-token-actions">
        <Button
          variant="ghost"
          loading={requesting}
          onClick={async () => {
            setRequesting(true);
            try {
              const result = await requestSyncToken();
              if (result.ok && result.token) {
                setSyncApiKey(result.token);
                setSyncApiKeyVisible(false);
                setTokenExpiresAt(result.expiresAt ?? null);
                markDirty();
                addToast({ message: result.status, type: 'success' });
              } else {
                addToast({ message: result.status, type: 'error' });
              }
            } catch {
              addToast({ message: l10n.getString('settings-sync-token-request-failed'), type: 'error' });
            } finally {
              setRequesting(false);
            }
          }}
        >
          <Localized id={requesting ? 'settings-sync-requesting' : 'settings-sync-request-token'}>
            <span>{requesting ? 'Requesting…' : 'Request Token'}</span>
          </Localized>
        </Button>
      </div>
      {(() => {
        const expiry = formatTokenExpiry(tokenExpiresAt);
        if (!expiry) return null;
        return (
          <span className={`settings-sync-expiry-badge settings-sync-expiry-badge--${expiry.tone}`}>
            {l10n.getString(expiry.fluentKey, expiry.fluentArgs)}
          </span>
        );
      })()}
    </span>
  </div>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SyncStatusIndicator({ syncResult, pingResult, queueSummary, l10n }:
  Pick<SyncSectionProps, 'syncResult' | 'pingResult' | 'queueSummary' | 'l10n'>) {
  return (
    <>
      {/* ── Status indicator ──────────────────── */}
      <div className="settings-sync-status">
        <span
          className={`settings-sync-dot${syncResult && !syncResult.error ? ' settings-sync-dot--ok' : ''}${syncResult?.error ? ' settings-sync-dot--err' : ''}`}
          aria-hidden="true"
        />
        <span className="settings-sync-status-text">
          {syncResult === null
            ? (pingResult
              ? pingResult.status
              : l10n.getString('settings-sync-status-idle'))
            : syncResult.error
              ? syncResult.error
              : l10n.getString('settings-sync-status-ok')}
        </span>
        {queueSummary && queueSummary.pendingCount > 0 && (
          <span className="settings-sync-pending-badge">
            {l10n.getString('settings-sync-pending-count', { count: queueSummary.pendingCount })}
          </span>
        )}
      </div>
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SyncPlanRow({ syncPlan }: Pick<SyncSectionProps, 'syncPlan'>) {
  return (
    <>
    {/* ── Tenant plan (ADR sync-plan-gating) ── */}
    {syncPlan?.ok && syncPlan.plan && (
      <div
        className={`settings-sync-plan-row${syncPlan.plan === 'free' ? ' settings-sync-plan-row--free' : ''}`}
        data-testid="sync-plan-row"
      >
        <Localized id="settings-sync-plan-label"><span className="settings-sync-plan-label">Plan</span></Localized>
        {syncPlan.plan === 'pro' ? (
          <span className="settings-sync-plan-badge settings-sync-plan-badge--pro">
            <Localized id="settings-sync-plan-pro"><span>Pro</span></Localized>
          </span>
        ) : (
          <span className="settings-sync-plan-badge settings-sync-plan-badge--free">
            <Localized id="settings-sync-plan-free"><span>Free</span></Localized>
          </span>
        )}
        {syncPlan.plan === 'free' && (
          <Localized id="settings-sync-plan-upgrade-hint">
            <span className="settings-sync-plan-upgrade-hint">Upgrade to sync to the cloud</span>
          </Localized>
        )}
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SyncQueueSummary({ queueSummary, l10n }: Pick<SyncSectionProps, 'queueSummary' | 'l10n'>) {
  return (
    <>
    {/* ── Detailed queue status ──────────────── */}
    {queueSummary && (
      <div className="settings-sync-summary" data-testid="sync-queue-summary">
        <div className="settings-sync-summary-grid">
          <span className="settings-sync-summary-item">
            <strong>{queueSummary.pendingCount}</strong>
            <Localized id="settings-sync-summary-pending"><span>pending</span></Localized>
          </span>
          <span className="settings-sync-summary-item">
            <strong>{queueSummary.syncedCount}</strong>
            <Localized id="settings-sync-summary-synced"><span>synced</span></Localized>
          </span>
          <span className="settings-sync-summary-item">
            <strong>{queueSummary.failedCount}</strong>
            <Localized id="settings-sync-summary-failed"><span>failed</span></Localized>
          </span>
          <span className="settings-sync-summary-item">
            <strong>{queueSummary.conflictCount}</strong>
            <Localized id="settings-sync-summary-conflicts"><span>conflicts</span></Localized>
          </span>
        </div>
        <div className="settings-sync-summary-meta">
          <span className="settings-sync-summary-time">
            {(() => {
              const rel = formatRelativeTime(queueSummary.lastSyncedAt);
              return rel
                ? l10n.getString('settings-sync-last-synced', { time: l10n.getString(rel.fluentKey, rel.fluentArgs) })
                : l10n.getString('settings-sync-last-synced-never');
            })()}
          </span>
          <span className="settings-sync-summary-time">
            {(() => {
              const rel = formatRelativeTime(queueSummary.oldestPendingAt);
              return rel
                ? l10n.getString('settings-sync-oldest-pending', { time: l10n.getString(rel.fluentKey, rel.fluentArgs) })
                : l10n.getString('settings-sync-oldest-pending-none');
            })()}
          </span>
        </div>
      </div>
    )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function SyncActionsResults({ testing, setTesting, testSyncConnection, setPingResult, syncing, setSyncing, syncRun, setSyncResult, pulling, syncResult, pullResult, refreshQueueSummary, l10n, addToast, setConfirmPullOpen }:
  Pick<SyncSectionProps, 'testing' | 'setTesting' | 'testSyncConnection' | 'setPingResult' | 'syncing' | 'setSyncing' | 'syncRun' | 'setSyncResult' | 'pulling' | 'syncResult' | 'pullResult' | 'refreshQueueSummary' | 'l10n' | 'addToast'> & {
    setConfirmPullOpen: (value: boolean) => void;
  }) {
  return (
    <>
    <div className="settings-actions">
      <Button
        variant="ghost"
        loading={testing}
        onClick={async () => {
          setTesting(true);
          setPingResult(null);
          try {
            const result = await testSyncConnection();
            setPingResult(result);
            if (result.ok) {
              addToast({ message: result.status, type: 'success' });
            } else {
              addToast({ message: result.status, type: 'error' });
            }
          } catch {
            setPingResult({ ok: false, status: l10n.getString('settings-sync-test-failed'), latencyMs: null });
            addToast({ message: l10n.getString('settings-sync-test-failed'), type: 'error' });
          } finally {
            setTesting(false);
          }
        }}
      >
        <Localized id={testing ? 'settings-sync-testing' : 'settings-sync-test-connection'}>
          <span>{testing ? 'Testing…' : 'Test Connection'}</span>
        </Localized>
      </Button>
      <Button
        variant="secondary"
        loading={syncing}
        onClick={async () => {
          setSyncing(true);
          setSyncResult(null);
          try {
            const result = await syncRun();
            setSyncResult(result);
            refreshQueueSummary();
            if (result.plan_required) {
              // ADR sync-plan-gating: surface the localized upgrade
              // prompt, never the raw backend error string.
              addToast({
                message: l10n.getString('settings-sync-plan-required'),
                type: 'error',
              });
            } else if (result.error) {
              addToast({ message: result.error, type: 'error' });
            } else if (result.synced > 0 || result.failed > 0) {
              addToast({
                message: l10n.getString('settings-sync-success', { synced: result.synced, failed: result.failed }),
                type: 'success',
              });
            } else {
              addToast({
                message: l10n.getString('settings-sync-nothing'),
                type: 'info',
              });
            }
          } catch {
            const errMsg = l10n.getString('settings-sync-error');
            setSyncResult({ synced: 0, failed: 0, error: errMsg, plan_required: false });
            addToast({ message: errMsg, type: 'error' });
          } finally {
            setSyncing(false);
          }
        }}
      >
        <Localized id={syncing ? 'settings-sync-syncing' : 'settings-sync-sync-now'}>
          <span>{syncing ? 'Syncing…' : 'Sync Now'}</span>
        </Localized>
      </Button>
      <Button
        variant="ghost"
        loading={pulling}
        onClick={() => setConfirmPullOpen(true)}
      >
        <Localized id={pulling ? 'settings-sync-pulling' : 'settings-sync-pull'}>
          <span>{pulling ? 'Pulling…' : 'Pull from Server'}</span>
        </Localized>
      </Button>
    </div>

    {syncResult && (
      <div className="settings-sync-result-block">
        <p className="settings-hint">
          <Localized
            id="settings-sync-result"
            vars={{ synced: syncResult.synced, failed: syncResult.failed }}
          >
            <span>Last sync: {syncResult.synced} synced, {syncResult.failed} failed</span>
          </Localized>
        </p>
        {syncResult.plan_required && (
          <div className="settings-sync-plan-required" role="status">
            <p className="settings-hint settings-hint--error">
              <Localized id="settings-sync-plan-required">
                <span>Cloud sync requires a paid plan</span>
              </Localized>
            </p>
            <p className="settings-hint">
              <Localized id="settings-sync-plan-required-hint">
                <span>Your local sales keep working — upgrade to sync them to the cloud.</span>
              </Localized>
            </p>
          </div>
        )}
        {syncResult.error && !syncResult.plan_required && (
          <p className="settings-hint settings-hint--error">{syncResult.error}</p>
        )}
      </div>
    )}

    {pullResult && (
      <div className="settings-sync-result-block">
        <p className="settings-hint">
          <Localized
            id="settings-sync-pull-result"
            vars={{ products: pullResult.products_pulled, tax_rates: pullResult.tax_rates_pulled, users: pullResult.users_pulled }}
          >
            <span>Last pull: {pullResult.products_pulled} products, {pullResult.tax_rates_pulled} tax rates, {pullResult.users_pulled} users</span>
          </Localized>
        </p>
        {pullResult.error && (
          <p className="settings-hint settings-hint--error">{pullResult.error}</p>
        )}
      </div>
    )}

    <SyncConflictsPanel onRequeueSuccess={refreshQueueSummary} />
    </>
  );
}

export default function SyncSection({
  sync,
  setSync,
  syncServerUrl,
  setSyncServerUrl,
  syncApiKey,
  setSyncApiKey,
  syncApiKeyVisible,
  setSyncApiKeyVisible,
  syncing,
  setSyncing,
  pulling,
  setPulling,
  syncResult,
  setSyncResult,
  pullResult,
  setPullResult,
  queueSummary,
  syncPlan,
  testing,
  setTesting,
  pingResult,
  setPingResult,
  requesting,
  setRequesting,
  tokenExpiresAt,
  setTokenExpiresAt,
  cmInput,
  markDirty,
  refreshQueueSummary,
  testSyncConnection,
  syncRun,
  syncPull,
  requestSyncToken,
  l10n,
  addToast,
}: SyncSectionProps) {
  // SYNC-03: a destructive pull needs explicit consent. The consent UI is the
  // app's designed ConfirmDialog — this used to be window.confirm(), which
  // raised an off-design, unlocalized OS dialog and blocked the event loop.
  const [confirmPullOpen, setConfirmPullOpen] = useState(false);
  /** Synchronous mirror of the `pulling` prop — see the re-entry guard in `runPull`. */
  const pullingRef = useRef(false);

  const runPull = async () => {
    // Re-entry guard. A destructive pull is not something to run twice: the confirm
    // dialog's own button is the only gate, and the two taps of a double press both
    // dispatch before `pulling` is re-read. The ref is taken BEFORE the busy flag.
    if (pullingRef.current) return;
    pullingRef.current = true;
    setPulling(true);
    setPullResult(null);
    try {
      const result = await syncPull({ confirmDestructive: true });
      setPullResult(result);
      if (result.error) {
        addToast({ message: result.error, type: 'error' });
      } else if (result.products_pulled > 0 || result.tax_rates_pulled > 0 || result.users_pulled > 0) {
        addToast({
          message: l10n.getString('settings-sync-pull-toast-success', { products: result.products_pulled, tax_rates: result.tax_rates_pulled, users: result.users_pulled }),
          type: 'success',
        });
      } else {
        addToast({
          message: l10n.getString('settings-sync-pull-empty'),
          type: 'info',
        });
      }
    } catch {
      const errMsg = l10n.getString('settings-sync-error');
      setPullResult({ products_pulled: 0, tax_rates_pulled: 0, users_pulled: 0, error: errMsg });
      addToast({ message: errMsg, type: 'error' });
    } finally {
      pullingRef.current = false;
      setPulling(false);
    }
  };

  return (
    <Card
      shadow="sm"
      header={<Localized id="settings-section-sync"><h2 className="settings-section-title">Cloud Sync</h2></Localized>}
    >
      <div className="settings-form">
        {sync.serverUrl === null && !sync.enabled && (
          <p className="settings-hint">
            <Localized id="settings-sync-not-configured">
              <span>Sync is not configured. Enter a server URL and enable sync.</span>
            </Localized>
          </p>
        )}

        <div className="settings-field settings-field--horizontal">
          <label htmlFor="settings-field-server-url" className="settings-label">
            {l10n.getString('settings-sync-server-url')}
          </label>
          <span className="settings-field-input-wrap">
            <Localized id="settings-server-url-placeholder" attrs={{ placeholder: true }}>
              <input
                className="settings-input" {...cmInput}
                type="url"
                id="settings-field-server-url"
                placeholder="https://api.example.com"
                value={syncServerUrl}
                onChange={(e) => { setSyncServerUrl(e.target.value); setPingResult(null); setTokenExpiresAt(null); markDirty(); }}
              />
            </Localized>
          </span>
        </div>

        {/* ADR #55: the origin this install actually resolved — env override, an
            attested pin, or the compiled default — and which tier won. A silent
            fallback to the second name is the case this line exists to make visible.
            Guarded rather than assumed: it arrives over IPC, and a payload without the
            field must not render "undefined". */}
        {sync.resolvedOrigin && (
          <p className="settings-hint" data-testid="sync-resolved-origin">
            <Localized
              id="settings-sync-resolved-origin"
              vars={{ origin: sync.resolvedOrigin, source: sync.resolvedOriginSource }}
            >
              <span>{'Server in use: ' + sync.resolvedOrigin + ' (' + sync.resolvedOriginSource + ')'}</span>
            </Localized>
          </p>
        )}

        <SyncApiKeyField
          sync={sync}
          syncApiKey={syncApiKey}
          setSyncApiKey={setSyncApiKey}
          syncApiKeyVisible={syncApiKeyVisible}
          setSyncApiKeyVisible={setSyncApiKeyVisible}
          requesting={requesting}
          setRequesting={setRequesting}
          requestSyncToken={requestSyncToken}
          setTokenExpiresAt={setTokenExpiresAt}
          tokenExpiresAt={tokenExpiresAt}
          cmInput={cmInput}
          markDirty={markDirty}
          l10n={l10n}
          addToast={addToast}
        />

        <div className="settings-field settings-field--horizontal">
          <span className="settings-label">
            <Localized id="settings-sync-enabled">
              <span>Enable Cloud Sync</span>
            </Localized>
          </span>
          <span className="settings-field-input-wrap">
            <label className="settings-toggle" htmlFor="sync-enabled" aria-label={requiredLocalized(l10n, 'toggle')}>
              <span className="sr-only"><Localized id="toggle">Toggle</Localized></span>
              <span className="settings-toggle-switch">
                <input
                  id="sync-enabled"
                  type="checkbox"
                  role="switch"
                  checked={sync.enabled}
                  aria-checked={sync.enabled}
                  onChange={(e) => { setSync({ ...sync, enabled: e.target.checked }); markDirty(); }}
                />
                <span className="settings-toggle-slider" />
              </span>
            </label>
          </span>
        </div>

        {(sync.serverUrl !== null || sync.enabled) && (
          <>
            <SyncStatusIndicator
              syncResult={syncResult}
              pingResult={pingResult}
              queueSummary={queueSummary}
              l10n={l10n}
            />

            <SyncPlanRow syncPlan={syncPlan} />

            <SyncQueueSummary queueSummary={queueSummary} l10n={l10n} />

            <SyncActionsResults
              testing={testing}
              setTesting={setTesting}
              testSyncConnection={testSyncConnection}
              setPingResult={setPingResult}
              syncing={syncing}
              setSyncing={setSyncing}
              syncRun={syncRun}
              setSyncResult={setSyncResult}
              pulling={pulling}
              syncResult={syncResult}
              pullResult={pullResult}
              refreshQueueSummary={refreshQueueSummary}
              l10n={l10n}
              addToast={addToast}
              setConfirmPullOpen={setConfirmPullOpen}
            />
          </>
        )}
      </div>

      {/* SYNC-03 consent gate for the destructive pull. Replaces window.confirm():
          themed, localized, non-blocking, and consistent with every other
          destructive confirmation in the app. */}
      <ConfirmDialog
        open={confirmPullOpen}
        onCancel={() => setConfirmPullOpen(false)}
        onConfirm={async () => {
          await runPull();
          setConfirmPullOpen(false);
        }}
        title={requiredLocalized(l10n, 'settings-sync-confirm-pull-title')}
        message={requiredLocalized(l10n, 'settings-sync-confirm-overwrite')}
        variant="danger"
        loading={pulling}
        confirmLabel={requiredLocalized(l10n, 'settings-sync-pull')}
        cancelLabel={requiredLocalized(l10n, 'cancel')}
      />
    </Card>
  );
}

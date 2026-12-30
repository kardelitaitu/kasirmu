import { useCallback, useEffect, useRef, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { useToast } from '@/components/Toast';
import { Button } from '@/components/Button';
import {
  getLocalApiLanStatusScoped,
  updateLocalApiLanConfigScoped,
  rotateLocalApiLanIdentityScoped,
  exportLocalApiLanCertScoped,
  type LocalApiLanStatusDto,
  type LocalApiLanCertDto,
} from '@/api/localApi';
import { isTabletShell } from '@/utils/shellKind';
import { parseAppError, redactDiagnostic } from '@/utils/app-error';
import { operatorErrorMessage } from './localApiShared';

/** Download text as a file (the export-csv Blob/anchor pattern). */
function downloadText(filename: string, text: string): void {
  const blob = new Blob([text], { type: 'application/x-pem-file;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  URL.revokeObjectURL(url);
}

type LanSavePlan = { bind: string | null; port: number } | { errorKey: string };

/**
 * Resolve a LAN save's bind/port and validate them before any door
 * call. A discovery save (discoveryEnabled non-null) reuses the
 * persisted bind/port so unsaved drafts never ride along (ADR-88 D8);
 * toggling off preserves the stored bind, while an explicit Save of
 * a cleared field clears it. The suggested bind is never silently
 * adopted (D2): enabling with no chosen bind is refused here.
 */
function resolveLanBindPort(args: {
  status: LocalApiLanStatusDto;
  bindDraft: string;
  portDraft: string;
  discoveryEnabled: boolean | null;
}): { bind: string; port: number } {
  if (args.discoveryEnabled !== null) {
    return { bind: args.status.bind ?? '', port: args.status.port };
  }
  return { bind: args.bindDraft.trim(), port: Number(args.portDraft.trim()) };
}

function isValidLanPort(port: number): boolean {
  return Number.isInteger(port) && port >= 1024 && port <= 65535;
}

function planLanSave(args: {
  status: LocalApiLanStatusDto;
  bindDraft: string;
  portDraft: string;
  enabled: boolean;
  preserveBind: boolean;
  discoveryEnabled: boolean | null;
}): LanSavePlan {
  const { status, enabled, preserveBind } = args;
  const { bind, port } = resolveLanBindPort(args);
  if (!isValidLanPort(port)) {
    return { errorKey: 'settings-local-api-port-invalid' };
  }
  if (enabled && !bind && !(preserveBind && status.bind)) {
    return { errorKey: 'settings-local-api-lan-bind-required' };
  }
  return {
    bind: bind || (preserveBind ? (status.bind ?? null) : null),
    port,
  };
}

function lanExpiryKey(status: LocalApiLanStatusDto | null): string | null {
  switch (status?.certExpiryState) {
    case 'warning90':
      return 'settings-local-api-lan-expiry-warning-90';
    case 'warning30':
      return 'settings-local-api-lan-expiry-warning-30';
    case 'expired':
      return 'settings-local-api-lan-expiry-expired';
    default:
      return null;
  }
}

/**
 * Settings → Local API → LAN access (ADR-88 slice 6): the separate
 * keys-only TLS listener on one operator-entered private address.
 * Independent of the loopback toggle above it — either can run
 * without the other. The suggested bind is shown, never adopted:
 * enabling requires the operator to confirm it (or type an address),
 * because the default-route interface is not necessarily the
 * shop-LAN interface (ADR-88 D2).
 */
export default function LocalApiLanPanel({
  sessionToken,
  onCopy,
}: {
  sessionToken: string | null;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  const { addToast } = useToast();

  const [status, setStatus] = useState<LocalApiLanStatusDto | null>(null);
  // A failed status read (e.g. PermissionDenied for a branch-scoped
  // holder whose session store is not the served store) is NOT the
  // last snapshot: keeping it rendered a stale enabled/running state,
  // base URL, fingerprint and exported PEM with editable controls and
  // no alert at all once a status had loaded (the banner below was
  // gated on !status). 'denied' and 'failed' pick the alert copy;
  // either hides every status-driven control and pairing artifact
  // until a refresh succeeds (the LocalApiSection precedent).
  const [loadError, setLoadError] = useState<'denied' | 'failed' | null>(null);
  const [bindDraft, setBindDraft] = useState('');
  const [portDraft, setPortDraft] = useState('3100');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [cert, setCert] = useState<LocalApiLanCertDto | null>(null);
  const [confirmRotate, setConfirmRotate] = useState(false);
  const [rotating, setRotating] = useState(false);
  // Drafts seed from the server until the operator edits them; the
  // enabled-but-not-running poll must not revert an edit in progress
  // (the LocalApiSection port-field precedent).
  const editedRef = useRef(false);

  const applyStatus = useCallback((s: LocalApiLanStatusDto, force: boolean) => {
    setStatus(s);
    setLoadError(null);
    if (force || !editedRef.current) {
      setBindDraft(s.bind ?? '');
      setPortDraft(String(s.port));
      if (force) editedRef.current = false;
    }
  }, []);

  // Desktop-only doors, same site-guard shape as LocalApiSection:
  // verify-ipc-parity.py grades each call site, and naming the shell
  // predicate at the site is the shape its shell-blind leg reads.
  const refresh = useCallback(async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) return;
      try {
        const s = await getLocalApiLanStatusScoped(sessionToken);
        // A missing answer is a failed load, same as a rejection:
        // it must not leave a stale snapshot presenting as current.
        if (!s) {
          setLoadError('failed');
          setCert(null);
          setConfirmRotate(false);
          return;
        }
        applyStatus(s, false);
      } catch (err) {
        // Never render the backend message (it can name stores or
        // internals); only the typed kind decides denied vs generic
        // copy. The snapshot is kept internally so the
        // enabled-not-running poll can still converge, but the render
        // hides it while this error stands, and an exported PEM is
        // dropped rather than left beside a fingerprint we can no
        // longer verify.
        setLoadError(parseAppError(err)?.kind === 'permissionDenied' ? 'denied' : 'failed');
        setCert(null);
        setConfirmRotate(false);
      }
    }
  }, [sessionToken, applyStatus]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Enabled but not listening (boot start in flight, DHCP moved the
  // bind): poll so the panel converges without a manual reopen.
  useEffect(() => {
    if (!status || status.running || !status.enabled) return;
    const timer = setInterval(() => void refresh(), 2000);
    return () => clearInterval(timer);
  }, [status, refresh]);

  // discoveryEnabled null = keep the persisted discovery toggle
  // (every LAN save); a boolean is the discovery toggle itself,
  // which saves against the persisted bind/port so unsaved draft
  // edits never ride along with it (ADR-88 D8 independence).
  const save = async (
    enabled: boolean,
    preserveBind = false,
    discoveryEnabled: boolean | null = null,
  ) => {
    if (isTabletShell()) {
      return;
    } else {
      // REPORT, not a silent return: the session can lapse while this
      // panel is open, and a click that does nothing reads as a broken
      // button (the LanPeersSection shape).
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      if (!status) return;
      const plan = planLanSave({
        status,
        bindDraft,
        portDraft,
        enabled,
        preserveBind,
        discoveryEnabled,
      });
      if ('errorKey' in plan) {
        setError(l10n.getString(plan.errorKey));
        return;
      }
      setBusy(true);
      setError(null);
      try {
        const s = await updateLocalApiLanConfigScoped(sessionToken, {
          enabled,
          bind: plan.bind,
          port: plan.port,
          discoveryEnabled,
        });
        // A discovery save must not reset unsaved bind/port drafts.
        applyStatus(s, discoveryEnabled === null);
        addToast({
          message: l10n.getString('settings-local-api-lan-saved'),
          type: 'success',
        });
      } catch (err) {
        setError(
          operatorErrorMessage(err, l10n.getString('settings-local-api-lan-save-failed')),
        );
        void refresh();
      } finally {
        setBusy(false);
      }
    }
  };

  const onRotate = async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setRotating(true);
      setError(null);
      try {
        const s = await rotateLocalApiLanIdentityScoped(sessionToken);
        applyStatus(s, true);
        // The old PEM no longer pairs with anything; drop it so the
        // panel never shows a stale certificate beside the new
        // fingerprint.
        setCert(null);
        setConfirmRotate(false);
        addToast({
          message: l10n.getString('settings-local-api-lan-rotate-done'),
          type: 'success',
        });
      } catch (err) {
        setError(
          operatorErrorMessage(err, l10n.getString('settings-local-api-lan-rotate-failed')),
        );
      } finally {
        setRotating(false);
      }
    }
  };

  const onExportCert = async () => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken) {
        addToast({ message: l10n.getString('pos-toast-auth-required'), type: 'warning' });
        return;
      }
      setBusy(true);
      setError(null);
      try {
        setCert(await exportLocalApiLanCertScoped(sessionToken));
        // Export may have generated the identity; re-read so the
        // fingerprint above and the PEM below are the same pair.
        void refresh();
      } catch (err) {
        setError(
          operatorErrorMessage(err, l10n.getString('settings-local-api-lan-cert-failed')),
        );
      } finally {
        setBusy(false);
      }
    }
  };

  const dirty =
    status !== null &&
    (bindDraft.trim() !== (status.bind ?? '') || portDraft !== String(status.port));
  const expiryKey = lanExpiryKey(status);

  return (
    <div data-testid="local-api-lan-panel">
      <LanHeader loadError={loadError} status={status} onRetry={() => void refresh()} />
      {status && !loadError && (
        <>
          <LanToggles
            status={status}
            busy={busy}
            onToggleEnabled={(checked) => void save(checked, !checked)}
            onToggleDiscovery={(checked) => void save(status.enabled, true, checked)}
          />
          <LanBindPort
            status={status}
            busy={busy}
            bindDraft={bindDraft}
            portDraft={portDraft}
            dirty={dirty}
            onBindChange={(value) => {
              editedRef.current = true;
              setBindDraft(value);
            }}
            onPortChange={(value) => {
              editedRef.current = true;
              setPortDraft(value);
            }}
            onSave={() => void save(status.enabled)}
            onUseSuggested={() => {
              editedRef.current = true;
              setBindDraft(status.suggestedBind ?? '');
              setError(null);
            }}
          />
          <LanStatusAlerts
            status={status}
            error={error}
            expiryKey={expiryKey}
            onCopy={onCopy}
          />
          <LanFingerprint status={status} onCopy={onCopy} />
          <LanCertExport
            cert={cert}
            busy={busy}
            onExportCert={() => void onExportCert()}
            onCopy={onCopy}
          />
          <LanRotate
            confirmRotate={confirmRotate}
            rotating={rotating}
            busy={busy}
            onRotate={() => void onRotate()}
            onConfirmRotateChange={setConfirmRotate}
          />
          <LanFirewall />
        </>
      )}
    </div>
  );
}

function LanHeader({
  loadError,
  status,
  onRetry,
}: {
  loadError: 'denied' | 'failed' | null;
  status: LocalApiLanStatusDto | null;
  onRetry: () => void;
}) {
  const { l10n } = useLocalization();
  return (
    <div className="settings-field settings-field--horizontal">
      <h3 className="settings-label">
        <Localized id="settings-local-api-lan-title">
          <span>LAN access</span>
        </Localized>
      </h3>
      <span className="settings-field-input-wrap">
        <p className="settings-hint">
          <Localized id="settings-local-api-lan-intro">
            <span>
              Let integrations on the shop network reach this register over TLS. Only named
              API keys are accepted here — tokens are never accepted on the LAN address.
              Anyone on the shop network can reach the login door, so API keys must stay
              secret. Clients verify this register by its certificate fingerprint below.
              This is separate from the loopback server above: either can run without the
              other. Do not forward this port from the internet.
            </span>
          </Localized>
        </p>
        {loadError && (
          <p className="settings-hint settings-hint--error" role="alert" data-testid="local-api-lan-load-failed">
            {l10n.getString(
              loadError === 'denied'
                ? 'permission-denied-title'
                : 'settings-local-api-lan-load-failed',
            )}{' '}
            {/* Distinct accessible name: the section above renders
                its own Retry when both doors refuse. */}
            <Button
              variant="ghost"
              aria-label={`${l10n.getString('settings-retry')} — ${l10n.getString('settings-local-api-lan-title')}`}
              onClick={onRetry}
            >
              <Localized id="settings-retry">
                <span>Retry</span>
              </Localized>
            </Button>
          </p>
        )}
        {!loadError && status?.tierAccess === 'none' && (
          <p className="settings-hint" data-testid="local-api-lan-tier-refusal">
            {status.tierRefusal ?? l10n.getString('settings-local-api-lan-tier-free')}
          </p>
        )}
        {!loadError && status?.tierAccess === 'read' && (
          <p className="settings-hint" data-testid="local-api-lan-tier-readonly">
            <Localized id="settings-local-api-lan-tier-readonly">
              <span>
                Your plan includes LAN reads. LAN writes need the Pro plan or above.
              </span>
            </Localized>
          </p>
        )}
      </span>
    </div>
  );
}

function LanToggles({
  status,
  busy,
  onToggleEnabled,
  onToggleDiscovery,
}: {
  status: LocalApiLanStatusDto;
  busy: boolean;
  onToggleEnabled: (checked: boolean) => void;
  onToggleDiscovery: (checked: boolean) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
              <div className="settings-field settings-field--horizontal">
                <span className="settings-label">
                  <Localized id="settings-local-api-lan-enabled">
                    <span>Enable LAN access</span>
                  </Localized>
                </span>
                <span className="settings-field-input-wrap">
                  <label
                    className="settings-toggle"
                    htmlFor="local-api-lan-enabled"
                    aria-label={l10n.getString('settings-local-api-lan-enabled')}
                  >
                    <span className="settings-toggle-switch">
                      <input
                        id="local-api-lan-enabled"
                        type="checkbox"
                        role="switch"
                        checked={status.enabled}
                        aria-checked={status.enabled}
                        disabled={busy}
                        onChange={(e) => onToggleEnabled(e.target.checked)}
                      />
                      <span className="settings-toggle-slider" />
                    </span>
                  </label>
                </span>
              </div>

              <div className="settings-field settings-field--horizontal">
                <span className="settings-label">
                  <Localized id="settings-local-api-lan-discovery-enabled">
                    <span>Advertise on the shop network (discovery)</span>
                  </Localized>
                </span>
                <span className="settings-field-input-wrap">
                  <label
                    className="settings-toggle"
                    htmlFor="local-api-lan-discovery-enabled"
                    aria-label={l10n.getString('settings-local-api-lan-discovery-enabled')}
                  >
                    <span className="settings-toggle-switch">
                      <input
                        id="local-api-lan-discovery-enabled"
                        type="checkbox"
                        role="switch"
                        checked={status.discoveryEnabled}
                        aria-checked={status.discoveryEnabled}
                        disabled={busy}
    onChange={(e) => onToggleDiscovery(e.target.checked)}
                      />
                      <span className="settings-toggle-slider" />
                    </span>
                  </label>
                  <p className="settings-hint">
                    <Localized id="settings-local-api-lan-discovery-hint">
                      <span>
                        Broadcasts only the service name and a short fingerprint prefix so
                        integrations can find this register. It never broadcasts the store
                        name, and discovery is not authentication — clients still need a
                        named API key and must verify the full fingerprint. This is separate
                        from LAN access: it advertises only while LAN access is running.
                      </span>
                    </Localized>
                  </p>
                  {status.discoveryRunning && (
                    <div
                      className="settings-sync-status"
                      data-testid="local-api-lan-discovery-running"
                    >
                      <span className="settings-sync-dot settings-sync-dot--ok" aria-hidden="true" />
                      <span className="settings-sync-status-text">
                        <Localized id="settings-local-api-lan-discovery-running">
                          <span>Discovery is advertising on the shop network.</span>
                        </Localized>
                      </span>
                    </div>
                  )}
                  {status.discoveryEnabled &&
                    !status.discoveryRunning &&
                    !status.discoveryError && (
                      <p
                        className="settings-hint"
                        data-testid="local-api-lan-discovery-not-advertising"
                      >
                        <Localized id="settings-local-api-lan-discovery-not-advertising">
                          <span>
                            Discovery is on but not advertising: it advertises only while
                            LAN access is running.
                          </span>
                        </Localized>
                      </p>
                    )}
                  {status.discoveryError && (
                    <p
                      className="settings-hint settings-hint--error"
                      data-testid="local-api-lan-discovery-error"
                    >
                      {l10n.getString('settings-local-api-lan-discovery-error', {
                        error: redactDiagnostic(status.discoveryError),
                      })}
                    </p>
                  )}
                </span>
              </div>
    </>
  );
}

function LanBindPort({
  status,
  busy,
  bindDraft,
  portDraft,
  dirty,
  onBindChange,
  onPortChange,
  onSave,
  onUseSuggested,
}: {
  status: LocalApiLanStatusDto;
  busy: boolean;
  bindDraft: string;
  portDraft: string;
  dirty: boolean;
  onBindChange: (value: string) => void;
  onPortChange: (value: string) => void;
  onSave: () => void;
  onUseSuggested: () => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
              <div className="settings-field settings-field--horizontal">
                <label htmlFor="local-api-lan-bind" className="settings-label">
                  {l10n.getString('settings-local-api-lan-bind')}
                </label>
                <span className="settings-field-input-wrap">
                  <div
                    className="settings-input-wrap"
                    style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}
                  >
                    <input
                      className="settings-input"
                      type="text"
                      id="local-api-lan-bind"
                      inputMode="decimal"
                      autoComplete="off"
                      placeholder="192.168.1.50"
                      value={bindDraft}
                      disabled={busy}
    onChange={(e) => onBindChange(e.target.value)}
                    />
                    {dirty && (
                      <Button
                        variant="ghost"
                        loading={busy}
                        onClick={onSave}
                      >
                        <Localized id="settings-local-api-lan-save">
                          <span>Save LAN settings</span>
                        </Localized>
                      </Button>
                    )}
                  </div>
                  <p className="settings-hint">
                    <Localized id="settings-local-api-lan-bind-hint">
                      <span>
                        The private IP address of this machine on the shop network. LAN access
                        listens on exactly this address, never on all interfaces.
                      </span>
                    </Localized>
                  </p>
                  {!status.bind && status.suggestedBind && bindDraft.trim() !== status.suggestedBind && (
                    <p className="settings-hint" data-testid="local-api-lan-suggestion">
                      {l10n.getString('settings-local-api-lan-suggested', {
                        bind: status.suggestedBind,
                      })}{' '}
                      <Button
                        variant="ghost"
                        disabled={busy}
    onClick={onUseSuggested}
                      >
                        <Localized id="settings-local-api-lan-use-suggested">
                          <span>Use suggested address</span>
                        </Localized>
                      </Button>
                    </p>
                  )}
                </span>
              </div>

              <div className="settings-field settings-field--horizontal">
                <label htmlFor="local-api-lan-port" className="settings-label">
                  {l10n.getString('settings-local-api-lan-port')}
                </label>
                <span className="settings-field-input-wrap">
                  <input
                    className="settings-input"
                    type="number"
                    id="local-api-lan-port"
                    min={1024}
                    max={65535}
                    inputMode="numeric"
                    value={portDraft}
                    disabled={busy}
    onChange={(e) => onPortChange(e.target.value)}
                  />
                </span>
              </div>
    </>
  );
}

function LanStatusAlerts({
  status,
  error,
  expiryKey,
  onCopy,
}: {
  status: LocalApiLanStatusDto;
  error: string | null;
  expiryKey: string | null;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    {error && (
      <p
        className="settings-hint settings-hint--error"
        role="alert"
        data-testid="local-api-lan-error"
      >
        {error}
      </p>
    )}

    {status.running && status.baseUrl && (
      <div className="settings-sync-status" data-testid="local-api-lan-status-row">
        <span className="settings-sync-dot settings-sync-dot--ok" aria-hidden="true" />
        <span className="settings-sync-status-text">{status.baseUrl}</span>
        <Button
          variant="ghost"
          onClick={() => onCopy(status.baseUrl ?? '', 'settings-local-api-url-copied')}
        >
          <Localized id="settings-local-api-copy-url">
            <span>Copy URL</span>
          </Localized>
        </Button>
      </div>
    )}

    {status.enabled && !status.running && status.lastError && (
      <p
        className="settings-hint settings-hint--error"
        role="alert"
        data-testid="local-api-lan-last-error"
      >
        {l10n.getString('settings-local-api-lan-not-running', {
          error: redactDiagnostic(status.lastError),
        })}{' '}
        <Localized id="settings-local-api-lan-not-running-remedy">
          <span>
            If this machine got a new address from the router, update the LAN address
            above and save.
          </span>
        </Localized>
      </p>
    )}

    {status.identityError && (
      <p
        className="settings-hint settings-hint--error"
        role="alert"
        data-testid="local-api-lan-identity-error"
      >
        {l10n.getString('settings-local-api-lan-identity-error', {
          error: redactDiagnostic(status.identityError),
        })}{' '}
        <Localized id="settings-local-api-lan-identity-remedy">
          <span>
            Rotate the certificate below to create a new one; LAN clients will need to
            pair again.
          </span>
        </Localized>
      </p>
    )}

    {expiryKey && (
      <p
        className="settings-hint settings-hint--error"
        role="alert"
        data-testid="local-api-lan-expiry-warning"
      >
        {l10n.getString(expiryKey)}
      </p>
    )}
    </>
  );
}

function LanFingerprint({
  status,
  onCopy,
}: {
  status: LocalApiLanStatusDto;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    {status.fingerprint && (
      <div className="settings-field settings-field--horizontal">
        <span className="settings-label">
          <Localized id="settings-local-api-lan-fingerprint">
            <span>Certificate fingerprint</span>
          </Localized>
        </span>
        <span className="settings-field-input-wrap">
          <div
            style={{ display: 'flex', gap: 8, alignItems: 'center', flexWrap: 'wrap' }}
          >
            <code data-testid="local-api-lan-fingerprint">{status.fingerprint}</code>
            <Button
              variant="ghost"
              onClick={() =>
                onCopy(status.fingerprint ?? '', 'settings-local-api-lan-fingerprint-copied')
              }
            >
              <Localized id="settings-local-api-lan-copy-fingerprint">
                <span>Copy fingerprint</span>
              </Localized>
            </Button>
          </div>
          {status.certExpiresAt && (
            <p className="settings-hint">
              {l10n.getString('settings-local-api-lan-cert-expires', {
                date: status.certExpiresAt.slice(0, 10),
              })}
            </p>
          )}
        </span>
      </div>
    )}
    </>
  );
}

function LanCertExport({
  cert,
  busy,
  onExportCert,
  onCopy,
}: {
  cert: LocalApiLanCertDto | null;
  busy: boolean;
  onExportCert: () => void;
  onCopy: (text: string, okKey: string) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <div className="settings-field settings-field--horizontal">
      <span className="settings-label">
        <Localized id="settings-local-api-lan-cert-export">
          <span>Show certificate (PEM)</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
          <Button variant="ghost" loading={busy} onClick={onExportCert}>
            <Localized id="settings-local-api-lan-cert-export">
              <span>Show certificate (PEM)</span>
            </Localized>
          </Button>
          {cert && (
            <>
              <Button
                variant="ghost"
                onClick={() => onCopy(cert.certPem, 'settings-local-api-lan-cert-copied')}
              >
                <Localized id="settings-local-api-lan-cert-copy">
                  <span>Copy PEM</span>
                </Localized>
              </Button>
              <Button
                variant="ghost"
                onClick={() => downloadText('kasirmu-lan.pem', cert.certPem)}
              >
                <Localized id="settings-local-api-lan-cert-download">
                  <span>Download PEM</span>
                </Localized>
              </Button>
            </>
          )}
        </div>
        {cert && (
          <>
            <textarea
              className="settings-input"
              data-testid="local-api-lan-cert-pem"
              readOnly
              rows={6}
              value={cert.certPem}
              aria-label={l10n.getString('settings-local-api-lan-cert-export')}
              onFocus={(e) => e.target.select()}
            />
            <p className="settings-hint">
              <Localized id="settings-local-api-lan-fingerprint">
                <span>Certificate fingerprint</span>
              </Localized>
              {': '}
              <code data-testid="local-api-lan-cert-fingerprint">{cert.fingerprint}</code>
            </p>
          </>
        )}
      </span>
    </div>
  );
}

function LanRotate({
  confirmRotate,
  rotating,
  busy,
  onRotate,
  onConfirmRotateChange,
}: {
  confirmRotate: boolean;
  rotating: boolean;
  busy: boolean;
  onRotate: () => void;
  onConfirmRotateChange: (confirm: boolean) => void;
}) {
  return (
    <div className="settings-field settings-field--horizontal">
      <span className="settings-label">
        <Localized id="settings-local-api-lan-rotate">
          <span>Rotate certificate</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        {confirmRotate ? (
          <>
            <p className="settings-hint" data-testid="local-api-lan-rotate-warning">
              <Localized id="settings-local-api-lan-rotate-warning">
                <span>
                  Rotating creates a new certificate. Every LAN client must pair again
                  with the new fingerprint or PEM, or it will stop connecting.
                </span>
              </Localized>
            </p>
            <div style={{ display: 'flex', gap: 8 }}>
              <Button variant="ghost" loading={rotating} onClick={onRotate}>
                <Localized id="settings-local-api-lan-rotate-confirm">
                  <span>Confirm rotate certificate</span>
                </Localized>
              </Button>
              <Button
                variant="ghost"
                disabled={rotating}
                onClick={() => onConfirmRotateChange(false)}
              >
                <Localized id="settings-local-api-lan-rotate-cancel">
                  <span>Cancel</span>
                </Localized>
              </Button>
            </div>
          </>
        ) : (
          <Button variant="ghost" disabled={busy || rotating} onClick={() => onConfirmRotateChange(true)}>
            <Localized id="settings-local-api-lan-rotate">
              <span>Rotate certificate</span>
            </Localized>
          </Button>
        )}
      </span>
    </div>
  );
}

function LanFirewall() {
  return (
    <div className="settings-field settings-field--horizontal">
      <span className="settings-label">
        <Localized id="settings-local-api-lan-firewall-title">
          <span>If clients cannot connect</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        <p className="settings-hint">
          <Localized id="settings-local-api-lan-firewall-windows">
            <span>
              Windows: allow this app on private networks when the firewall prompt
              appears.
            </span>
          </Localized>
        </p>
        <p className="settings-hint">
          <Localized id="settings-local-api-lan-firewall-macos">
            <span>
              macOS: allow Local Network access for this app in system settings.
            </span>
          </Localized>
        </p>
        <p className="settings-hint">
          <Localized id="settings-local-api-lan-firewall-linux">
            <span>
              Linux: no prompt is expected; check your firewall allows the LAN port.
            </span>
          </Localized>
        </p>
      </span>
    </div>
  );
}

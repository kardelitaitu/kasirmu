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

/**
 * Operator-facing text for a refused LAN door call. The backend
 * raises validation/tier/bind refusals as `AppError::Invalid` with a
 * message written for the operator (the remedy is named in it), so
 * that one kind is surfaced — redacted and capped. Every other typed
 * kind (internal, permission, session) collapses to the localized
 * fallback: raw backend text must never render (app-error.ts).
 * A plain `Error` only comes from the dev-mock, which mirrors the
 * same operator messages.
 */
function lanErrorMessage(err: unknown, fallback: string): string {
  const typed = parseAppError(err);
  if (typed) {
    return typed.kind === 'invalid' && typed.message
      ? redactDiagnostic(typed.message).slice(0, 300)
      : fallback;
  }
  if (err instanceof Error && err.message) {
    return redactDiagnostic(err.message).slice(0, 300);
  }
  return fallback;
}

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
  const [loadFailed, setLoadFailed] = useState(false);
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
    setLoadFailed(false);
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
        if (!s) return;
        applyStatus(s, false);
      } catch {
        setLoadFailed(true);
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

  const save = async (enabled: boolean, preserveBind = false) => {
    if (isTabletShell()) {
      return;
    } else {
      if (!sessionToken || !status) return;
      const bind = bindDraft.trim();
      const port = Number(portDraft.trim());
      if (!Number.isInteger(port) || port < 1024 || port > 65535) {
        setError(l10n.getString('settings-local-api-port-invalid'));
        return;
      }
      if (enabled && !bind) {
        // The suggestion is never silently adopted (D2): an untouched
        // suggestion is not a bind the operator chose.
        setError(l10n.getString('settings-local-api-lan-bind-required'));
        return;
      }
      setBusy(true);
      setError(null);
      try {
        const s = await updateLocalApiLanConfigScoped(sessionToken, {
          enabled,
          // Toggling off preserves the stored bind; an explicit
          // Save of a cleared field clears it.
          bind: bind || (preserveBind ? (status.bind ?? null) : null),
          port,
        });
        applyStatus(s, true);
        addToast({
          message: l10n.getString('settings-local-api-lan-saved'),
          type: 'success',
        });
      } catch (err) {
        setError(
          lanErrorMessage(err, l10n.getString('settings-local-api-lan-save-failed')),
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
      if (!sessionToken) return;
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
          lanErrorMessage(err, l10n.getString('settings-local-api-lan-rotate-failed')),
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
      if (!sessionToken) return;
      setBusy(true);
      setError(null);
      try {
        setCert(await exportLocalApiLanCertScoped(sessionToken));
        // Export may have generated the identity; re-read so the
        // fingerprint above and the PEM below are the same pair.
        void refresh();
      } catch (err) {
        setError(
          lanErrorMessage(err, l10n.getString('settings-local-api-lan-cert-failed')),
        );
      } finally {
        setBusy(false);
      }
    }
  };

  const dirty =
    status !== null &&
    (bindDraft.trim() !== (status.bind ?? '') || portDraft !== String(status.port));
  const expiryKey =
    status?.certExpiryState === 'warning90'
      ? 'settings-local-api-lan-expiry-warning-90'
      : status?.certExpiryState === 'warning30'
        ? 'settings-local-api-lan-expiry-warning-30'
        : status?.certExpiryState === 'expired'
          ? 'settings-local-api-lan-expiry-expired'
          : null;

  return (
    <div data-testid="local-api-lan-panel">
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
          {loadFailed && !status && (
            <p className="settings-hint settings-hint--error" role="alert" data-testid="local-api-lan-load-failed">
              <Localized id="settings-local-api-lan-load-failed">
                <span>Could not load the LAN status.</span>
              </Localized>
            </p>
          )}
          {status?.tierAccess === 'none' && (
            <p className="settings-hint" data-testid="local-api-lan-tier-refusal">
              {status.tierRefusal ?? l10n.getString('settings-local-api-lan-tier-free')}
            </p>
          )}
          {status?.tierAccess === 'read' && (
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

      {status && (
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
                    onChange={(e) => void save(e.target.checked, !e.target.checked)}
                  />
                  <span className="settings-toggle-slider" />
                </span>
              </label>
            </span>
          </div>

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
                  onChange={(e) => {
                    editedRef.current = true;
                    setBindDraft(e.target.value);
                  }}
                />
                {dirty && (
                  <Button
                    variant="ghost"
                    loading={busy}
                    onClick={() => void save(status.enabled)}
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
                    onClick={() => {
                      editedRef.current = true;
                      setBindDraft(status.suggestedBind ?? '');
                      setError(null);
                    }}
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
                onChange={(e) => {
                  editedRef.current = true;
                  setPortDraft(e.target.value);
                }}
              />
            </span>
          </div>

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

          <div className="settings-field settings-field--horizontal">
            <span className="settings-label">
              <Localized id="settings-local-api-lan-cert-export">
                <span>Show certificate (PEM)</span>
              </Localized>
            </span>
            <span className="settings-field-input-wrap">
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                <Button variant="ghost" loading={busy} onClick={() => void onExportCert()}>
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
                    <Button variant="ghost" loading={rotating} onClick={() => void onRotate()}>
                      <Localized id="settings-local-api-lan-rotate-confirm">
                        <span>Confirm rotate certificate</span>
                      </Localized>
                    </Button>
                    <Button
                      variant="ghost"
                      disabled={rotating}
                      onClick={() => setConfirmRotate(false)}
                    >
                      <Localized id="settings-local-api-lan-rotate-cancel">
                        <span>Cancel</span>
                      </Localized>
                    </Button>
                  </div>
                </>
              ) : (
                <Button variant="ghost" disabled={busy || rotating} onClick={() => setConfirmRotate(true)}>
                  <Localized id="settings-local-api-lan-rotate">
                    <span>Rotate certificate</span>
                  </Localized>
                </Button>
              )}
            </span>
          </div>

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
        </>
      )}
    </div>
  );
}

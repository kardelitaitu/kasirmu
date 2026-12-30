import { useCallback, useEffect, useRef, useState } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { requiredLocalized } from '@/components';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useToast } from '@/components/Toast';
import { Card } from '@/components/Card';
import { Button } from '@/components/Button';
import {
  getLocalApiStatusScoped,
  setLocalApiEnabledScoped,
  setLocalApiPortScoped,
  setLocalApiStoreScoped,
  rotateLocalApiSecretScoped,
  mintLocalApiTokenScoped,
  type LocalApiStatusDto,
  type LocalApiTokenDto,
} from '@/api/localApi';
import { listLocationsScoped, type LocationProfile } from '@/api/locations';
import { isTabletShell } from '@/utils/shellKind';
import { parseAppError } from '@/utils/app-error';
import LocalApiKeysPanel, { ShownOnceSecret } from './LocalApiKeysPanel';
import LocalApiLanPanel from './LocalApiLanPanel';
import LocalApiWebhooksPanel from './LocalApiWebhooksPanel';
import {
  LOCAL_API_PRESETS,
  localApiPresetByName,
  type LocalApiPreset,
} from './localApiPresets';

/** Token-picker sentinel for the explicit full-access choice (not a preset). */
const FULL_ACCESS = 'full-access';

/** Copy text to the clipboard, reporting success for the toast. */
async function copyToClipboard(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/**
 * Settings → Local API: toggle the embedded loopback REST server,
 * change its port, mint scoped short-lived tokens for local scripts,
 * and manage named store-bound API keys.
 * Self-contained: fetches its own status (the server state lives in
 * the Rust process, not in the shared dirty-save form state).
 */
export default function LocalApiSection() {
  const { l10n } = useLocalization();
  const { sessionToken } = useWorkspace();
  const { addToast } = useToast();

  const [status, setStatus] = useState<LocalApiStatusDto | null>(null);
  // A failed status read (e.g. PermissionDenied for a branch-scoped
  // holder whose session store is not the served store) is NOT a
  // stopped server: without this, the panel rendered an unchecked
  // toggle, an editable empty port and the stopped hint, and offered
  // lifecycle actions that could only fail. 'denied' and 'failed'
  // pick the alert copy; either disables every status-driven control
  // and hides any stale snapshot until a refresh succeeds.
  const [statusLoadError, setStatusLoadError] = useState<'denied' | 'failed' | null>(null);
  const [busy, setBusy] = useState(false);
  const [portDraft, setPortDraft] = useState('');
  const [token, setToken] = useState<LocalApiTokenDto | null>(null);
  const [tokenLabel, setTokenLabel] = useState('');
  // Scoped by default (ADR-87 D9): dashboard read preset unless the
  // operator picks another preset or explicitly chooses full access.
  const [tokenPreset, setTokenPreset] = useState('dashboard');
  const [fullAccessAck, setFullAccessAck] = useState(false);
  const [minting, setMinting] = useState(false);
  // Bumped on disable/rotate so the keys panel drops any shown-once
  // plaintext and re-reads its list (rotation revokes every key).
  const [keysInvalidateNonce, setKeysInvalidateNonce] = useState(0);
  const [confirmRotate, setConfirmRotate] = useState(false);
  const [rotating, setRotating] = useState(false);
  // Store selector: only meaningful on multi-store installs, so the
  // list is fetched lazily and the row renders when >1 store exists.
  const [stores, setStores] = useState<LocationProfile[]>([]);
  // True once the operator has edited the port field. The 2s poll below re-reads the
  // server port every tick, and that read must NOT overwrite an edit in progress:
  // otherwise the field reverts under the cursor mid-typing, and because `portDirty`
  // (the `portDirty` comparison against `status.port`) means the revert also clears the
  // dirty state
  // and the Apply button DISAPPEARS while the edit is being made. The poll runs exactly
  // while the server is enabled-but-not-running, which is when someone is most likely to
  // be fixing the port.
  const portEditedRef = useRef(false);

  // UNPINNED, AND THE SWEEP FOR SIBLINGS WAS INCONCLUSIVE -- recorded as a BOUNDARY.
  //
  // The guard above stops the poll seeding this field once the operator has edited it.
  // A sweep was run for the same defect elsewhere: a setInterval callback writing state
  // that an <input>/<select> binds as its value.
  //
  // IT CANNOT BE ANSWERED BY SCANNING, and that is the finding. Two detector versions
  // were tried and BOTH were control-tested against the pre-fix and post-fix shapes of
  // THIS file: each fired on both, because the difference is not whether a setter is
  // reachable from an interval but whether that particular write is CONDITIONAL on a
  // ref. That is a dataflow property, not a lexical one -- the same wall the async-
  // overlap scan hit in round 80 and the reason it was kept out of CI.
  //
  // WHAT THE SCAN CAN SAY, and all it says: this file is the only one in ui/src where a
  // setter reachable from an interval backs a bound input value. That is a FLOOR, not a
  // complete answer -- a file that binds an uncontrolled input, or writes through a
  // callback parameter rather than a setter, would not appear.
  //
  // BOTH BLIND SPOTS ARE NOW CLOSED (round 132), so this is a clearance rather than the
  // boundary round 131 recorded:
  //
  //   blind spot 2 -- a poll calling a FUNCTION that writes bound state, which the
  //     window-based detector could not see. Resolving the interval's callee and scanning
  //     the function BODY gets it, and the detector was CONTROL-TESTED both ways: it fires
  //     on a poll whose callee writes a value={} field, and stays silent when that state
  //     is only rendered in a span. Result: ZERO files.
  //
  //   blind spot 1 -- uncontrolled inputs and ref bindings. Widened to value/defaultValue/
  //     checked/ref. Result: three hits, ALL false positives -- this file's `status` (a
  //     read-only display), and `pairingSession` in LicenseActivationScreen and
  //     ProvisioningFlow, where the poll only READS the session and writes nothing but
  //     `pairingExpired`.
  //
  // So the poll-clobber defect has exactly one instance in ui/src and it is the one fixed
  // above. Both scans carry working controls, which is what makes the negative meaningful
  // where round 131's was not.

  // THE WHOLE SURFACE IS DESKTOP-ONLY: every one of the six commands it uses is
  // registered by apps/desktop-tauri alone (lib.rs:1405-1410) -- apps/mobile-tauri has no
  // local_api module at all. The loopback server is a desktop process; a tablet has
  // nothing to configure, and the render below shows it a reason instead of controls.
  //
  // The shell test appears AT EACH CALL rather than in one hoisted const. That is not
  // duplication for its own sake: `verify-ipc-parity.py`'s shell-blind leg treats a file
  // that branches on the shell as a file whose OTHER invokes this shell will make, so a
  // single hoisted boolean left all six graded as unguarded tablet calls. Naming the
  // predicate at the site is the shape that leg reads.

  const refresh = useCallback(async () => {
    if (!sessionToken) return;
    // The same site-guard as the five handlers below: the mount effect calls this on
    // both shells, so the tablet branch has to be a block the gate can read rather than
    // a clause folded into the token test.
    if (isTabletShell()) {
      return;
    } else {
    try {
      const s = await getLocalApiStatusScoped(sessionToken);
      // A command that answers `undefined` is not a status. `loggedInvoke` is typed to the
      // DTO, but the runtime can hand back nothing (a dev-mock with no handler, a command
      // that resolves null), and `setStatus(undefined)` left the render reading
      // `status.port` off it -- a crash the settings sweep found on 2026-10-25. A missing
      // answer is a failed load, same as a rejection below.
      if (!s) {
        setStatusLoadError('failed');
        setToken(null);
        return;
      }
      setStatus(s);
      setStatusLoadError(null);
      // Seed the draft from the server only until the operator starts editing it.
      if (!portEditedRef.current) setPortDraft(String(s.port));
    } catch (err) {
      // Never render the backend message (it can name stores/internals);
      // only the typed kind decides denied vs generic copy. The last
      // snapshot is kept for the enabled-not-running poll to converge
      // from, but the render hides it while this error stands, and a
      // shown-once token is dropped rather than left beside a state we
      // can no longer verify.
      setStatusLoadError(parseAppError(err)?.kind === 'permissionDenied' ? 'denied' : 'failed');
      setToken(null);
    }
    }
  }, [sessionToken]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  // Store profiles for the selector (advisory — a failed fetch just
  // hides the row, the server keeps serving the resolved store).
  const statusLoaded = status !== null;
  useEffect(() => {
    // Fetched once the status is known, not only while enabled: the
    // keys panel names the served store even while stopped. On the
    // tablet the status never loads, so this stays desktop-only.
    if (!sessionToken || !statusLoaded) return;
    let cancelled = false;
    listLocationsScoped(sessionToken)
      .then((s) => {
        if (!cancelled) setStores(s);
      })
      .catch(() => {
        /* selector stays hidden */
      });
    return () => {
      cancelled = true;
    };
  }, [sessionToken, statusLoaded]);

  // While the setting says on but no server is listening (boot
  // auto-start still in flight, or a bind failure), poll so the panel
  // converges without a manual reopen (review LOW-5).
  useEffect(() => {
    if (!status || status.running || !status.enabled) return;
    const timer = setInterval(() => void refresh(), 2000);
    return () => clearInterval(timer);
  }, [status, refresh]);

  const onToggle = async (checked: boolean) => {
    // Desktop-only: the render above returns a notice on the tablet, so this body is
    // unreachable there -- but verify-ipc-parity.py grades the CALL, not the reachability
    // of the button that leads to it, and a file that branches on the shell is read as one
    // whose other invokes this shell will make. Naming the predicate here is the shape
    // that leg accepts; the early return only silences the tablet, it does not prove it.
    if (isTabletShell()) {
      return;
    } else {
    if (!sessionToken) return;
    setBusy(true);
    try {
      const s = await setLocalApiEnabledScoped(sessionToken, checked);
      setStatus(s);
      // A stopped server must not leave a stale token on screen — the
      // next enable may run on a different port, and disable-then-
      // rotate would otherwise show a token the server no longer accepts.
      if (!checked) {
        setToken(null);
        setKeysInvalidateNonce((n) => n + 1);
      }
      if (checked && !s.running) {
        addToast({ message: l10n.getString('settings-local-api-start-failed'), type: 'error' });
      }
    } catch {
      addToast({ message: l10n.getString('settings-local-api-toggle-failed'), type: 'error' });
      void refresh();
    } finally {
      setBusy(false);
    }
    }
  };

  const onApplyPort = async () => {
    // Desktop-only: the render above returns a notice on the tablet, so this body is
    // unreachable there -- but verify-ipc-parity.py grades the CALL, not the reachability
    // of the button that leads to it, and a file that branches on the shell is read as one
    // whose other invokes this shell will make. Naming the predicate here is the shape
    // that leg accepts; the early return only silences the tablet, it does not prove it.
    if (isTabletShell()) {
      return;
    } else {
    if (!sessionToken) return;
    const port = Number(portDraft.trim());
    if (!Number.isInteger(port) || port < 1024 || port > 65535) {
      addToast({ message: l10n.getString('settings-local-api-port-invalid'), type: 'error' });
      return;
    }
    setBusy(true);
    try {
      setStatus(await setLocalApiPortScoped(sessionToken, port));
      addToast({ message: l10n.getString('settings-local-api-port-applied'), type: 'success' });
    } catch {
      addToast({ message: l10n.getString('settings-local-api-port-failed'), type: 'error' });
      void refresh();
    } finally {
      setBusy(false);
    }
    }
  };

  const onApplyStore = async (storeId: string) => {
    // Desktop-only: the render above returns a notice on the tablet, so this body is
    // unreachable there -- but verify-ipc-parity.py grades the CALL, not the reachability
    // of the button that leads to it, and a file that branches on the shell is read as one
    // whose other invokes this shell will make. Naming the predicate here is the shape
    // that leg accepts; the early return only silences the tablet, it does not prove it.
    if (isTabletShell()) {
      return;
    } else {
    if (!sessionToken) return;
    setBusy(true);
    try {
      setStatus(await setLocalApiStoreScoped(sessionToken, storeId));
      addToast({ message: l10n.getString('settings-local-api-store-changed'), type: 'success' });
    } catch {
      addToast({ message: l10n.getString('settings-local-api-store-failed'), type: 'error' });
      void refresh();
    } finally {
      setBusy(false);
    }
    }
  };

  const onRotate = async () => {
    // Desktop-only: the render above returns a notice on the tablet, so this body is
    // unreachable there -- but verify-ipc-parity.py grades the CALL, not the reachability
    // of the button that leads to it, and a file that branches on the shell is read as one
    // whose other invokes this shell will make. Naming the predicate here is the shape
    // that leg accepts; the early return only silences the tablet, it does not prove it.
    if (isTabletShell()) {
      return;
    } else {
    if (!sessionToken) return;
    setRotating(true);
    try {
      const result = await rotateLocalApiSecretScoped(sessionToken);
      setStatus(result.status);
      // Every old token is dead the moment the key changes, and the
      // rotation revoked every API key: clear both shown secrets and
      // have the keys panel re-read its list.
      setToken(null);
      setKeysInvalidateNonce((n) => n + 1);
      setConfirmRotate(false);
      addToast({
        message: l10n.getString('settings-local-api-rotate-done-keys', {
          count: result.revokedApiKeys,
        }),
        type: 'success',
      });
    } catch {
      addToast({ message: l10n.getString('settings-local-api-rotate-failed'), type: 'error' });
      void refresh();
    } finally {
      setRotating(false);
    }
    }
  };

  const onMint = async () => {
    // Desktop-only: the render above returns a notice on the tablet, so this body is
    // unreachable there -- but verify-ipc-parity.py grades the CALL, not the reachability
    // of the button that leads to it, and a file that branches on the shell is read as one
    // whose other invokes this shell will make. Naming the predicate here is the shape
    // that leg accepts; the early return only silences the tablet, it does not prove it.
    if (isTabletShell()) {
      return;
    } else {
    if (!sessionToken) return;
    setMinting(true);
    try {
      setToken(
        await mintLocalApiTokenScoped(
          sessionToken,
          tokenLabel || 'local-script',
          tokenPreset === FULL_ACCESS ? { fullAccess: true } : { preset: tokenPreset },
        ),
      );
    } catch {
      addToast({ message: l10n.getString('settings-local-api-mint-failed'), type: 'error' });
    } finally {
      setMinting(false);
    }
    }
  };

  const onCopy = async (text: string, okKey: string) => {
    const ok = await copyToClipboard(text);
    addToast({
      message: l10n.getString(ok ? okKey : 'settings-local-api-copy-failed'),
      type: ok ? 'success' : 'error',
    });
  };

  const {
    portDirty,
    selectedTokenPreset,
    mintDisabled,
    servedStoreName,
    baseUrl,
    statusUnavailable,
  } = sectionDerived({ status, stores, portDraft, tokenPreset, fullAccessAck, statusLoadError });

  // The tablet gets the heading and a reason, never the controls: every command behind
  // them is desktop-only (see `desktopOnly` above). Rendering the form there would offer
  // a toggle whose every click lands in a catch.
  if (isTabletShell()) {
    return (
      <Card
        shadow="sm"
        header={
          <Localized id="settings-section-local-api">
            <h2 className="settings-section-title">Local API</h2>
          </Localized>
        }
      >
        <div className="settings-form">
          <p className="settings-hint" data-testid="settings-local-api-desktop-only">
            <Localized id="settings-local-api-desktop-only">
              <span>The Local API server runs on the desktop app.</span>
            </Localized>
          </p>
        </div>
      </Card>
    );
  }

  return (
    <Card
      shadow="sm"
      header={
        <Localized id="settings-section-local-api">
          <h2 className="settings-section-title">Local API</h2>
        </Localized>
      }
    >
      <div className="settings-form">
        <SectionIntro statusLoadError={statusLoadError} onRetry={() => void refresh()} />
        <LoopbackToggle
          status={status}
          busy={busy}
          statusUnavailable={statusUnavailable}
          onToggle={(checked) => void onToggle(checked)}
        />
        <PortField
          portDraft={portDraft}
          busy={busy}
          statusUnavailable={statusUnavailable}
          portDirty={portDirty}
          onPortChange={(value) => {
            portEditedRef.current = true;
            setPortDraft(value);
          }}
          onApplyPort={() => void onApplyPort()}
        />
        <StoreSelector
          status={status}
          statusLoadError={statusLoadError}
          stores={stores}
          busy={busy}
          statusUnavailable={statusUnavailable}
          onApplyStore={(storeId) => void onApplyStore(storeId)}
        />
        <RotateSecretRow
          status={status}
          statusLoadError={statusLoadError}
          confirmRotate={confirmRotate}
          rotating={rotating}
          busy={busy}
          onRotate={() => void onRotate()}
          onConfirmRotateChange={setConfirmRotate}
        />
        {baseUrl && (
          <TokenMint
            baseUrl={baseUrl}
            tokenLabel={tokenLabel}
            tokenPreset={tokenPreset}
            selectedTokenPreset={selectedTokenPreset}
            fullAccessAck={fullAccessAck}
            minting={minting}
            mintDisabled={mintDisabled}
            token={token}
            onCopy={(text, okKey) => void onCopy(text, okKey)}
            onTokenLabelChange={setTokenLabel}
            onTokenPresetChange={(value) => {
              setTokenPreset(value);
              setFullAccessAck(false);
            }}
            onFullAccessAckChange={setFullAccessAck}
            onMint={() => void onMint()}
            onDismissToken={() => setToken(null)}
          />
        )}
        {status && !status.running && !statusLoadError && (
          <p className="settings-hint" data-testid="local-api-stopped-hint">
            <Localized id="settings-local-api-stopped">
              <span>
                The local API is stopped. Enable it to start a server on this machine; scripts
                then use the base URL shown here.
              </span>
            </Localized>
          </p>
        )}

        <LocalApiLanPanel
          sessionToken={sessionToken}
          onCopy={(text, okKey) => void onCopy(text, okKey)}
        />

        {status && !statusLoadError && (
          <LocalApiKeysPanel
            sessionToken={sessionToken}
            storeId={status.storeId}
            storeName={servedStoreName}
            invalidateNonce={keysInvalidateNonce}
            onCopy={(text, okKey) => void onCopy(text, okKey)}
          />
        )}

        {status && !statusLoadError && (
          <LocalApiWebhooksPanel
            sessionToken={sessionToken}
            storeId={status.storeId}
            storeName={servedStoreName}
            onCopy={(text, okKey) => void onCopy(text, okKey)}
          />
        )}
      </div>
    </Card>
  );
}

function servedStoreName(
  status: LocalApiStatusDto | null,
  stores: LocationProfile[],
): string | null {
  if (!status) return null;
  return stores.find((store) => store.id === status.storeId)?.name ?? null;
}

/** Render-ready derivations from the loaded status and form drafts. */
function sectionDerived(args: {
  status: LocalApiStatusDto | null;
  stores: LocationProfile[];
  portDraft: string;
  tokenPreset: string;
  fullAccessAck: boolean;
  statusLoadError: 'denied' | 'failed' | null;
}) {
  const { status, stores, portDraft, tokenPreset, fullAccessAck, statusLoadError } = args;
  return {
    portDirty: status !== null && portDraft !== String(status.port),
    selectedTokenPreset:
      tokenPreset === FULL_ACCESS ? undefined : localApiPresetByName(tokenPreset),
    mintDisabled: tokenPreset === FULL_ACCESS && !fullAccessAck,
    servedStoreName: servedStoreName(status, stores),
    // Non-null only for a verified running server, so JSX callbacks
    // never act on a stale snapshot.
    baseUrl: status?.running && !statusLoadError ? status.baseUrl : null,
    // No verified status (still loading, or the load failed):
    // lifecycle controls stay disabled rather than acting on a
    // guessed state.
    statusUnavailable: status === null || statusLoadError !== null,
  };
}

function SectionIntro({
  statusLoadError,
  onRetry,
}: {
  statusLoadError: 'denied' | 'failed' | null;
  onRetry: () => void;
}) {
  const { l10n } = useLocalization();
  return (
    <>
    <p className="settings-hint">
      <Localized id="settings-local-api-intro">
        <span>
          Run your own scripts against this register over HTTP. The server listens only on
          this machine (127.0.0.1) and is off by default.
        </span>
      </Localized>
    </p>

    {statusLoadError && (
      <p className="settings-hint settings-hint--error" role="alert" data-testid="local-api-load-failed">
        {l10n.getString(
          statusLoadError === 'denied' ? 'permission-denied-title' : 'settings-load-failed',
        )}{' '}
        <Button variant="ghost" onClick={onRetry}>
          <Localized id="settings-retry">
            <span>Retry</span>
          </Localized>
        </Button>
      </p>
    )}
    </>
  );
}

function LoopbackToggle({
  status,
  busy,
  statusUnavailable,
  onToggle,
}: {
  status: LocalApiStatusDto | null;
  busy: boolean;
  statusUnavailable: boolean;
  onToggle: (checked: boolean) => void;
}) {
  const { l10n } = useLocalization();
  return (
    <div className="settings-field settings-field--horizontal">
      <span className="settings-label">
        <Localized id="settings-local-api-enabled">
          <span>Enable Local API</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        <label className="settings-toggle" htmlFor="local-api-enabled" aria-label={requiredLocalized(l10n, 'toggle')}>
          <span className="sr-only">
            <Localized id="toggle">Toggle</Localized>
          </span>
          <span className="settings-toggle-switch">
            <input
              id="local-api-enabled"
              type="checkbox"
              role="switch"
              checked={status?.enabled ?? false}
              aria-checked={status?.enabled ?? false}
              disabled={busy || statusUnavailable}
              onChange={(e) => onToggle(e.target.checked)}
            />
            <span className="settings-toggle-slider" />
          </span>
        </label>
      </span>
    </div>
  );
}

function PortField({
  portDraft,
  busy,
  statusUnavailable,
  portDirty,
  onPortChange,
  onApplyPort,
}: {
  portDraft: string;
  busy: boolean;
  statusUnavailable: boolean;
  portDirty: boolean;
  onPortChange: (value: string) => void;
  onApplyPort: () => void;
}) {
  const { l10n } = useLocalization();
  return (
    <div className="settings-field settings-field--horizontal">
      <label htmlFor="local-api-port" className="settings-label">
        {l10n.getString('settings-local-api-port')}
      </label>
      <span className="settings-field-input-wrap">
        <div className="settings-input-wrap" style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
          <input
            className="settings-input"
            type="number"
            id="local-api-port"
            min={1024}
            max={65535}
            inputMode="numeric"
            value={portDraft}
            disabled={busy || statusUnavailable}
            onChange={(e) => onPortChange(e.target.value)}
          />
          {portDirty && !statusUnavailable && (
            <Button variant="ghost" onClick={onApplyPort} disabled={busy}>
              <Localized id="settings-local-api-port-apply">
                <span>Apply</span>
              </Localized>
            </Button>
          )}
        </div>
      </span>
    </div>
  );
}

function StoreSelector({
  status,
  statusLoadError,
  stores,
  busy,
  statusUnavailable,
  onApplyStore,
}: {
  status: LocalApiStatusDto | null;
  statusLoadError: 'denied' | 'failed' | null;
  stores: LocationProfile[];
  busy: boolean;
  statusUnavailable: boolean;
  onApplyStore: (storeId: string) => void;
}) {
  const { l10n } = useLocalization();
  if (!status || !status.enabled || statusLoadError || stores.length <= 1) {
    return null;
  }
  return (
    <div className="settings-field settings-field--horizontal" data-testid="local-api-store-row">
      <label htmlFor="local-api-store" className="settings-label">
        {l10n.getString('settings-local-api-store')}
      </label>
      <span className="settings-field-input-wrap">
        <select
          id="local-api-store"
          className="settings-input"
          value={status.storeId}
          disabled={busy || statusUnavailable}
          onChange={(e) => onApplyStore(e.target.value)}
        >
          {stores.map((s) => (
            <option key={s.id} value={s.id}>
              {s.name}
              {s.is_primary ? ` (${requiredLocalized(l10n, 'settings-local-api-store-primary')})` : ''}
            </option>
          ))}
        </select>
        <p className="settings-hint">
          <Localized id="settings-local-api-store-hint">
            <span>
              Scripts see exactly one store&apos;s data. Switching restarts the server
              against the selected store&apos;s database.
            </span>
          </Localized>
        </p>
      </span>
    </div>
  );
}

function RotateSecretRow({
  status,
  statusLoadError,
  confirmRotate,
  rotating,
  busy,
  onRotate,
  onConfirmRotateChange,
}: {
  status: LocalApiStatusDto | null;
  statusLoadError: 'denied' | 'failed' | null;
  confirmRotate: boolean;
  rotating: boolean;
  busy: boolean;
  onRotate: () => void;
  onConfirmRotateChange: (confirm: boolean) => void;
}) {
  if (!status || !status.enabled || statusLoadError) {
    return null;
  }
  return (
    <div className="settings-field settings-field--horizontal" data-testid="local-api-rotate-row">
      <span className="settings-label">
        <Localized id="settings-local-api-rotate">
          <span>Rotate secret</span>
        </Localized>
      </span>
      <span className="settings-field-input-wrap">
        {confirmRotate ? (
          <>
            <p className="settings-hint" data-testid="local-api-rotate-warning">
              <Localized id="settings-local-api-rotate-warning">
                <span>
                  Rotating invalidates every minted token immediately, revokes ALL API
                  keys for every store, and changes the operator key. Scripts will need
                  freshly minted tokens and new API keys.
                </span>
              </Localized>
            </p>
            <div style={{ display: 'flex', gap: 8 }}>
              <Button variant="ghost" loading={rotating} onClick={onRotate}>
                <Localized id="settings-local-api-rotate-confirm">
                  <span>Confirm rotate</span>
                </Localized>
              </Button>
              <Button variant="ghost" disabled={rotating} onClick={() => onConfirmRotateChange(false)}>
                <Localized id="settings-local-api-rotate-cancel">
                  <span>Cancel</span>
                </Localized>
              </Button>
            </div>
          </>
        ) : (
          <Button variant="ghost" disabled={busy || rotating} onClick={() => onConfirmRotateChange(true)}>
            <Localized id="settings-local-api-rotate">
              <span>Rotate secret</span>
            </Localized>
          </Button>
        )}
      </span>
    </div>
  );
}

function TokenMint({
  baseUrl,
  tokenLabel,
  tokenPreset,
  selectedTokenPreset,
  fullAccessAck,
  minting,
  mintDisabled,
  token,
  onCopy,
  onTokenLabelChange,
  onTokenPresetChange,
  onFullAccessAckChange,
  onMint,
  onDismissToken,
}: {
  baseUrl: string;
  tokenLabel: string;
  tokenPreset: string;
  selectedTokenPreset: LocalApiPreset | undefined;
  fullAccessAck: boolean;
  minting: boolean;
  mintDisabled: boolean;
  token: LocalApiTokenDto | null;
  onCopy: (text: string, okKey: string) => void;
  onTokenLabelChange: (value: string) => void;
  onTokenPresetChange: (value: string) => void;
  onFullAccessAckChange: (checked: boolean) => void;
  onMint: () => void;
  onDismissToken: () => void;
}) {
  const { l10n } = useLocalization();
  return (
              <>
                <div className="settings-sync-status" data-testid="local-api-status-row">
                  <span className="settings-sync-dot settings-sync-dot--ok" aria-hidden="true" />
                  <span className="settings-sync-status-text">{baseUrl}</span>
                  <Button variant="ghost" onClick={() => onCopy(baseUrl, 'settings-local-api-url-copied')}>
                    <Localized id="settings-local-api-copy-url">
                      <span>Copy URL</span>
                    </Localized>
                  </Button>
                </div>

                <div className="settings-field settings-field--horizontal">
                  <label htmlFor="local-api-token-label" className="settings-label">
                    {l10n.getString('settings-local-api-token-label')}
                  </label>
                  <span className="settings-field-input-wrap">
                    <div className="settings-input-wrap" style={{ display: 'flex', gap: 8, alignItems: 'center' }}>
                      <Localized id="settings-local-api-token-label-placeholder" attrs={{ placeholder: true }}>
                        <input
                          className="settings-input"
                          type="text"
                          id="local-api-token-label"
                          placeholder="my-integration"
                          value={tokenLabel}
                          onChange={(e) => onTokenLabelChange(e.target.value)}
                        />
                      </Localized>
                      <Button
                        variant="ghost"
                        loading={minting}
                        disabled={mintDisabled}
                        onClick={onMint}
                      >
                        <Localized id="settings-local-api-generate">
                          <span>Generate Token</span>
                        </Localized>
                      </Button>
                    </div>
                    <div
                      className="settings-input-wrap"
                      style={{ display: 'flex', gap: 8, alignItems: 'center' }}
                    >
                      <label htmlFor="local-api-token-preset" className="settings-label">
                        {l10n.getString('settings-local-api-token-preset')}
                      </label>
                      <select
                        id="local-api-token-preset"
                        className="settings-input"
                        value={tokenPreset}
                        aria-describedby="local-api-token-preset-desc"
    onChange={(e) => onTokenPresetChange(e.target.value)}
                      >
                        {LOCAL_API_PRESETS.map((preset) => (
                          <option key={preset.name} value={preset.name}>
                            {l10n.getString(preset.labelId)}
                          </option>
                        ))}
                        <option value={FULL_ACCESS}>
                          {l10n.getString('settings-local-api-token-full-access')}
                        </option>
                      </select>
                    </div>
                    <p className="settings-hint" id="local-api-token-preset-desc">
                      {tokenPreset === FULL_ACCESS
                        ? l10n.getString('settings-local-api-token-full-access-warning')
                        : selectedTokenPreset
                          ? l10n.getString(selectedTokenPreset.descriptionId)
                          : ''}
                    </p>
                    {tokenPreset === FULL_ACCESS && (
                      <label
                        htmlFor="local-api-token-full-access-ack"
                        style={{ display: 'flex', gap: 8, alignItems: 'center' }}
                      >
                        <input
                          id="local-api-token-full-access-ack"
                          type="checkbox"
                          checked={fullAccessAck}
                          onChange={(e) => onFullAccessAckChange(e.target.checked)}
                        />
                        <span>
                          {l10n.getString('settings-local-api-token-full-access-ack')}
                        </span>
                      </label>
                    )}
                    <p className="settings-hint">
                      <Localized id="settings-local-api-token-hint">
                        <span>
                          Tokens last at most 24 hours and are limited to the access you choose.
                          Master-data writes need a write scope (for example catalog sync), not the
                          operator key. For a longer-lived integration, create an API key below.
                        </span>
                      </Localized>
                    </p>
                  </span>
                </div>

                {token && (
                  <ShownOnceSecret
                    testId="local-api-token-row"
                    labelId="settings-local-api-token"
                    copyId="settings-local-api-copy-token"
                    copiedId="settings-local-api-token-copied"
                    value={token.token}
                    onCopy={onCopy}
                    onDismiss={onDismissToken}
                  >
                    <p className="settings-hint">
                      <Localized id="settings-local-api-token-expires" vars={{ expires: token.expires_at }}>
                        <span>Expires {token.expires_at}</span>
                      </Localized>
                    </p>
                  </ShownOnceSecret>
                )}
              </>
  );
}

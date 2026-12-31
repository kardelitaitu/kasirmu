import { useState, useEffect, useCallback, useRef, useContext } from 'react';
import { LocaleContext } from '@/i18n/locale-context';
import { WEBSITE_ORIGIN, openExternalUrl } from '@/api/browser';
import { Localized, useLocalization } from '@fluent/react';
import { l10nErrorMessage } from '@/utils/app-error';
import { Button } from '@/components/Button';
import { Modal } from '@/components/Modal';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { formatDisplayVersion } from '@/build-id';
import {
  checkAppUpdate,
  startApkDownload,
  prepareAndLaunchUpdate,
  type UpdateCheckResult,
  type DownloadProgressPayload,
} from '@/api/updater';
import { pendingOfflineCountScoped, retryOfflineSyncScoped } from '@/api/offline';
import { isTabletShell } from '@/utils/shellKind';
import { compareVersions, knownVersion } from '@/utils/updater-manifest';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import './UpdateSettingsCard.css';

type UpdateStep =
  | 'idle'
  | 'checking'
  | 'up_to_date'
  | 'available'
  | 'downloading'
  | 'ready'
  | 'installing'
  | 'installer_open'
  | 'error';

interface DownloadState {
  percentage: number;
  speedMb: string;
  etaSeconds: number;
  receivedMb: string;
  totalMb: string;
}

function formatBytes(bytes?: number | null): string {
  if (!bytes || bytes <= 0) return '0 MB';
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Whether Android will let this app install a package, asked of the bridge.
 *
 * Defaults to ALLOWED when the bridge (or the whole window) is absent: browser,
 * unit tests and the desktop shell have no installer to guard, and a permission
 * prompt for a question that cannot be answered is worse than the optimistic
 * default. A throwing bridge is treated the same way -- the install attempt
 * itself still reports a real refusal through `launchPackageInstaller`'s
 * boolean.
 */
function readInstallPermission(): boolean {
  if (typeof window === 'undefined' || !window.__kasirmuNative?.canRequestPackageInstalls) {
    return true;
  }
  try {
    return window.__kasirmuNative.canRequestPackageInstalls();
  } catch {
    return true;
  }
}

type UpdateCardL10n = ReturnType<typeof useLocalization>['l10n'];

// skipcq: JS-0067 -- ES module scope, not the global scope
function UpdateEarlyStates({ step, updateInfo, handleCheckUpdate, handleDownloadFromWebsite }: {
  step: UpdateStep;
  updateInfo: UpdateCheckResult | null;
  handleCheckUpdate: () => void;
  handleDownloadFromWebsite: () => void;
}) {
  return (
    <>
  {step === 'idle' && (
    <div className="update-state-box">
      <Button
        variant="primary"
        onClick={handleCheckUpdate}
        data-testid="updater-check-btn"
      >
        <Localized id="settings-updater-check-btn">Check for Updates</Localized>
      </Button>
    </div>
  )}

  {step === 'checking' && (
    <div className="update-state-box update-state-box--loading">
      <div className="update-spinner" aria-hidden="true" />
      <p>
        <Localized id="settings-updater-checking">Checking for updates…</Localized>
      </p>
    </div>
  )}

  {step === 'up_to_date' &&
    (updateInfo?.belowMinSupported || updateInfo?.releaseWithoutAsset) && (
    // No newer release than this build, yet there is still a reason the
    // operator must act. Two independent facts can hold here, and they can
    // hold TOGETHER:
    //
    //   * `belowMinSupported` — the manifest's floor is above this build.
    //   * `releaseWithoutAsset` — a newer release exists but carries no
    //     build for this tablet's ABI, which is why `updateAvailable` came
    //     back false.
    //
    // They used to be two sibling branches, each with the same warning box
    // and the same action row. A release that raises its floor AND ships
    // only the other ABI satisfies both, so the card rendered two stacked
    // warnings with two identical primary buttons — and two elements
    // carrying `data-testid="updater-download-website-btn"`, which is not
    // just noise: a duplicate testid makes the screen untestable by that
    // handle. One box now, and the sentence is chosen for the combination.
    //
    // "Up to date" is never the answer here. It was literally false in
    // both cases, and it is the one sentence that stops an operator
    // looking for a download.
    <div className="update-state-box update-state-box--error" role="alert">
      <div className="update-status-icon" aria-hidden="true">⚠️</div>
      <p className="update-status-message">
        {/* ONE sentence, chosen by priority, never both. Each of these
            two messages already ends with the same remedy ("download from
            the website and install it over this app"), so rendering both
            printed that instruction twice. The release-without-a-device-build
            sentence wins, because it explains why nothing is installable from
            inside the app at all — the question this box answers. */}
        {updateInfo.releaseWithoutAsset ? (
          <Localized id="settings-updater-no-device-build">
            A newer version exists, but it has no build for this device.
          </Localized>
        ) : (
          <Localized id="settings-updater-below-minimum-reinstall">
            This version is no longer supported. Download the latest version from the
            website and install it over this app.
          </Localized>
        )}
      </p>
      <div className="update-action-row">
        <Button
          variant="primary"
          onClick={handleDownloadFromWebsite}
          data-testid="updater-download-website-btn"
        >
          <Localized id="settings-updater-download-website-btn">
            Open the download page
          </Localized>
        </Button>
        <Button variant="secondary" onClick={handleCheckUpdate}>
          <Localized id="settings-updater-check-btn">Check for Updates</Localized>
        </Button>
      </div>
    </div>
  )}

  {step === 'up_to_date' &&
    !updateInfo?.belowMinSupported &&
    !updateInfo?.releaseWithoutAsset && (
    <div className="update-state-box update-state-box--ok">
      <div className="update-status-icon" aria-hidden="true">✓</div>
      <p className="update-status-message">
        <Localized id="settings-updater-up-to-date">
          Your application is up to date.
        </Localized>
      </p>
      <Button variant="secondary" onClick={handleCheckUpdate}>
        <Localized id="settings-updater-check-btn">Check for Updates</Localized>
      </Button>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function UpdateAvailableDownloadingStates({ l10n, step, updateInfo, handleCheckUpdate, handleDownloadClick, downloadProgress }: {
  l10n: UpdateCardL10n;
  step: UpdateStep;
  updateInfo: UpdateCheckResult | null;
  handleCheckUpdate: () => void;
  handleDownloadClick: () => void;
  downloadProgress: DownloadState;
}) {
  return (
    <>
  {step === 'available' && updateInfo && (
    <div className="update-state-box update-state-box--available">
      {updateInfo.belowMinSupported && (
        // The manifest's floor. Warning, NOT a block: `decide_update` keeps
        // the download URL on purpose, because a tablet this far behind is
        // the one that most needs the update, and refusing it here would
        // strand exactly the devices the floor was written for.
        <div className="update-banner update-banner--warning" role="alert">
          <span className="update-banner-icon" aria-hidden="true">⚠️</span>
          <p className="update-banner-text">
            <Localized id="settings-updater-below-minimum-banner">
              This version is no longer supported. Install the update below to stay current.
            </Localized>
          </p>
        </div>
      )}
      <div className="update-banner">
        <span className="update-banner-icon" aria-hidden="true">🚀</span>
        <p className="update-banner-text">
          <Localized id="settings-updater-available-banner">
            A newer version is available for your device!
          </Localized>
        </p>
      </div>

      {updateInfo.releaseNotes && (
        <div className="update-release-notes">
          <div className="update-notes-title">{l10n.getString('update-notes-title')}</div>
          <div className="update-notes-content">{updateInfo.releaseNotes}</div>
        </div>
      )}

      <div className="update-action-row">
        <Button
          variant="primary"
          onClick={handleDownloadClick}
          data-testid="updater-download-btn"
        >
          <Localized
            id="settings-updater-download-btn"
            vars={{ size: formatBytes(updateInfo.fileSizeBytes) }}
          >
            Download Update ({formatBytes(updateInfo.fileSizeBytes)})
          </Localized>
        </Button>
        <Button variant="secondary" onClick={handleCheckUpdate}>
          <Localized id="settings-updater-check-btn">Check for Updates</Localized>
        </Button>
      </div>
    </div>
  )}

  {step === 'downloading' && (
    <div className="update-state-box update-state-box--progress">
      <div className="update-progress-meta">
        <span className="update-progress-label">
          <Localized
            id="settings-updater-progress"
            vars={{
              percent: String(downloadProgress.percentage),
              speed: downloadProgress.speedMb,
            }}
          >
            Downloading: {downloadProgress.percentage}% ({downloadProgress.speedMb} MB/s)
          </Localized>
        </span>
        {downloadProgress.etaSeconds > 0 && (
          <span className="update-progress-eta">
            <Localized
              id="settings-updater-eta"
              vars={{ eta: String(downloadProgress.etaSeconds) }}
            >
              Estimated time remaining: {downloadProgress.etaSeconds}s
            </Localized>
          </span>
        )}
      </div>

      <div
        className="update-progress-track"
        role="progressbar"
        aria-valuenow={downloadProgress.percentage}
        aria-valuemin={0}
        aria-valuemax={100}
      >
        <div
          className="update-progress-fill"
          style={{ width: `${downloadProgress.percentage}%` }}
        />
      </div>
    </div>
  )}
    </>
  );
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function UpdateReadyStates({ step, updateInfo, currentVersion, errorMessage, installPermission, handleInstallClick, openPermissionSettings, handleRetry }: {
  step: UpdateStep;
  updateInfo: UpdateCheckResult | null;
  currentVersion: string;
  errorMessage: string | null;
  installPermission: boolean;
  handleInstallClick: () => void;
  openPermissionSettings: () => void;
  handleRetry: () => void;
}) {
  return (
    <>
  {step === 'ready' && (
    <div className="update-state-box update-state-box--ready">
      <div className="update-banner update-banner--ready">
        <span className="update-banner-icon" aria-hidden="true">📦</span>
        <p className="update-banner-text">
          <Localized
            id="settings-updater-ready-banner"
            vars={{ version: updateInfo?.latestVersion || currentVersion }}
          >
            {/* FTL fallback only: the live value arrives through `vars`. */}
            Ready to install update (v{updateInfo?.latestVersion || currentVersion}).
          </Localized>
        </p>
      </div>

      {errorMessage && installPermission && (
        // Only while permission is actually held. If the operator revoked
        // it (or the retry above bounced through the permission guard),
        // the permission box below is the one action that can move the
        // install forward; offering both was two primary buttons for
        // different things, and the retry would only reopen Settings.
        // A refused HANDOFF, not a failed install: the backup and markers
        // are already written, so the only thing to retry is opening the
        // package installer. Retrying through the generic error limb would
        // re-run the preparation step for no progress.
        <div className="update-state-box update-state-box--error" role="alert">
          <p className="update-error-text">{errorMessage}</p>
          <Button
            variant="primary"
            onClick={handleInstallClick}
            data-testid="updater-handoff-retry-btn"
          >
            <Localized id="settings-updater-installer-retry">
              Try the installer again
            </Localized>
          </Button>
        </div>
      )}

      {!installPermission ? (
        <div className="update-permission-box">
          <p className="update-permission-text">
            <Localized id="settings-updater-permission-note">
              Android requires permission to install packages from this app.
            </Localized>
          </p>
          <Button variant="primary" onClick={openPermissionSettings}>
            <Localized id="settings-updater-permission-btn">
              Grant Install Permission
            </Localized>
          </Button>
        </div>
      ) : errorMessage ? null : (
        // `errorMessage` here means a refused HANDOFF, and the box above
        // already offers the identical action with copy that names it.
        // Two buttons for one call is how an operator taps the wrong one.
        <Button
          variant="primary"
          onClick={handleInstallClick}
          data-testid="updater-install-btn"
        >
          <Localized id="settings-updater-install-btn">
            Install Update Now
          </Localized>
        </Button>
      )}
    </div>
  )}

  {step === 'installing' && (
    <div className="update-state-box update-state-box--loading">
      <div className="update-spinner" aria-hidden="true" />
      <p>
        <Localized id="settings-updater-backup-creating">
          Creating pre-update database backup…
        </Localized>
      </p>
    </div>
  )}

  {step === 'installer_open' && (
    <div className="update-state-box update-state-box--ready" role="status">
      <div className="update-banner update-banner--ready">
        <span className="update-banner-icon" aria-hidden="true">📲</span>
        <p className="update-banner-text">
          <Localized id="settings-updater-installer-open">
            The Android installer is open. Confirm the update there; this screen
            will reopen when the new version starts.
          </Localized>
        </p>
      </div>
    </div>
  )}

  {step === 'error' && (
    <div className="update-state-box update-state-box--error">
      <p className="update-error-text">
        <Localized
          id="settings-updater-error-prefix"
          vars={{ error: errorMessage || 'Unknown error' }}
        >
          Update error: {errorMessage}
        </Localized>
      </p>
      {/* The child text is the FALLBACK only: <Localized> replaces it with
          the message, so "Try Again" here was dead copy and the button
          read "Check for Updates" whatever had failed. A message of its
          own, and one that matches what the button does. */}
      <Button
        variant="secondary"
        onClick={handleRetry}
        data-testid="updater-retry-btn"
      >
        <Localized id="settings-updater-retry-btn">Try Again</Localized>
      </Button>
    </div>
  )}
    </>
  );
}

/**
 * Settings Card for Android In-App Self-Updater.
 *
 * Provides:
 * - Version checking against release manifest (ABI aware)
 * - Resumable HTTP download with live speed and ETA
 * - Pre-update offline queue safety check & SQLite snapshot
 * - Handoff to Android native package installer
 */
export function UpdateSettingsCard() {
  const { l10n } = useLocalization();
  const { sessionToken } = useWorkspace();
  // The website is path-prefixed (/en/…, /id/…), so the download link needs the
  // active locale: a bare origin lands on the Astro root, which 404s.
  const locale = useContext(LocaleContext)?.locale ?? 'en';

  const [step, setStep] = useState<UpdateStep>('idle');
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResult | null>(null);
  // Live version and build stamp for the "Current Version" badge. The updater
  // probe's own `currentVersion` still wins when it has answered.
  const { currentVersion, buildId } = useVersionStatus();
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  // WHICH leg failed. The error banner used to offer one action — "Check for
  // Updates" — whatever had gone wrong, so a failed DOWNLOAD sent the operator
  // back through the manifest check (and, if the manifest had not changed,
  // straight back to the same download button) with no way to re-run the
  // transfer that actually failed. The install leg has the same shape: the APK
  // is already verified on disk, so re-checking is a detour.
  const [failedStep, setFailedStep] = useState<'check' | 'download' | 'install'>('check');
  const [downloadProgress, setDownloadProgress] = useState<DownloadState>({
    percentage: 0,
    speedMb: '0.0',
    etaSeconds: 0,
    receivedMb: '0',
    totalMb: '0',
  });
  const [downloadedApkPath, setDownloadedApkPath] = useState<string | null>(null);
  /**
   * Whether `prepare_and_launch_update` has already run for the APK in hand.
   *
   * That command does the expensive, one-shot work — a `VACUUM INTO` snapshot of
   * the whole vault plus two settings rows — BEFORE it hands the file to Android.
   * If the HANDOFF is what fails (the package installer refuses to open), asking
   * it again re-does the backup and rewrites the markers for no progress at all,
   * and on a till with a large database that is a visible pause and a doubled
   * install time for a failure it cannot fix. The retry therefore re-runs only
   * the handoff; a fresh DOWNLOAD resets this, because a new file needs its own
   * recovery point.
   */
  /**
   * Whether this exact APK has already had its pre-update backup taken.
   *
   * A REF, not state, and deliberately so. As state it had to appear in
   * `executeInstall`'s dependency list to be read correctly, which made the
   * correctness of a backup guard depend on another dependency (the Fluent
   * `l10n` bundle) happening to change identity on every render — it does
   * today, so the callback is rebuilt and the stale read never surfaced. That is
   * a bug waiting for a dependency to become stable. A ref is read at CALL time
   * and cannot close over an old value, so the guard is correct regardless of
   * how the callback is memoised.
   */
  const preparedRef = useRef(false);
  /**
   * Whether Android will let this app install a package, as of the last time we
   * asked.
   *
   * It used to be read INLINE during render by calling the bridge's
   * `canRequestPackageInstalls()`. That made the "Grant Install Permission"
   * branch a LATCH: the card renders "Grant Install Permission", the operator
   * grants it in Android settings, and returning brings the same WebView back
   * with the same React state and no reason to re-render -- so the card went on
   * offering a button for a permission that was already granted, and every tap
   * only reopened Settings. The OS-installer return had the same shape and was
   * fixed with the visibilitychange effect below; this control one step earlier
   * was missed.
   *
   * State, not a render-time call, because the answer only changes while we are
   * in the background and something has to notice.
   */
  const [installPermission, setInstallPermission] = useState<boolean>(true);

  // Safety gate: pending offline transactions
  const [offlineModalOpen, setOfflineModalOpen] = useState(false);
  const [pendingCount, setPendingCount] = useState(0);
  /**
   * The download/install action deferred behind the offline safety modal.
   *
   * A REF, not state: no render reads it, and the handlers that consume it run
   * after an await (the sync drain), where a value captured by a closure would
   * be stale. It is also the only way Cancel can reliably stop a deferred
   * action: clearing state during an in-flight `handleSyncOffline` would not
   * change the closure that call already captured, so a cancelled modal still
   * fired the download the moment the queue drained.
   */
  const pendingActionRef = useRef<(() => void) | null>(null);
  const [syncingOffline, setSyncingOffline] = useState(false);
  /** Synchronous mirror of `syncingOffline` — see the re-entry guard in `handleSyncOffline`. */
  const syncingOfflineRef = useRef(false);
  /**
   * Re-entry guard for the two expensive legs: the APK download and the
   * pre-update backup + installer handoff.
   *
   * Both buttons stay mounted until React re-renders the next step, and both
   * handlers await the offline-queue gate BEFORE they do anything visible, so a
   * double-tap reaches `executeDownload` / `executeInstall` twice before the
   * step changes. On the download leg that means two writers on one `.part`
   * file; on the install leg two `VACUUM INTO` snapshots of the vault and two
   * backup-marker writes, then two installer handoffs for the same APK. The
   * desktop shell has the same guard in `useUpdaterInstall` (`running`); the
   * tablet card had none.
   *
   * A ref, read at CALL time, because the click's second event can arrive
   * before any state update from the first has rendered. Set at the top of the
   * handler and cleared in `finally`, so a failed attempt leaves the button
   * usable and the retry paths still work.
   */
  const operationInFlightRef = useRef(false);
  /**
   * Synchronous mirror of "the offline-queue safety gate is still awaiting its
   * answer".
   *
   * The gate awaits `pendingOfflineCountScoped` BEFORE it calls the download or
   * install leg, and the step stays `available` / `ready` for that whole wait —
   * so the row's other button, "Check for Updates", is still mounted and live.
   * A click on it starts a second manifest check whose answer can overwrite the
   * step (for example to `up_to_date`) while the action the gate is about to
   * fire carries on in the background. The gate therefore claims the same
   * synchronous guard the two legs use and releases it in `finally` (including
   * when the action was deferred to the offline modal, whose Proceed button
   * then runs the leg directly).
   */
  const gateInFlightRef = useRef(false);

  // Unlisten ref for download events
  const unlistenRef = useRef<UnlistenFn | null>(null);

  useEffect(() => {
    return () => {
      if (unlistenRef.current) {
        unlistenRef.current();
        unlistenRef.current = null;
      }
    };
  }, []);

  // Return from the OS installer (or from Android settings).
  //
  // Opening the installer puts this activity in the background; cancelling there
  // brings the SAME WebView back with the same React state. Without this effect
  // the card would sit on "The Android installer is open" forever, with no
  // control at all -- a latch, and the APK is still on disk so there IS a next
  // step worth offering. Only `installer_open` is rewound: every other step
  // either owns its own exit path or is terminal by design.
  //
  // The same return ALSO ends a trip to Android's "install unknown apps" screen,
  // which is why the permission is re-read here: that answer changes while we are
  // away, and nothing else would tell this component.
  useEffect(() => {
    if (typeof document === 'undefined') return;
    const onVisible = () => {
      if (document.visibilityState !== 'visible') return;
      setStep((current) => (current === 'installer_open' ? 'ready' : current));
      setInstallPermission(readInstallPermission());
    };
    document.addEventListener('visibilitychange', onVisible);
    return () => document.removeEventListener('visibilitychange', onVisible);
  }, []);

  // Seed the permission answer once. `readInstallPermission` defaults to ALLOWED
  // when there is no bridge (browser, unit tests, desktop shell): there is no
  // installer to guard there, and showing a permission prompt for a check that
  // cannot run would be worse than the optimistic answer.
  useEffect(() => {
    setInstallPermission(readInstallPermission());
  }, []);

  // Ask the bridge, once per call. Pure and module-level so the effects above
  // can re-read it without depending on a hook identity; the RENDERED decision
  // comes from `installPermission` state, never from calling this inline.
  const canRequestInstall = useCallback((): boolean => readInstallPermission(), []);

  const openPermissionSettings = useCallback(() => {
    try {
      window.__kasirmuNative?.openInstallPermissionSettings?.();
    } catch {
      // ignore
    }
  }, []);

  // 1. Check for updates
  const handleCheckUpdate = useCallback(async () => {
    if (!sessionToken) return;
    // A download or install is being prepared or is running: re-checking now
    // would overwrite the step while the other operation continues, leaving
    // the card claiming "up to date" during an active download.
    if (gateInFlightRef.current || operationInFlightRef.current) return;
    setStep('checking');
    setErrorMessage(null);

    try {
      // Android-only, like the download and install legs below: only the tablet
      // shell registers this door.
      if (isTabletShell()) {
        const res = await checkAppUpdate(sessionToken);
        setUpdateInfo(res);
        if (res.updateAvailable) {
          setStep('available');
        } else {
          setStep('up_to_date');
        }
      } else {
        setStep('error');
        setErrorMessage(l10n.getString('settings-updater-android-only'));
      }
    } catch (err: unknown) {
      setStep('error');
      setFailedStep('check');
      // ERR-05: never render the raw updater error — a plugin/IO failure message
      // is developer-facing text and this card shows it directly to the user.
      setErrorMessage(l10nErrorMessage(err, l10n, 'settings-updater-check-failed'));
    }
  }, [sessionToken, l10n]);

  // Execute actual download after safety check
  const executeDownload = useCallback(async () => {
    if (!sessionToken || !updateInfo?.downloadUrl || !updateInfo?.sha256) return;
    if (operationInFlightRef.current) return;
    operationInFlightRef.current = true;

    setStep('downloading');
    setErrorMessage(null);
    setDownloadProgress({
      percentage: 0,
      speedMb: '0.0',
      etaSeconds: 0,
      receivedMb: '0',
      totalMb: formatBytes(updateInfo.fileSizeBytes),
    });

    try {
      // Listen for progress events
      const unlisten = await listen<DownloadProgressPayload>(
        'update-download-progress',
        (event) => {
          const payload = event.payload;
          setDownloadProgress({
            percentage: Math.round(payload.percentage ?? 0),
            speedMb: (payload.speedBytesPerSec / (1024 * 1024)).toFixed(1),
            etaSeconds: payload.etaSeconds,
            receivedMb: formatBytes(payload.receivedBytes),
            totalMb: formatBytes(payload.totalBytes),
          });
        },
      );
      unlistenRef.current = unlisten;

      // Android-only: the APK download and install handoff exist on the tablet
      // shell alone, so the call is guarded rather than routed (no scoped twin).
      if (isTabletShell()) {
        const fileName = `kasirmu-${updateInfo.latestVersion}-${updateInfo.abiMatched || 'universal'}.apk`;
        const apkPath = await startApkDownload(
          sessionToken,
          updateInfo.downloadUrl,
          updateInfo.sha256,
          fileName,
          updateInfo.fileSizeBytes ?? 0,
        );

        if (unlistenRef.current) {
          unlistenRef.current();
          unlistenRef.current = null;
        }

        setDownloadedApkPath(apkPath);
        // A new file has not been prepared: its pre-update backup does not exist
        // yet, so the next install must take one.
        preparedRef.current = false;
        setStep('ready');
      } else {
        setStep('error');
        setErrorMessage(l10n.getString('settings-updater-android-only'));
      }
    } catch (err: unknown) {
      if (unlistenRef.current) {
        unlistenRef.current();
        unlistenRef.current = null;
      }
      setStep('error');
      setFailedStep('download');
      // ERR-05: never render the raw updater error — a plugin/IO failure message
      // is developer-facing text and this card shows it directly to the user.
      //
      // The fallback copy names the DOWNLOAD. It used to be the check's sentence
      // ("Could not check for updates"), which told an operator whose transfer
      // had failed that the app could not reach the server — a different problem
      // with a different remedy, and one this leg never attempted.
      setErrorMessage(l10nErrorMessage(err, l10n, 'settings-updater-download-failed'));
    } finally {
      operationInFlightRef.current = false;
    }
  }, [sessionToken, updateInfo, l10n]);

  // Execute actual install after safety check
  const executeInstall = useCallback(async () => {
    if (!sessionToken || !downloadedApkPath) return;
    if (operationInFlightRef.current) return;
    operationInFlightRef.current = true;

    if (!canRequestInstall()) {
      // The permission really is missing as of this click, so refresh the state
      // too: the rendered box must say so even if the visibilitychange never
      // fires (Android can answer 'no' without leaving the activity, e.g. when a
      // device policy revokes it).
      setInstallPermission(false);
      openPermissionSettings();
      operationInFlightRef.current = false;
      return;
    }

    setStep('installing');
    setErrorMessage(null);

    try {
      if (isTabletShell()) {
        // Only once per downloaded file — see `prepared`. This is what makes the
        // post-handoff retry cheap instead of a second full backup.
        if (!preparedRef.current) {
          await prepareAndLaunchUpdate(sessionToken, downloadedApkPath);
          // Set only AFTER the command RESOLVED: a preparation that threw has
          // not written a usable backup, so the next attempt must still run it.
          preparedRef.current = true;
        }
        // The bridge reports whether it actually opened the package installer.
        // Nothing read that answer, so a refusal (no FileProvider match, the
        // activity gone, a policy blocking the intent) left the card sitting on
        // "Install Update Now" with no message -- and the operator's natural next
        // move, tap again, took a SECOND pre-update backup and rewrote the marker.
        // The backup is already written by the time we get here, so this is a
        // report, not a refusal: the install did not start, and the card says so.
        //
        // A missing bridge method (browser, unit tests, desktop shell) is NOT a
        // failure -- there is no installer to open, so nothing is claimed.
        const launched = window.__kasirmuNative?.launchPackageInstaller?.(downloadedApkPath);
        // `!== true` rather than `=== false`: this card only mounts on the tablet
        // shell, and that shell ALWAYS injects the bridge (MainActivity.kt:145
        // addJavascriptInterface). So a missing method is not "nothing to do" --
        // it means the install did not start either, and the operator must be
        // told rather than left on a spinner.
        if (launched !== true) {
          // Back to 'ready', NOT to 'error'.
          //
          // The generic error limb's only button is the leg-specific retry, and
          // for the install leg that runs `executeInstall` again. With the backup
          // already taken this is exactly the wasted second snapshot `prepared`
          // exists to avoid, so this failure gets its own limb with its own
          // sentence and an explicit "Try the installer again" action.
          //
          // The APK is verified and on disk, and the recovery point is already
          // written: nothing is left to prepare, only to hand off.
          setErrorMessage(l10n.getString('settings-updater-installer-unavailable'));
          setStep('ready');
          return;
        }
        // Opened. Leaving the step on 'installing' kept the spinner and the
        // sentence "Creating pre-update database backup..." on screen for as long
        // as the operator took in the installer -- a backup that had already
        // finished, and a progress claim about work this card is not doing.
        //
        // 'installer_open' is not a terminal state: cancelling in the OS installer
        // returns to this same WebView, and the visibilitychange effect above
        // rewinds it to 'ready' so the install can be retried.
        setStep('installer_open');
      } else {
        // Unlike the download leg (which reads the manifest and then errors),
        // this arm had no refusal: on a non-tablet shell it fell straight out
        // of the try block, leaving `step` on 'installing' -- a spinner with
        // no control and no message, forever. The card only reaches 'ready'
        // on the tablet shell, so this is a guard for a shell that changed
        // under a mounted card rather than a path the UI offers; the refusal
        // is the same sentence the check and download legs give.
        setStep('error');
        setFailedStep('install');
        setErrorMessage(l10n.getString('settings-updater-android-only'));
      }
    } catch (err: unknown) {
      setStep('error');
      setFailedStep('install');
      // ERR-05: never render the raw updater error — a plugin/IO failure message
      // is developer-facing text and this card shows it directly to the user.
      //
      // The install leg's own sentence, for the same reason as the download: by
      // the time it can fail, the manifest was read and the APK verified, so
      // "could not check for updates" described work that had already succeeded.
      setErrorMessage(l10nErrorMessage(err, l10n, 'settings-updater-install-failed'));
    } finally {
      operationInFlightRef.current = false;
    }
    // `preparedRef` is deliberately absent: it is a ref, so it is read when the
    // callback RUNS rather than captured when it is created. That is the whole
    // point of it being a ref.
  }, [sessionToken, downloadedApkPath, canRequestInstall, openPermissionSettings, l10n]);

  // Safety Gate: check offline queue before proceeding with download or install
  const checkSafetyAndProceed = useCallback(
    async (action: () => void) => {
      if (gateInFlightRef.current || operationInFlightRef.current) return;
      gateInFlightRef.current = true;
      try {
        if (!sessionToken) {
          action();
          return;
        }
        try {
          const count = await pendingOfflineCountScoped(sessionToken);
          if (count > 0) {
            setPendingCount(count);
            pendingActionRef.current = action;
            setOfflineModalOpen(true);
          } else {
            action();
          }
        } catch {
          // If offline check cannot be read, proceed directly
          action();
        }
      } finally {
        gateInFlightRef.current = false;
      }
    },
    [sessionToken],
  );

  const handleDownloadClick = useCallback(() => {
    checkSafetyAndProceed(executeDownload);
  }, [checkSafetyAndProceed, executeDownload]);

  // A build below the published floor has NO in-app path forward: the manifest
  // carries no release this device may install from here (that is what an
  // 'up_to_date' + belowMinSupported pair MEANS), and sideloading by hand needs
  // the APK. Sending the operator to the download page is the only action that
  // moves the situation, and leaving them with a re-check button alone is how a
  // tablet stays below the floor for months.
  const handleDownloadFromWebsite = useCallback(() => {
    void openExternalUrl(`${WEBSITE_ORIGIN}/${locale}/download/`);
  }, [locale]);

  const handleInstallClick = useCallback(() => {
    checkSafetyAndProceed(executeInstall);
  }, [checkSafetyAndProceed, executeInstall]);

  /**
   * Retry the leg that failed, not always the manifest check.
   *
   * Every failed leg used to land on the same button wired to `handleCheckUpdate`,
   * so a broken transfer was answered by re-reading the manifest — and, because
   * the manifest had usually not changed, by the same download button and the
   * same failure. A failed INSTALL was worse: the verified APK was already on
   * disk (`downloadedApkPath`), and the retry threw that away to start over from
   * the check. The two legs that write go through the same safety gate their
   * original buttons use, so a retry cannot skip the unsynced-transaction guard.
   */
  const handleRetry = useCallback(() => {
    if (failedStep === 'download') {
      // The DOWNLOAD, always — never the install. There is no APK to install
      // until a transfer succeeds, so "retry the install" on this arm is either
      // the same download one step later or, worse, an install of whatever
      // `downloadedApkPath` happened to hold.
      checkSafetyAndProceed(executeDownload);
      return;
    }
    if (failedStep === 'install' && downloadedApkPath) {
      checkSafetyAndProceed(executeInstall);
      return;
    }
    handleCheckUpdate();
  }, [
    failedStep,
    downloadedApkPath,
    checkSafetyAndProceed,
    executeDownload,
    executeInstall,
    handleCheckUpdate,
  ]);

  const handleSyncOffline = useCallback(async () => {
    if (!sessionToken) return;
    // Re-entry guard. retry_offline_sync is safe to replay, but this handler reads the
    // remaining count AFTER it and closes the modal / fires the deferred action on zero --
    // so a replay can run the operator's queued action twice, or re-open work the first
    // run had already settled. The state flag is stale inside one tick.
    if (syncingOfflineRef.current) return;
    syncingOfflineRef.current = true;
    setSyncingOffline(true);
    try {
      await retryOfflineSyncScoped(sessionToken);
      const remaining = await pendingOfflineCountScoped(sessionToken);
      setPendingCount(remaining);
      if (remaining === 0) {
        setOfflineModalOpen(false);
        const action = pendingActionRef.current;
        pendingActionRef.current = null;
        action?.();
      }
    } catch {
      // keep modal open so user can choose to proceed anyway
    } finally {
      syncingOfflineRef.current = false;
      setSyncingOffline(false);
    }
  }, [sessionToken]);

  const handleIgnoreOfflineAndProceed = useCallback(() => {
    setOfflineModalOpen(false);
    const action = pendingActionRef.current;
    pendingActionRef.current = null;
    action?.();
  }, []);

  /**
   * Close the safety modal without running the deferred action.
   *
   * Used by the Cancel button, the close (X), Escape and the overlay click.
   * Dropping the action here is what keeps a cancelled sync from starting a
   * download once the queue drains.
   */
  const handleOfflineCancel = useCallback(() => {
    pendingActionRef.current = null;
    setOfflineModalOpen(false);
  }, []);

  // The latest-version badge must only claim an AVAILABLE version when the
  // manifest actually reports one newer than this build. A normal up-to-date
  // check returns latestVersion === currentVersion, and rendering that next to
  // the current badge read "Available Version: v0.0.41" for a device already on
  // 0.0.41 — there was nothing available. Both sides go through knownVersion so
  // the probe's '0.0.0' sentinel cannot manufacture a newer version either.
  const latestVersion = knownVersion(updateInfo?.latestVersion);
  const runningVersion = knownVersion(updateInfo?.currentVersion ?? currentVersion);
  const hasNewerRelease =
    latestVersion !== null &&
    runningVersion !== null &&
    compareVersions(latestVersion, runningVersion) > 0;

  return (
    <div className="update-settings-card" data-testid="update-settings-card">
      <div className="update-settings-header">
        <div>
          <h2 className="update-settings-title">
            <Localized id="settings-updater-title">Application Updates</Localized>
          </h2>
          <p className="update-settings-subtitle">
            <Localized id="settings-updater-subtitle">
              Check for and install Android POS system updates safely.
            </Localized>
          </p>
        </div>
        <div className="update-settings-version-tags">
          <span className="update-badge update-badge--current">
            <Localized
              id="settings-updater-current-version"
              // Fall back to the live app version, not a literal. The updater's
              // own `currentVersion` wins once it has answered; `useVersionStatus`
              // supplies the same value before then. The build stamp is appended
              // for the same reason the footer shows it: a version number cannot
              // tell two builds of one release apart.
              vars={{ version: formatDisplayVersion(updateInfo?.currentVersion, currentVersion, buildId) }}
            >
              {/* FTL fallback only: shown when the key is absent. The live value
                  arrives through `vars`, so this literal is a translation default
                  and deliberately NOT a version source. */}
              Current Version: v0.0.41
            </Localized>
          </span>
          {hasNewerRelease && latestVersion && (
            <span className="update-badge update-badge--latest">
              <Localized
                id="settings-updater-latest-version"
                vars={{ version: latestVersion }}
              >
                Available Version: v{latestVersion}
              </Localized>
            </span>
          )}
        </div>
      </div>

      <div className="update-settings-body">
        <UpdateEarlyStates
          step={step}
          updateInfo={updateInfo}
          handleCheckUpdate={handleCheckUpdate}
          handleDownloadFromWebsite={handleDownloadFromWebsite}
        />

        <UpdateAvailableDownloadingStates
          l10n={l10n}
          step={step}
          updateInfo={updateInfo}
          handleCheckUpdate={handleCheckUpdate}
          handleDownloadClick={handleDownloadClick}
          downloadProgress={downloadProgress}
        />

        <UpdateReadyStates
          step={step}
          updateInfo={updateInfo}
          currentVersion={currentVersion}
          errorMessage={errorMessage}
          installPermission={installPermission}
          handleInstallClick={handleInstallClick}
          openPermissionSettings={openPermissionSettings}
          handleRetry={handleRetry}
        />
      </div>

      {/* Offline Unsynced Transactions Safety Modal */}
      <Modal
        open={offlineModalOpen}
        onClose={handleOfflineCancel}
        title={l10n.getString('settings-updater-offline-warning-title')}
        footer={
          <div className="update-modal-actions">
            <Button variant="secondary" onClick={handleOfflineCancel}>
              <Localized id="settings-updater-cancel">Cancel</Localized>
            </Button>
            <Button
              variant="secondary"
              onClick={handleIgnoreOfflineAndProceed}
              data-testid="updater-offline-proceed-btn"
            >
              <Localized id="settings-updater-offline-ignore-proceed">
                Proceed Anyway
              </Localized>
            </Button>
            <Button
              variant="primary"
              onClick={handleSyncOffline}
              loading={syncingOffline}
              data-testid="updater-offline-sync-btn"
            >
              <Localized id="settings-updater-offline-sync-now">Sync Now</Localized>
            </Button>
          </div>
        }
      >
        <p className="update-offline-body">
          <Localized
            id="settings-updater-offline-warning-body"
            vars={{ count: String(pendingCount) }}
          >
            You have {pendingCount} unsynced transactions in your offline queue. Please sync
            them with the cloud before updating to prevent potential data loss.
          </Localized>
        </p>
      </Modal>
    </div>
  );
}

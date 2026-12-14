import { useState, useEffect, useCallback, useRef, useContext } from 'react';
import { LocaleContext } from '@/i18n/LocaleContext';
import { Localized, useLocalization } from '@fluent/react';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { createBackup } from '@/api/data';
import { WEBSITE_ORIGIN, openExternalUrl } from '@/api/browser';
import { getSetting } from '@/api/settings';
import { plainErrorMessage } from '@/utils/app-error';
import './UpdateBanner.css';

// ── Constants ─────────────────────────────────────────────────────

/** Settings key for storing the previous app version before an update. */
const PREVIOUS_VERSION_KEY = 'updater.previous_version';

/** Settings key to check if a backup was created before the last update. */
const LAST_BACKUP_KEY = 'updater.last_backup_path';

/** Minimum supported version for compatibility checks. */
const DEFAULT_MIN_VERSION = '0.0.1';

// ── Helpers ────────────────────────────────────────────────────────

/** Compare two semver strings. Returns -1, 0, or 1. */
function compareVersions(a: string, b: string): number {
  const pa = a.split('.').map(Number);
  const pb = b.split('.').map(Number);
  for (let i = 0; i < 3; i++) {
    const na = pa[i] || 0;
    const nb = pb[i] || 0;
    if (na > nb) return 1;
    if (na < nb) return -1;
  }
  return 0;
}

/**
 * The lowest `min_version` the manifest announces, or null when it announces none.
 *
 * Read from `Update.rawJson` — the manifest VERBATIM, as the plugin parsed it.
 *
 * This used to `JSON.parse` the release BODY and look for `min_version` there.
 * That never matched: `body` is `notes` (the release notes text, "Release v0.0.42"),
 * while the generator emits `min_version` as a TOP-LEVEL field of the manifest —
 * so the compatibility gate was dead code that could not fire for any real
 * release, and an old build was never told to reinstall.
 *
 * The per-platform form is honoured too, and the LOWEST value across platforms
 * wins rather than "the one for my platform": the JS `Update` exposes no
 * `target`, so the banner cannot tell which `platforms[...]` entry the plugin
 * selected (`get_urls` picks `{os}-{arch}-{installer}`, then `{os}-{arch}`).
 * Taking the floor is the same rule `scripts/generate-latest-json.mjs` applies
 * when it merges fragments, and it errs toward refusing an incompatible install
 * rather than allowing one.
 */
function minVersionFromManifest(rawJson: Record<string, unknown> | undefined): string | null {
  if (!rawJson) return null;

  const candidates: string[] = [];
  const top = rawJson['min_version'];
  if (typeof top === 'string' && top.trim()) candidates.push(top.trim());

  const platforms = rawJson['platforms'];
  if (platforms && typeof platforms === 'object') {
    for (const entry of Object.values(platforms as Record<string, unknown>)) {
      if (!entry || typeof entry !== 'object') continue;
      const value = (entry as Record<string, unknown>)['min_version'];
      if (typeof value === 'string' && value.trim()) candidates.push(value.trim());
    }
  }

  if (candidates.length === 0) return null;
  return candidates.reduce((lowest, candidate) =>
    compareVersions(candidate, lowest) < 0 ? candidate : lowest,
  );
}

/**
 * Persist an updater setting through localStorage (F-007 / T11b).
 * The scoped settings command requires a session token which isn't
 * available in this context (the banner renders before login in some routes).
 * LocalStorage reliably survives app restarts and update binaries.
 */
function persistUpdaterSetting(key: string, value: string): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(key, value);
    }
  } catch {
    // Non-critical — backup already done; settings persistence is best-effort.
  }
}

/**
 * Drop an updater setting once it no longer describes reality.
 *
 * localStorage is the only store this banner writes (see
 * `persistUpdaterSetting`), so removing the key is enough here.
 *
 * The read side also falls back to `getSetting`, which is how a tablet-written
 * row would be seen — but the tablet shell mounts `TabletAppShell`, not this
 * banner, so those rows are not read through this path either. They are written
 * by `prepare_and_launch_update` (`apps/mobile-tauri/src/commands/updater.rs:512-527`)
 * and read by nothing at all, which is the write-only half of UPDR-01 in
 * `docs/records/findings/audit-open-findings.md`. Fixing that needs the
 * boot-success discriminator UPDR-01 asks the owner for, not a delete here.
 */
function clearUpdaterSetting(key: string): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(key);
    }
  } catch {
    // Leaving a stale marker is the bug this fixes; failing to clear silently is
    // still better than throwing inside a boot effect.
  }
}

// ── Update source ──────────────────────────────────────────────────
//
// Availability comes from `useVersionStatus` — the ONE shared updater probe
// for the app. This banner used to call `updater.check()` for itself, so
// with the status bar's version pill also mounted (and StrictMode doubling
// both in dev) a single answer cost several identical rounds of endpoint
// errors in the log. Consuming the hook also means the banner and the pill
// can never disagree about whether an update exists.

// ── Component ──────────────────────────────────────────────────────

/**
 * Update notification banner with safety protections:
 *
 * 1. **DB backup** — Automatically creates a SQLite backup before installing
 * 2. **Version compatibility** — Checks `min_version` from the update manifest
 * 3. **Rollback recovery** — Detects failed updates on next boot
 * 4. **Staged rollout** — Multiple endpoints (beta → stable) in tauri.conf.json
 * 5. **Key rotation ready** — Public key embedded, private key never in git
 */
export default function UpdateBanner() {
  const { l10n } = useLocalization();
  // The website is path-prefixed (/en/…, /id/…) and the blocked banner's sentence
  // tells the operator to reinstall FROM THE WEBSITE, so the link has to land on
  // a page that exists rather than on a bare origin.
  const locale = useContext(LocaleContext)?.locale ?? 'en';
  const {
    state: versionState,
    currentVersion,
    availableVersion,
    instance: updateInstance,
  } = useVersionStatus();

  // The release notes are for display; the compatibility floor is a MANIFEST
  // field, so it comes from rawJson (see minVersionFromManifest).
  const notes = updateInstance?.body ?? undefined;
  const minVersion = minVersionFromManifest(updateInstance?.rawJson) ?? undefined;
  const updateAvailable = versionState === 'update';

  // ── State ─────────────────────────────────────────────────────
  const [dismissed, setDismissed] = useState(false);
  const [installing, setInstalling] = useState(false);
  /** Synchronous mirror of `installing` — see the re-entry guard in `handleInstall`. */
  const installingRef = useRef(false);
  const [backingUp, setBackingUp] = useState(false);
  const [installError, setInstallError] = useState<string | null>(null);
  const [versionBlocked, setVersionBlocked] = useState(false);
  /**
   * Download progress, 0–100, or null before the download reports anything.
   *
   * A desktop update is a 30–100 MB download over a shop's connection. The banner
   * used to go straight from "Installing…" to the app vanishing, so a slow link was
   * indistinguishable from a hang and the natural reaction — tap again — re-entered
   * the handler. Progress makes waiting legible; the re-entry guard below is what
   * makes it safe.
   */
  const [downloadPercent, setDownloadPercent] = useState<number | null>(null);

  // ── Rollback recovery state ───────────────────────────────────
  const [previousVersion, setPreviousVersion] = useState<string | null>(null);
  const [showRollback, setShowRollback] = useState(false);

  // ── Detect a failed update (rollback recovery) ────────────────
  //
  // This effect used to treat ANY difference between the stored version and the
  // running one as a failed update, and NOTHING ever cleared the marker. So the
  // ordinary, successful case -- marker written before the install, app restarts
  // on the NEW build -- produced "Update may have failed" on the first boot after
  // every good update, and it stayed until the user dismissed it. A warning that
  // fires on success is one the operator learns to click through, which is the
  // worst possible training for the one case it is meant to catch.
  //
  // The marker says "this version was running when we started the install", so it
  // is the COMPARISON that decides, not inequality:
  //
  //   currentVersion >= previous  -> the update landed (>) or the install never
  //                                  took, which handleInstall already reported in
  //                                  this banner's own error slot. Either way the
  //                                  marker is spent: clear it silently.
  //   currentVersion <  previous  -> running OLDER than the build we replaced.
  //                                  Nobody asked for that, so it is the one case
  //                                  worth telling the operator about.
  //
  // Clearing also drops the backup path, which was written as the pair's other
  // half and would otherwise name a recovery point belonging to a finished update.
  //
  // Note what the old inequality test actually caught: it fired exactly when the
  // update SUCCEEDED (prev written, new build boots, prev != current) and stayed
  // silent when the install failed (current still equals prev). Inverted.
  useEffect(() => {
    // Wait for the shared probe to settle: `currentVersion` is the '0.0.0'
    // fallback until then, and comparing a stored version against that would
    // either miss a real update or invent a rollback that never happened.
    if (versionState === 'checking') return;
    if (currentVersion === '0.0.0') return;

    let cancelled = false;

    (async () => {
      try {
        // Check localStorage first (persisted pre-login without session token),
        // falling back to getSetting for legacy persisted values.
        let prev: string | null = null;
        if (typeof window !== 'undefined' && window.localStorage) {
          prev = window.localStorage.getItem(PREVIOUS_VERSION_KEY);
        }
        if (!prev) {
          prev = await getSetting(PREVIOUS_VERSION_KEY).catch(() => null);
        }
        if (cancelled || !prev) return;

        // >= rather than >: equal means the app is still on the build that
        // started the install, so the marker is spent either way — the update
        // banner will offer the install again, which is the useful next step.
        // Only running OLDER than the replaced build is unexplained enough to
        // report.
        if (compareVersions(currentVersion, prev) >= 0) {
          clearUpdaterSetting(PREVIOUS_VERSION_KEY);
          clearUpdaterSetting(LAST_BACKUP_KEY);
          return;
        }

        setPreviousVersion(prev);
        setShowRollback(true);
      } catch {
        // Settings API not available (browser mode).
      }
    })();

    return () => { cancelled = true; };
  }, [versionState, currentVersion]);

  // ── Version compatibility check ───────────────────────────────
  //
  // ⚠️ This used to set the flag and NEVER clear it. `versionBlocked` is a
  // one-way latch in the same family as the F4 recovery bug found in round 9, and
  // here it is worse because the flag's own render branch (:242) sits BEFORE the
  // `updateAvailable` check (:276) and returns early. So once a single probe
  // reported an update whose `min_version` was above the running build, the
  // "Update not available" banner replaced the update banner for the REST OF THE
  // SESSION — even after the probe reported a different (compatible) release, and
  // even after the user installed one. There was no way back and no test.
  //
  // The flag is now DERIVED on every pass of the effect: set when the current
  // update is genuinely blocked, cleared when it is not. That makes it a function
  // of the inputs rather than a latch that only ever moves one way.
  useEffect(() => {
    const blocked =
      updateAvailable &&
      !!minVersion &&
      !!currentVersion &&
      compareVersions(currentVersion, minVersion) < 0;
    setVersionBlocked(blocked);
  }, [updateAvailable, minVersion, currentVersion]);

  // ── Install handler ───────────────────────────────────────────
  const handleInstall = useCallback(async () => {
    if (!updateInstance) return;

    // 1. Version compatibility gate
    if (versionBlocked) return;

    // 2. Re-entry guard. updateInstance.downloadAndInstall() downloads, installs AND
    // RESTARTS the app, and it is preceded by a full database backup -- so a replay takes
    // two backups of the same store, writes LAST_BACKUP_KEY twice (the second path wins,
    // which is fine) and then races two installers over one download directory. The two
    // state flags are committed on the next render, after the second tap.
    if (installingRef.current) return;
    installingRef.current = true;
    setInstalling(true);
    setBackingUp(true);
    setInstallError(null);
    setDownloadPercent(null);

    try {
      // 2. Auto-backup the database before updating
      const backupResult = await createBackup();
      const currentVer = currentVersion || 'unknown';

      // 3. Store current version for rollback recovery
      await persistUpdaterSetting(PREVIOUS_VERSION_KEY, currentVer);
      await persistUpdaterSetting(LAST_BACKUP_KEY, backupResult.path);

      setBackingUp(false);

      // 4. Install the update (Tauri handles download + install + restart).
      //    The callback fires for Started / Progress / Finished; only Progress
      //    carries a chunk length, and the total arrives once at Started.
      let total = 0;
      let received = 0;
      await updateInstance.downloadAndInstall((event) => {
        if (event.event === 'Started') {
          total = event.data.contentLength ?? 0;
          setDownloadPercent(total > 0 ? 0 : null);
          return;
        }
        if (event.event !== 'Progress') return;
        received += event.data.chunkLength;
        // Without a Content-Length there is no percentage to show, and a made-up
        // one (spinner-as-0%, or bytes-only) is worse than none.
        if (total <= 0) return;
        setDownloadPercent(Math.min(100, Math.round((received / total) * 100)));
      });
    } catch (err) {
      // Installation failed — banner stays visible and usable for a retry.
      installingRef.current = false;
      setInstalling(false);
      setBackingUp(false);
      setDownloadPercent(null);
      setInstallError(plainErrorMessage(err, 'Update failed'));
    }
  }, [updateInstance, versionBlocked, currentVersion]);

  // ── Rollback handler ──────────────────────────────────────────
  const handleRollback = useCallback(() => {
    // Open the GitHub releases page so the user can download the previous version.
    // Routed through `openExternalUrl` rather than `window.open` — see the note
    // there. `openUrl` hands the URL to the OS browser, which also focuses it,
    // so the old `win.focus()` dance has nothing left to do.
    if (previousVersion) {
      void openExternalUrl(
        `https://github.com/kardelitaitu/kasirmu/releases/tag/v${previousVersion}`,
      );
    }
  }, [previousVersion]);

  // ── Handle the blocked build's only useful action ────────────
  //
  // The blocked banner's own sentence says "Please reinstall from the website", and
  // its only control was Dismiss -- so the one state where the operator must DO
  // something offered no way to do it, on a desktop where the in-app updater
  // deliberately refuses to install a package below the manifest's floor.
  const handleDownloadFromWebsite = useCallback(() => {
    void openExternalUrl(`${WEBSITE_ORIGIN}/${locale}/download/`);
  }, [locale]);

  // ── Handle dismiss ────────────────────────────────────────────
  const handleDismiss = useCallback(() => {
    setDismissed(true);
    setShowRollback(false);
  }, []);

  // ── Render logic ──────────────────────────────────────────────

  // Priority 1: Rollback recovery banner (if a previous update may have failed)
  if (showRollback && previousVersion) {
    return (
      <div className="update-banner update-banner--error" role="alert" aria-live="polite">
        <div className="update-banner-content">
          <svg className="update-banner-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <circle cx="12" cy="12" r="10" />
            <line x1="12" y1="8" x2="12" y2="12" />
            <line x1="12" y1="16" x2="12.01" y2="16" />
          </svg>
          <span className="update-banner-text">
            <Localized id="update-banner-rollback-title"><strong>Update may have failed:</strong></Localized>{' '}
            <Localized id="update-banner-rollback-desc" vars={{ version: previousVersion }}>
              <span>Previous version {previousVersion} available for download.</span>
            </Localized>
          </span>
        </div>
        <div className="update-banner-actions">
          <button
            type="button"
            className="update-banner-btn update-banner-btn--rollback"
            onClick={handleRollback}
            aria-label={l10n.getString('update-banner-rollback-aria')}
          >
            {l10n.getString('update-banner-rollback')}
          </button>
          <button
            type="button"
            className="update-banner-btn update-banner-btn--dismiss"
            onClick={handleDismiss}
            aria-label={l10n.getString('update-banner-dismiss-aria')}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
              <line x1="18" y1="6" x2="6" y2="18" />
              <line x1="6" y1="6" x2="18" y2="18" />
            </svg>
          </button>
        </div>
      </div>
    );
  }

  // Priority 2: Version blocked banner
  //
  // ⚠️ This branch sits BEFORE the `dismissed` check on Priority 3, so it must test
  // `dismissed` itself. It did not, and the banner's own Dismiss button set state
  // that nothing read — a control that silently does nothing. Found 2026-10-09 while
  // retiring the dead `components/UpdateBanner` twin, whose copy of this button
  // routed through `useExitAnimation` and therefore worked.
  if (versionBlocked && !dismissed) {
    return (
      <div className="update-banner update-banner--warning" role="alert" aria-live="polite">
        <div className="update-banner-content">
          <svg className="update-banner-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z" />
            <line x1="12" y1="9" x2="12" y2="13" />
            <line x1="12" y1="17" x2="12.01" y2="17" />
          </svg>
          <span className="update-banner-text">
            <Localized id="update-banner-version-blocked-title"><strong>Update not available:</strong></Localized>{' '}
            <Localized
              id="update-banner-version-blocked-desc"
              vars={{ current: currentVersion || '?', minimum: minVersion || DEFAULT_MIN_VERSION }}
            >
              <span>Your version {currentVersion} is below minimum {minVersion}. Please reinstall from the website.</span>
            </Localized>
          </span>
        </div>
        <div className="update-banner-actions">
          <button
            type="button"
            className="update-banner-btn update-banner-btn--primary"
            onClick={handleDownloadFromWebsite}
            aria-label={l10n.getString('update-banner-version-blocked-aria')}
          >
            {l10n.getString('update-banner-version-blocked-action')}
          </button>
          <button
            type="button"
            className="update-banner-btn update-banner-btn--dismiss"
            onClick={handleDismiss}
            aria-label={l10n.getString('update-banner-dismiss-aria')}
          >
            {l10n.getString('update-banner-dismiss')}
          </button>
        </div>
      </div>
    );
  }

  // Priority 3: Update available banner (existing + backup improvements)
  if (!updateAvailable || dismissed) {
    return null;
  }

  return (
    <div
      className="update-banner"
      role="alert"
      aria-live="polite"
    >
      <div className="update-banner-content">
        <svg
          className="update-banner-icon"
          width="16"
          height="16"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <polyline points="23 6 13.5 15.5 8.5 10.5 1 18" />
          <polyline points="17 6 23 6 23 12" />
        </svg>
        <span className="update-banner-text">
          <Localized id="update-banner-title"><strong>Update available:</strong></Localized>{' '}
          {availableVersion ? `v${availableVersion}` : l10n.getString('update-banner-new-version')}
          {notes && <span className="update-banner-notes"> — {notes}</span>}
        </span>
      </div>
      <div className="update-banner-actions">
        {installError && (
          <span className="update-banner-error-text" role="alert">
            {installError}
          </span>
        )}
        <button
          type="button"
          className="update-banner-btn update-banner-btn--primary"
          onClick={handleInstall}
          disabled={installing || backingUp || versionBlocked}
          aria-label={l10n.getString(
            backingUp
              ? 'update-banner-backing-up-aria'
              : installing
                ? 'update-banner-installing-aria'
                : installError
                  ? 'update-banner-retry-aria'
                  : 'update-banner-install-aria',
          )}
        >
          {backingUp
            ? l10n.getString('update-banner-backing-up')
            : installing && downloadPercent !== null
              ? l10n.getString('update-banner-downloading', {
                  percent: String(downloadPercent),
                })
              : l10n.getString(
                  installing
                    ? 'update-banner-installing'
                    : installError
                      ? 'update-banner-retry'
                      : 'update-banner-install',
                )}
        </button>
        <button
          type="button"
          className="update-banner-btn update-banner-btn--dismiss"
          onClick={() => setDismissed(true)}
          aria-label={l10n.getString('update-banner-dismiss-aria')}
        >
          <svg
            width="14"
            height="14"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2"
            aria-hidden="true"
          >
            <line x1="18" y1="6" x2="6" y2="18" />
            <line x1="6" y1="6" x2="18" y2="18" />
          </svg>
        </button>
      </div>
    </div>
  );
}

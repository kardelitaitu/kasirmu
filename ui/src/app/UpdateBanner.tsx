import { useState, useEffect, useCallback, useContext } from 'react';
import { LocaleContext } from '@/i18n/locale-context';
import { Localized, useLocalization } from '@fluent/react';
import { useVersionStatus } from '@/hooks/useVersionStatus';
import { WEBSITE_ORIGIN, openExternalUrl } from '@/api/browser';
import { isTabletShell } from '@/utils/shellKind';
import {
  LAST_BACKUP_KEY,
  PREVIOUS_VERSION_KEY,
  clearUpdaterSetting,
  compareVersions,
  isBelowManifestFloor,
  minVersionFromManifest,
} from '@/utils/updater-manifest';
import { useUpdaterInstall } from '@/hooks/useUpdaterInstall';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import './UpdateBanner.css';

// ── Constants ─────────────────────────────────────────────────────

/** Minimum supported version for compatibility checks. */
const DEFAULT_MIN_VERSION = '0.0.1';

/**
 * The releases index — where a previous version can actually be found.
 *
 * Deliberately the index rather than `releases/tag/v<version>`: the version in
 * the rollback marker is the build that was running, not necessarily a tag
 * anything published, and a tag URL built from it can 404. Measured
 * 2026-12-14 against the live repository: releases/tag/v0.0.41 responded 404
 * while the releases index resolved. The index always lists whatever was
 * actually published.
 */
const RELEASES_URL = 'https://github.com/kardelitaitu/kasirmu/releases';

/** The version that started the last install, if a marker was stored. */
const readStoredPreviousVersion = (): string | null =>
  typeof window !== 'undefined' && window.localStorage
    ? window.localStorage.getItem(PREVIOUS_VERSION_KEY)
    : null;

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
 * 4. **Key rotation ready** — Public key embedded, private key never in git
 *
 * It also has TWO endpoints configured (`beta.json` then `latest.json`, in that
 * order in `tauri.conf.json`), and it is worth being precise about what that
 * buys, because the comment here used to call it "staged rollout (beta →
 * stable)". It is not: `release.yml` copies `latest.json` to `beta.json` on
 * every release (`release.yml:769`, and both are attached at `release.yml:807`), so the two serve
 * IDENTICAL bytes. The endpoints are tried in order, so the second
 * (`latest.json`) is a FALLBACK for a client whose first request fails — not a
 * channel that can lag the first. A genuine staged rollout would need the two
 * files to carry different versions, and nothing produces that today.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
export default function UpdateBanner() {
  const { l10n } = useLocalization();
  // The tablet shell has its own updater surface (Settings -> System
  // Diagnostics, UpdateSettingsCard) and does not register the desktop updater
  // plugin at all. This banner reads `useVersionStatus`, whose probe cannot
  // tell a missing plugin from an unanswered check -- on a tablet that surfaced
  // as "Update status unknown" on the status pill, and the banner's own
  // Actions would call downloadAndInstall on a null instance.
  const isTablet = isTabletShell();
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

    try {
      // localStorage only (persisted pre-login without session token).
      // The legacy getSetting fallback was deleted with the unscoped
      // command in the Wave 5 census. The read is synchronous, so there is
      // no async wrapper and no cancellation flag to guard a late result.
      const prev = readStoredPreviousVersion();
      if (!prev) return;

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
  }, [versionState, currentVersion]);

  // ── Version compatibility check ───────────────────────────────
  //
  // ⚠️ This was a `useState` flag set by an effect, and it has been wrong in BOTH
  // directions. First it latched: once any probe reported an update below the
  // floor, the "Update not available" banner replaced the update banner for the
  // rest of the session — no way back, no test. Then it was derived but still
  // COMMITTED a render late, and the flag's own branch returns early, so for one
  // frame the blocked banner stood in front of an update that was no longer
  // blocked. On a tablet cancelling the OS installer returns to this WebView and
  // the probe can flip inside that same frame; a latch, or a value one render
  // stale, is exactly wrong at that moment.
  //
  // So it is not state at all. Derived during render, it cannot lag the inputs it
  // is computed from, and `install` below reads the SAME value the render used.
  //
  // ⚠️ The comparison goes through `isBelowManifestFloor` for a reason that is
  // not stylistic: `currentVersion` is the string `'0.0.0'` until `getVersion()`
  // answers, and `!!currentVersion` is TRUE for it. Tested inline, a desktop
  // whose version read failed while the update check succeeded landed on
  // `compareVersions('0.0.0', minVersion) < 0` — so the FULL-SCREEN "Update not
  // available" banner took over, offering only "Download from the website", and
  // hid the in-app install the user could actually have completed. The rollback
  // effect above already skips that same sentinel; a floor is not evidence
  // unless the version under it was read.
  const versionBlocked = updateAvailable && isBelowManifestFloor(currentVersion, minVersion);

  // ── Install handler ───────────────────────────────────────────
  // The install flow (backup, rollback marker, download progress, re-entry guard)
  // lives in useUpdaterInstall: Settings -> System Diagnostics offers the same
  // update, and a second implementation would be a second set of ways to lose
  // the backup/marker pairing.
  const workspace = useWorkspace();
  const {
    installing,
    backingUp,
    installed,
    downloadPercent,
    error: installError,
    install: handleInstall,
  } = useUpdaterInstall({
    instance: updateInstance,
    blocked: versionBlocked,
    currentVersion,
    sessionToken: workspace.sessionToken,
  });

  // ── Rollback handler ──────────────────────────────────────────
  const handleRollback = useCallback(() => {
    // Open the releases INDEX, not `releases/tag/v<previousVersion>`.
    //
    // The tag page can be a 404: measured 2026-12-14, releases/tag/v0.0.41
    // responded 404. `previousVersion` is whatever build was running before
    // the install, which is a version number, not necessarily a published tag,
    // so building a tag URL from it produced a dead link exactly when the
    // operator was already dealing with a failed update. The index resolves and
    // lists whatever was actually published.
    //
    // Routed through `openExternalUrl` rather than `window.open` — see the note
    // there. `openUrl` hands the URL to the OS browser, which also focuses it,
    // so the old `win.focus()` dance has nothing left to do.
    void openExternalUrl(RELEASES_URL);
  }, []);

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

  // Every hook above has run, so this is a conditional RENDER, not a
  // conditional hook. The tablet shell does not register the desktop updater
  // plugin, so no branch below can be driven there — and `useVersionStatus`
  // cannot tell a missing plugin from an unanswered check.
  if (isTablet) return null;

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
            {/* The FTL message carries BOTH versions: the one running now and the
                one the marker recorded before the install. On this branch they
                differ — currentVersion is the OLDER build — so passing only the
                marker as "the running version" states the opposite of what the
                comparison above just found. The child is the fallback only, and
                states what the button does (opens a page) rather than claiming
                an in-place restore this banner cannot perform. */}
            <Localized
              id="update-banner-rollback-desc"
              vars={{ current: currentVersion, previous: previousVersion }}
            >
              <span>This app is running version {currentVersion}, which is older than version {previousVersion}, the version that started the update. Open the download page to install that version over this one.</span>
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

  // Priority 3: the update is INSTALLED and the app must be restarted.
  //
  // This branch exists because `downloadAndInstall()` only exits the process on
  // Windows. On macOS and Linux it installs in place and resolves, so without
  // this the banner fell straight back to Priority 4 -- a green "Update
  // available" bar for a payload that was already on disk, install button live
  // again and every tap taking another backup. `dismissed` is deliberately NOT
  // consulted: closing the message must not make an un-restarted install look
  // like it never happened.
  if (installed) {
    return (
      <div className="update-banner update-banner--warning" role="status" aria-live="polite">
        <div className="update-banner-content">
          <svg className="update-banner-icon" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
            <path d="M22 11.08V12a10 10 0 1 1-5.93-9.14" />
            <polyline points="22 4 12 14.01 9 11.01" />
          </svg>
          <span className="update-banner-text">
            <Localized id="update-banner-restart-title"><strong>Update installed:</strong></Localized>{' '}
            <Localized id="update-banner-restart-desc">
              <span>Close and reopen the app to start the new version.</span>
            </Localized>
          </span>
        </div>
      </div>
    );
  }

  // The update branch below.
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
          disabled={installing || backingUp || versionBlocked || installed}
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
          disabled={installing || backingUp}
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

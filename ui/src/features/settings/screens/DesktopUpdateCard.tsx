import { useCallback, useContext } from 'react';
import { Localized, useLocalization } from '@fluent/react';
import { Button } from '@/components/Button';
import { LocaleContext } from '@/i18n/locale-context';
import { WEBSITE_ORIGIN, openExternalUrl } from '@/api/browser';
import { useVersionStatus, resetVersionStatus } from '@/hooks/useVersionStatus';
import { isUpdaterInstallRunning, useUpdaterInstall } from '@/hooks/useUpdaterInstall';
import { useWorkspace } from '@/contexts/WorkspaceContext';
import { formatDisplayVersion } from '@/build-id';
import { isBelowManifestFloor, minVersionFromManifest } from '@/utils/updater-manifest';
import './DesktopUpdateCard.css';

/**
 * Desktop in-app updater card — Settings → System Diagnostics, one platform of
 * the same updater feature.
 *
 * WHY IT EXISTS: the desktop shell had an update BANNER and no updater SURFACE
 * in Settings. `SystemDiagnosticsScreen` mounted `UpdateSettingsCard` behind
 * `isTabletShell()`, and that card is Android-only by design (it calls the three
 * tablet commands: manifest check, resumable APK download, package-installer
 * handoff). So on Windows, macOS and Linux the diagnostics page offered nothing
 * about updates at all, and the only way to ask "is my build current, and what
 * is it?" was to dismiss or wait for a banner.
 *
 * WHAT IT DELIBERATELY DOES NOT DO: it does not probe for updates. Availability,
 * the running version and the update handle all come from `useVersionStatus`,
 * the ONE shared probe (module-level caching, so the banner and the status-bar
 * pill already share it). A second `updater.check()` here would multiply the
 * plugin's per-endpoint error logging and could disagree with the banner about
 * whether an update exists.
 *
 * The install flow is `useUpdaterInstall` — the same hook the banner uses, so
 * the pre-update backup, the rollback marker and the re-entry guard cannot drift
 * between the two surfaces.
 */
// skipcq: JS-0067 -- ES module scope, not the global scope
function desktopUpdatePrimaryLabel(
  getString: (id: string, vars?: Record<string, string>) => string,
  backingUp: boolean,
  installing: boolean,
  downloadPercent: number | null,
  error: string | null,
): string {
  return backingUp
    ? getString('settings-desktop-updater-backing-up')
    : installing && downloadPercent !== null
      ? getString('settings-desktop-updater-downloading', {
          percent: String(downloadPercent),
        })
      : installing
        ? getString('settings-desktop-updater-installing')
        : error
          ? getString('settings-desktop-updater-retry')
          : getString('settings-desktop-updater-install');
}

// skipcq: JS-0067 -- ES module scope, not the global scope
function DesktopUpdateActions({
  state,
  blocked,
  installed,
  primaryLabel,
  install,
  handleCheckAgain,
  installing,
  backingUp,
}: {
  state: string;
  blocked: boolean;
  installed: boolean;
  primaryLabel: string;
  install: () => void;
  handleCheckAgain: () => void;
  installing: boolean;
  backingUp: boolean;
}) {
  return (
    <>
    {state === 'checking' && (
      <div className="desktop-update-row">
        <div className="desktop-update-spinner" aria-hidden="true" />
        <span className="desktop-update-hint">
          <Localized id="settings-desktop-updater-checking">
            Checking for updates…
          </Localized>
        </span>
      </div>
    )}

    {state !== 'checking' && !blocked && !installed && (
      <div className="desktop-update-row">
        {state === 'update' ? (
          <Button
            variant="primary"
            onClick={install}
            disabled={installing || backingUp}
            data-testid="desktop-updater-install-btn"
          >
            {primaryLabel}
          </Button>
        ) : state === 'unknown' ? (
          // The check never answered. Saying "latest release" here is the
          // one claim this card cannot support: it is exactly what a build
          // whose endpoint 404s or whose machine is offline would read.
          <span className="desktop-update-hint desktop-update-hint--warn">
            <Localized id="settings-desktop-updater-unknown">
              Could not reach the update server. The update status of this build is unknown.
            </Localized>
          </span>
        ) : (
          <span className="desktop-update-hint">
            <Localized id="settings-desktop-updater-up-to-date">
              This build is the latest release. The app also checks on its own at startup.
            </Localized>
          </span>
        )}
        <Button
          variant="secondary"
          onClick={handleCheckAgain}
          disabled={installing || backingUp}
          data-testid="desktop-updater-recheck-btn"
        >
          <Localized id="settings-desktop-updater-check-again">Check again</Localized>
        </Button>
      </div>
    )}
    </>
  );
}

export function DesktopUpdateCard() {
  const { l10n } = useLocalization();
  const { state, currentVersion, buildId, availableVersion, instance } = useVersionStatus();

  // The compatibility floor is a MANIFEST field (read from Update.rawJson), and
  // the LOWEST announced value wins — see minVersionFromManifest. A build below
  // it must not install from here, which is the same rule the banner applies.
  //
  // ⚠️ Both halves are read through `isBelowManifestFloor` because `currentVersion`
  // is the string `'0.0.0'` until `getVersion()` answers — and that sentinel is a
  // NON-EMPTY string, so the inline `!!currentVersion` this replaced accepted it.
  // A desktop whose version read failed while the update check succeeded
  // therefore showed the refusal box below instead of the install button, and
  // told the operator to download a build from the website for a floor nobody
  // could confirm applied.
  const minVersion = minVersionFromManifest(instance?.rawJson);
  const blocked = state === 'update' && isBelowManifestFloor(currentVersion, minVersion);

  const workspace = useWorkspace();
  const { installing, backingUp, installed, downloadPercent, error, install } = useUpdaterInstall({
    instance,
    blocked,
    currentVersion,
    sessionToken: workspace.sessionToken,
  });

  // The website is path-prefixed (/en/..., /id/...), so the download link needs
  // the active locale: a bare origin lands on the Astro root, which 404s.
  const locale = useContext(LocaleContext)?.locale ?? 'en';

  // A re-check calls resetVersionStatus(), which releases the shared Update
  // handle a running install is holding (StatusBar's pill guard does the same
  // for the same reason). The buttons are disabled while install works, but a
  // programmatic click or a state change from the banner must not slip past.
  const handleCheckAgain = useCallback(() => {
    if (isUpdaterInstallRunning()) return;
    resetVersionStatus();
  }, []);

  // The floor's own copy says "Download the current version from the website",
  // and until this button existed the blocked branch rendered NO control at all
  // (the `!blocked` guard below hid the whole row, retry included). An
  // instruction with no affordance is the same dead end the tablet card had.
  const handleDownloadFromWebsite = useCallback(() => {
    void openExternalUrl(`${WEBSITE_ORIGIN}/${locale}/download/`);
  }, [locale]);

  const primaryLabel = desktopUpdatePrimaryLabel(
    (id, vars) => l10n.getString(id, vars),
    backingUp,
    installing,
    downloadPercent,
    error,
  );

  return (
    <div className="desktop-update-card" data-testid="desktop-update-card">
      <div className="desktop-update-header">
        <div>
          <h2 className="desktop-update-title">
            <Localized id="settings-desktop-updater-title">Application Updates</Localized>
          </h2>
          <p className="desktop-update-subtitle">
            <Localized id="settings-desktop-updater-subtitle">
              Check whether this build is current and install a newer release in place. A
              database backup is taken before anything is replaced.
            </Localized>
          </p>
        </div>
        <div className="desktop-update-versions">
          <span className="desktop-update-badge">
            <Localized
              id="settings-desktop-updater-current-version"
              vars={{ version: formatDisplayVersion(currentVersion, currentVersion, buildId) }}
            >
              Current version
            </Localized>
          </span>
          {availableVersion && (
            <span className="desktop-update-badge desktop-update-badge--available">
              <Localized
                id="settings-desktop-updater-available-version"
                vars={{ version: availableVersion }}
              >
                Available version
              </Localized>
            </span>
          )}
        </div>
      </div>

      <div className="desktop-update-body">
        {installed && (
          // macOS and Linux install in place and return, so the payload is on
          // disk while the OLD process keeps running. Without this the card
          // snapped back to "latest release"-style controls for a build that
          // had already been replaced, and its install button re-offered an
          // install that would take a second backup. There is no in-app
          // relaunch: tauri-plugin-process is not a dependency, and reloading
          // the webview would NOT start the new binary.
          <div className="desktop-update-banner desktop-update-banner--warning" role="status" aria-live="polite">
            <p className="desktop-update-banner-text">
              <Localized id="settings-desktop-updater-installed">
                The update is installed. Close and reopen the app to start the new version.
              </Localized>
            </p>
          </div>
        )}

        {blocked && (
          // The floor is a REFUSAL here, because unlike the tablet the desktop
          // plugin would happily install a build the manifest says is too old to
          // run against current data. Say why rather than offering a dead button.
          <div className="desktop-update-banner desktop-update-banner--warning" role="alert">
            <p className="desktop-update-banner-text">
              <Localized
                id="settings-desktop-updater-below-minimum"
                vars={{ minimum: minVersion ?? '' }}
              >
                This release cannot be installed from this build.
                Download the current version from the website.
              </Localized>
            </p>
            <div className="desktop-update-row">
              <Button
                variant="primary"
                onClick={handleDownloadFromWebsite}
                data-testid="desktop-updater-download-website-btn"
              >
                <Localized id="settings-desktop-updater-download-website">
                  Open the download page
                </Localized>
              </Button>
              <Button
                variant="secondary"
                onClick={handleCheckAgain}
                disabled={installing || backingUp}
                data-testid="desktop-updater-recheck-btn"
              >
                <Localized id="settings-desktop-updater-check-again">Check again</Localized>
              </Button>
            </div>
          </div>
        )}

        <DesktopUpdateActions
          state={state}
          blocked={blocked}
          installed={installed}
          primaryLabel={primaryLabel}
          install={install}
          handleCheckAgain={handleCheckAgain}
          installing={installing}
          backingUp={backingUp}
        />
        {error && (
          <p className="desktop-update-error" role="alert">
            <Localized id="settings-desktop-updater-error" vars={{ error }}>
              The update did not install.
            </Localized>
          </p>
        )}
      </div>
    </div>
  );
}

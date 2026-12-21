// ── Android In-App Self-Updater IPC ─────────────────────────────────

import { loggedInvoke } from '@/utils/logged-invoke';

/**
 * Result of checking for application updates.
 *
 * Mirrors \`UpdateCheckResult\` in
 * \`apps/mobile-tauri/src/commands/updater.rs\`, which serialises with
 * \`#[serde(rename_all = "camelCase")]\` and which the Rust wire-key test pins.
 * The names here ARE the contract — before that pin existed the two sides
 * disagreed, and this card read \`undefined\` for every field on a real tablet:
 * "up to date" shown for a published update, and no URL to download.
 */
export interface UpdateCheckResult {
  updateAvailable: boolean;
  currentVersion: string;
  latestVersion: string;
  releaseNotes?: string | null;
  downloadUrl?: string | null;
  sha256?: string | null;
  fileSizeBytes?: number | null;
  abiMatched?: string | null;
  /**
   * Minimum version this release still supports, echoed from the manifest.
   *
   * The tablet card must not treat this as decoration: a build below it needs a
   * reinstall, and the field was parsed on both sides while nothing read it.
   */
  minSupportedVersion?: string | null;
  /**
   * The running build is BELOW `minSupportedVersion`.
   *
   * Computed in Rust (`decide_update`) rather than here, so the tablet, the
   * dev-mock and any future shell cannot disagree about what the floor means.
   * Note it does NOT suppress `downloadUrl` — the devices furthest behind are
   * the ones that most need the download.
   */
  belowMinSupported: boolean;
  /**
   * A NEWER release exists but carries no build for this device's ABI.
   *
   * `updateAvailable` is false in that case — correctly, because there is
   * nothing installable — so without this flag the card printed "Your
   * application is up to date" for a tablet the release had left behind.
   * Distinct from an older manifest, which is not a missing build.
   */
  releaseWithoutAsset: boolean;
}

/** Payload emitted on update-download-progress Tauri event. */
export interface DownloadProgressPayload {
  receivedBytes: number;
  totalBytes: number;
  percentage: number;
  speedBytesPerSec: number;
  etaSeconds: number;
}

/**
 * Result of preparing update (backup created, ready for OS installer).
 *
 * Mirrors \`PrepareUpdateResult\` in
 * \`apps/mobile-tauri/src/commands/updater.rs\`, which serialises with
 * camelCase. The flag is \`ready\`, not \`success\`, and \`backupPath\` is nullable
 * in the DTO — the command fails closed when the backup cannot be written, so
 * only a success arrives here today.
 */
export interface PrepareUpdateResult {
  ready: boolean;
  backupPath: string | null;
  apkPath: string;
  previousVersion: string;
}

/** Android native bridge exposed via WebView JavascriptInterface. */
export interface KasirmuNativeBridge {
  canRequestPackageInstalls?: () => boolean;
  openInstallPermissionSettings?: () => void;
  launchPackageInstaller?: (apkFilePath: string) => boolean;
  isQrisNotificationListenerEnabled?: () => boolean;
  openNotificationListenerSettings?: () => void;
  getRecentQrisPayments?: () => string;
}

declare global {
  interface Window {
    __kasirmuNative?: KasirmuNativeBridge;
  }
}

/**
 * Check if a newer version is available.
 * Scoped by session token (SETTINGS_READ permission required).
 */
export const checkAppUpdate = (
  sessionToken: string,
  customManifestUrl?: string | null,
): Promise<UpdateCheckResult> =>
  loggedInvoke<UpdateCheckResult>('check_app_update', {
    sessionToken,
    customManifestUrl: customManifestUrl ?? null,
  });

/**
 * Start or resume downloading an APK update.
 * Emits `update-download-progress` events.
 * Scoped by session token (SETTINGS_EDIT permission required).
 */
export const startApkDownload = (
  sessionToken: string,
  url: string,
  expectedSha256: string,
  fileName: string,
  expectedSizeBytes: number,
): Promise<string> =>
  loggedInvoke<string>('start_apk_download', {
    sessionToken,
    url,
    expectedSha256,
    fileName,
    expectedSizeBytes,
  });

/**
 * Verify DB, create pre-update SQLite backup, and save updater settings.
 * Returns the final APK path and backup snapshot path.
 * Scoped by session token (SETTINGS_EDIT permission required).
 */
export const prepareAndLaunchUpdate = (
  sessionToken: string,
  apkPath: string,
): Promise<PrepareUpdateResult> =>
  loggedInvoke<PrepareUpdateResult>('prepare_and_launch_update', {
    sessionToken,
    apkPath,
  });

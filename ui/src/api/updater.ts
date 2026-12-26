// ── Android In-App Self-Updater IPC ─────────────────────────────────
//
// Specta migration: the updater trio is tablet-only, collected on
// the mobile shell (generated/tablet.ts), so these wrappers reject on
// desktop exactly as the hand-invoked calls did. Generated calls
// route through loggedInvoke; wrapper signatures are preserved.
// `DownloadProgressPayload` rides the `update-download-progress`
// event and is typ-exported into the tablet bindings.
//
// Wire truth the hand mirror got wrong: `UpdateCheckResult` carries
// `releaseDate` and every Option field is required-nullable, not
// optional; `DownloadProgressPayload.percentage` is the f64 specta
// shape `number | null`.

import { commands } from './generated/tablet';
import type {
  DownloadProgressPayload as GeneratedDownloadProgressPayload,
  PrepareUpdateResult_Serialize,
  UpdateCheckResult_Serialize,
} from './generated/tablet';

/** Result of checking for application updates (generated). */
export type UpdateCheckResult = UpdateCheckResult_Serialize;

/** Payload emitted on update-download-progress Tauri event (generated). */
export type DownloadProgressPayload = GeneratedDownloadProgressPayload;

/** Result of preparing update (backup created, ready for OS installer) (generated). */
export type PrepareUpdateResult = PrepareUpdateResult_Serialize;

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
): Promise<UpdateCheckResult> => commands.checkAppUpdate(sessionToken, customManifestUrl ?? null);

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
  commands.startApkDownload(sessionToken, url, expectedSha256, fileName, expectedSizeBytes);

/**
 * Verify DB, create pre-update SQLite backup, and save updater settings.
 * Returns the final APK path and backup snapshot path.
 * Scoped by session token (SETTINGS_EDIT permission required).
 */
export const prepareAndLaunchUpdate = (
  sessionToken: string,
  apkPath: string,
): Promise<PrepareUpdateResult> => commands.prepareAndLaunchUpdate(sessionToken, apkPath);

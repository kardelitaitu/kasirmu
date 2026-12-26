// ── System: ping, version info ───────────────────────────────────
//
// Specta migration: DTOs are generated from Rust (generated/tablet.ts;
// both shells register the shared health doors, notify_memory_pressure
// is tablet-only). Wire truth the hand mirror got wrong: VersionInfo
// carries `rust_version` (snake_case, no serde rename), not
// `rustVersion`. CrashReport optional fields are required-nullable on
// the Deserialize shape; the payload type keeps them optional and the
// wrapper fills nulls.

import { commands } from './generated/tablet';
import type {
  CrashReport_Deserialize,
  DiagnosticExportResult as GeneratedDiagnosticExportResult,
  StorageHealthResult,
  VersionInfo as GeneratedVersionInfo,
} from './generated/tablet';

/** Placeholder type for the ping command (returns "pong" as a string). */
export interface PingResult {
  // ping returns "pong" as a string
}

/** Application version and build information (generated). */
export type VersionInfo = GeneratedVersionInfo;

/** Ping the backend to verify connectivity. Returns "pong" on success. */
export const ping = (): Promise<string> => commands.ping();

/** Get the application version and build details. */
export const getVersion = (): Promise<VersionInfo> => commands.version();

/** Get application version resolved from a session token. ADR #7. Falls back to unscoped version if version_scoped is unavailable. */
export const getVersionScoped = (sessionToken: string): Promise<VersionInfo> =>
  commands.versionScoped(sessionToken).catch((err) => {
    const msg = typeof err === 'string' ? err : err instanceof Error ? err.message : String(err ?? '');
    if (msg.includes('version_scoped') || msg.toLowerCase().includes('not found')) {
      return getVersion();
    }
    throw err;
  });

/** Get the local IP address of the device. */
export const getLocalIp = (): Promise<string> => commands.getLocalIp();

/** Get the stable device identifier (hostname) for terminal binding. */
export const getDeviceId = (): Promise<string> => commands.getDeviceId();

/**
 * Subscribe to `kasirmu://reconnect` broadcasts (fired when window regains focus
 * after being backgrounded or suspended, e.g. on Android WebView resume).
 */
export const onAppReconnect = async (
  handler: () => void,
): Promise<() => void> => {
  try {
    const { listen } = await import('@tauri-apps/api/event');
    const unlisten = await listen('kasirmu://reconnect', () => handler());
    return unlisten;
  } catch {
    return () => {};
  }
};

/** Storage health status and capacity info (generated). */
export type StorageHealth = StorageHealthResult;

/** Check storage capacity and low space warning (< 500 MB). */
export const getStorageHealth = (): Promise<StorageHealth> => commands.getStorageHealth();

/** Diagnostic export archive result (generated). */
export type DiagnosticExportResult = GeneratedDiagnosticExportResult;

/** Pick output path for diagnostic archive (.zip) via native file dialog. */
export const pickDiagnosticExportPath = async (): Promise<string | null> => {
  const { save } = await import('@tauri-apps/plugin-dialog');
  const { cachePathFor, isContentUri } = await import('@/api/file-bridge');
  const chosen = await save({
    defaultPath: `kasirmu_diagnostics_${new Date().toISOString().slice(0, 10)}.zip`,
    filters: [{ name: 'Zip Archive', extensions: ['zip'] }],
  });
  if (!chosen) return null;
  if (!isContentUri(chosen)) return chosen;
  return cachePathFor('diagnostics', '.zip');
};

/** Export diagnostic archive (.zip) containing system telemetry, sync stats, and sanitized logs. */
export const exportDiagnostics = (
  sessionToken: string,
  outputPath: string,
): Promise<DiagnosticExportResult> => commands.exportDiagnostics(sessionToken, outputPath);

/** Payload for crash telemetry reporting (kind narrowed UI-side). */
export interface CrashReportPayload {
  timestamp: string;
  kind: 'panic' | 'unhandled_rejection' | 'window_error' | 'react_error_boundary';
  message: string;
  stack?: string | undefined;
  componentStack?: string | undefined;
  location?: string | undefined;
  appVersion?: string | undefined;
  shell?: string | undefined;
}

/** Record fatal frontend or runtime crash telemetry report without sensitive PII. */
export const recordCrashReport = (report: CrashReportPayload): Promise<void> =>
  commands
    .recordCrashReport({
      timestamp: report.timestamp,
      kind: report.kind,
      message: report.message,
      stack: report.stack ?? null,
      componentStack: report.componentStack ?? null,
      location: report.location ?? null,
      appVersion: report.appVersion ?? null,
      shell: report.shell ?? null,
    } satisfies CrashReport_Deserialize)
    .then(() => undefined);

/**
 * Notify the native backend of Android OS memory pressure callbacks (`onTrimMemory` / `onLowMemory`).
 *
 * Levels >= 10 cause non-essential background daemons (such as background sync and sweeps)
 * to temporarily back off, preserving process RAM and thread pool resources for cashier checkout.
 * Tablet-only door: rejects on desktop exactly as the hand-invoked call did.
 */
export const notifyMemoryPressure = (level: number): Promise<void> =>
  commands.notifyMemoryPressure(level).then(() => undefined);

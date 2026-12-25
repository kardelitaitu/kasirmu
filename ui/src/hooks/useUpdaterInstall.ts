//! `useUpdaterInstall` — the ONE in-app update install flow.
//!
//! Two surfaces offer a desktop update: the banner (`app/UpdateBanner.tsx`) and
//! Settings -> System Diagnostics (`settings/screens/DesktopUpdateCard.tsx`).
//! Both can be mounted at once, and the state below is shared between them for
//! exactly that reason — see `SHARED STATE`.
//!
//! What the flow does: take a database backup, write the rollback marker, then
//! hand off to `downloadAndInstall`, which downloads and installs.
//!
//! `downloadAndInstall()` does NOT always restart the app. Windows launches the
//! NSIS/MSI installer and calls `std::process::exit(0)`; macOS and Linux install
//! in place and RESOLVE, leaving the old process running (== macOS `install_inner`
//! at tauri-plugin-updater-2.10.1/src/updater.rs:1217-1310, Linux :968-1142,
//! Windows exit at :865). So 'the promise resolved' means INSTALLED, not 'the
//! new build is running', and the hook reports exactly that.
//!
//! ## SHARED STATE
//!
//! The state lives in a module-level store, not in per-component `useState`,
//! because two live instances of this hook are two independent truth values for
//! one install. With per-component state, installing from the banner left the
//! Settings card showing a live "Install update" button for a payload already
//! downloading — a second click took a second database backup and raced a
//! second installer over the same download directory. The re-entry guard could
//! not help: it guarded one instance. Sharing the store is also what makes the
//! re-entry guard mean what its name says.
//!
//! The CALLER still decides whether an install is allowed at all: the
//! compatibility floor and the update handle are inputs, so the banner decides
//! them from the manifest and the Settings card from the same shared probe.

import { useCallback, useSyncExternalStore } from 'react';
import type { Update } from '@tauri-apps/plugin-updater';
import { releaseUpdateHandle } from '@/utils/updater-handle';
import { createBackup } from '@/api/data';
import { plainErrorMessage } from '@/utils/app-error';
import {
  LAST_BACKUP_KEY,
  PREVIOUS_VERSION_KEY,
  persistUpdaterSetting,
} from '@/utils/updater-manifest';

/**
 * Total budget for one desktop payload download, in milliseconds.
 *
 * The plugin's JS `DownloadOptions.timeout` maps to `ClientBuilder::timeout`
 * (tauri-plugin-updater 2.10.1 commands.rs:175-177 -> updater.rs:670-672),
 * a TOTAL deadline from connect through the last body byte — not a per-read
 * inactivity ceiling. `useVersionStatus` already passes `CHECK_TIMEOUT_MS`
 * for its 15 s manifest request; this is the download's equivalent. Without
 * it `Update.timeout` stays `None` and the reqwest client has no timeout of
 * any kind, so a socket that connects and then stops sending leaves
 * `downloadAndInstall()` pending forever. The shared store then stays
 * `installing: true` on every surface (banner and Settings card), the Install
 * button is disabled on both, and there is no cancel control: the only escape
 * is killing the app.
 *
 * 30 minutes is generous on purpose: this is a whole-request deadline, so the
 * value has to cover a real payload on a slow shop link rather than only a
 * healthy one (a 100 MB payload needs ~0.9 Mbit/s to fit in 15 minutes). It is
 * still finite: a dead connection surfaces as a retryable error instead of a
 * permanent spinner. The per-read ceiling the Android downloader uses
 * (`DOWNLOAD_READ_TIMEOUT`, 30 s) cannot be set from JS — `DownloadOptions`
 * exposes only this total deadline.
 */
export const DOWNLOAD_TIMEOUT_MS = 30 * 60 * 1000;

/** What an install attempt is doing right now. */
export interface UpdaterInstallSnapshot {
  /** Install handed off (or attempting to); the app may restart. */
  installing: boolean;
  /**
   * The downloaded update is INSTALLED and the app must be restarted to run it.
   *
   * Distinct from `installing`, which only says a transfer/handoff is running.
   * `downloadAndInstall()` RESOLVES on macOS and Linux — both install in place
   * and return `Ok(())` without exiting (only Windows calls
   * `std::process::exit(0)`). Treating the bare resolution as success left those
   * two platforms showing a live "Update available" banner for a build that was
   * already replaced on disk, with the install button ready again.
   */
  installed: boolean;
  /** The pre-update database backup is being written. */
  backingUp: boolean;
  /** Download progress 0–100, or null before the transfer reports a total. */
  downloadPercent: number | null;
  /** Operator-facing failure text, or null. */
  error: string | null;
}

/** The shared state plus the action, as every consumer receives it. */
export interface UpdaterInstallState extends UpdaterInstallSnapshot {
  /**
   * Run the install. Never throws; failures land in `error`.
   *
   * Does nothing when `blocked` is true, when no update handle was supplied, or
   * when an attempt is already running — the caller's UI is expected to have
   * disabled the control, and these checks exist so a stale click cannot slip
   * past it.
   */
  install: () => Promise<void>;
}

/** Inputs the caller decides, because they differ per surface. */
export interface UpdaterInstallOptions {
  /** The update handle from the shared probe; null when none is available. */
  instance: Update | null;
  /** The running build is below the manifest floor, so installing is refused. */
  blocked: boolean;
  /** Running app version, used for the rollback marker. */
  currentVersion: string;
  /** Workspace session token for the scoped pre-update backup (BR-S1). */
  sessionToken: string | null;
}

// ── The shared store ──────────────────────────────────────────────

const INITIAL: UpdaterInstallSnapshot = {
  installing: false,
  installed: false,
  backingUp: false,
  downloadPercent: null,
  error: null,
};

let snapshot: UpdaterInstallSnapshot = INITIAL;
const listeners = new Set<() => void>();
/**
 * Synchronous mirror of `installing`.
 *
 * A module variable rather than the snapshot, because two taps land in ONE
 * tick: both read the pre-render value, so the state flag alone lets the second
 * click through and starts a second backup + installer.
 */
let running = false;

function emit(next: UpdaterInstallSnapshot): void {
  snapshot = next;
  for (const listener of listeners) listener();
}

function patch(changes: Partial<UpdaterInstallSnapshot>): void {
  emit({ ...snapshot, ...changes });
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot(): UpdaterInstallSnapshot {
  return snapshot;
}

async function runInstall({
  instance,
  blocked,
  currentVersion,
  sessionToken,
}: UpdaterInstallOptions): Promise<void> {
  if (!instance) return;

  // 1. Version compatibility gate. The caller's control should already be
  //    disabled; this is the second line, because the flag can change between
  //    the render that drew the button and the click that lands on it.
  if (blocked) return;

  // 2. Re-entry guard, shared by every surface. `downloadAndInstall()`
  //    downloads and installs (and on Windows exits the process), and it is
  //    preceded by a full database backup — so a replay takes two backups of
  //    the same store, writes the backup marker twice and then races two
  //    installers over one download directory.
  if (running) return;
  running = true;
  emit({ ...INITIAL, installing: true, backingUp: true });

  try {
    // 3. Back up the database before touching the installed build.
    if (!sessionToken) {
      throw new Error('Sign in to a workspace before installing the update');
    }
    const backupResult = await createBackup(sessionToken);
    const currentVer = currentVersion || 'unknown';

    // 4. Store the rollback marker: which build was running, and which backup
    //    belongs to it. The banner's boot effect clears both once the new
    //    build is running; nothing else may write them.
    persistUpdaterSetting(PREVIOUS_VERSION_KEY, currentVer);
    persistUpdaterSetting(LAST_BACKUP_KEY, backupResult.path);

    patch({ backingUp: false });

    // 5. Install (Tauri downloads + installs + restarts). The callback fires
    //    for Started / Progress / Finished; only Progress carries a chunk
    //    length, and the total arrives once at Started.
    let total = 0;
    let received = 0;
    await instance.downloadAndInstall((event) => {
      if (event.event === 'Started') {
        total = event.data.contentLength ?? 0;
        patch({ downloadPercent: total > 0 ? 0 : null });
        return;
      }
      if (event.event !== 'Progress') return;
      received += event.data.chunkLength;
      // Without a Content-Length there is no percentage to show, and a made-up
      // one (spinner-as-0%, or bytes-only) is worse than none.
      if (total <= 0) return;
      patch({ downloadPercent: Math.min(100, Math.round((received / total) * 100)) });
    }, { timeout: DOWNLOAD_TIMEOUT_MS });

    // 6. The payload is verified and INSTALLED. On Windows the plugin already
    //    exited the process above (this line is unreachable there); on macOS
    //    and Linux it returns and the new build is on disk but NOT running.
    //    Saying so is the difference between a finished update and a banner
    //    that keeps offering one that already happened.
    running = false;
    patch({ installing: false, downloadPercent: null, installed: true });

    // The plugin's download_and_install never closes the Update resource it was
    // handed, and JS Resource has no finalizer, so the handle stays in the
    // webview's resource table until the next probe reset. A successful install
    // has no further use for this handle; release it now. Failures keep it on
    // purpose: the retry button re-enters with the SAME handle, and a released
    // rid cannot be downloaded from again.
    releaseUpdateHandle(instance);
  } catch (err) {
    // Installation failed — the surface stays usable for a retry.
    running = false;
    patch({
      installing: false,
      backingUp: false,
      downloadPercent: null,
      error: plainErrorMessage(err, 'Update failed'),
    });
  }
}

/**
 * Whether an install attempt is currently running.
 *
 * Exported for surfaces that can ask the shared version probe to reset — the
 * status bar's version pill. Resetting mid-install drops the store's Update
 * handle, makes the banner's `updateAvailable` false so the banner disappears
 * while the download/install continues, and starts a fresh probe whose answer
 * can only describe the build before the install finishes. The desktop
 * Settings card already disables its own Check again control while
 * `installing || backingUp`; `running` is true for that same whole span,
 * including the backup, so the pill can use the same guard synchronously.
 */
export function isUpdaterInstallRunning(): boolean {
  return running;
}

/**
 * Drop the shared install state.
 *
 * Test seam: the store is a module singleton, so without this the first case's
 * settled `installed` would be every later case's starting state. Production
 * runs one install per process and the process restarts after it, so nothing
 * else needs to clear it.
 */
export function resetUpdaterInstall(): void {
  running = false;
  emit({ ...INITIAL });
}

/**
 * The shared install flow.
 *
 * Ordering is load-bearing: the backup is taken BEFORE `downloadAndInstall`
 * (a failed backup must abort while the old build still runs) and both markers
 * are written before the handoff (after it, the app may already be restarting).
 */
export function useUpdaterInstall({
  instance,
  blocked,
  currentVersion,
  sessionToken,
}: UpdaterInstallOptions): UpdaterInstallState {
  const state = useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
  const install = useCallback(
    () => runInstall({ instance, blocked, currentVersion, sessionToken }),
    [instance, blocked, currentVersion, sessionToken],
  );
  return { ...state, install };
}

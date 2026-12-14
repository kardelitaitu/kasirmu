//! `useUpdaterInstall` — the ONE in-app update install flow.
//!
//! Two surfaces offer a desktop update: the banner (`app/UpdateBanner.tsx`) and
//! Settings → System Diagnostics. They must not each grow their own copy of
//! this: the flow takes a database backup, writes the rollback marker, then
//! hands off to `downloadAndInstall`, which downloads, installs AND restarts
//! the app — so a second, slightly different implementation is a second set of
//! ways to lose the backup/marker pairing.
//!
//! The hook owns the transient states (installing / backing up / download
//! percent / error) and the re-entry guard. The CALLER owns whether an install
//! is allowed at all: the compatibility floor and the update handle are inputs,
//! so the banner keeps deciding them from the manifest and the Settings card
//! keeps deciding them from the same shared probe.

import { useCallback, useRef, useState } from 'react';
import type { Update } from '@tauri-apps/plugin-updater';
import { createBackup } from '@/api/data';
import { plainErrorMessage } from '@/utils/app-error';
import {
  LAST_BACKUP_KEY,
  PREVIOUS_VERSION_KEY,
  persistUpdaterSetting,
} from '@/utils/updater-manifest';

/** What an install attempt is doing right now. */
export interface UpdaterInstallState {
  /** Install handed off (or attempting to); the app may restart. */
  installing: boolean;
  /** The pre-update database backup is being written. */
  backingUp: boolean;
  /** Download progress 0–100, or null before the transfer reports a total. */
  downloadPercent: number | null;
  /** Operator-facing failure text, or null. */
  error: string | null;
  /**
   * Run the install. Never throws; failures land in `error`.
   *
   * Does nothing when `blocked` is true or no update handle was supplied — the
   * caller's UI is expected to have disabled the control, and this check exists
   * so a stale click cannot slip past it.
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
}

/**
 * The shared install flow.
 *
 * Ordering is load-bearing: the backup is taken BEFORE `downloadAndInstall`
 * (a failed backup must abort while the old build still runs), both markers are
 * written before the handoff (after it, the app may already be restarting), and
 * the re-entry guard is a ref rather than state because two taps in one tick
 * both see the pre-render value.
 */
export function useUpdaterInstall({
  instance,
  blocked,
  currentVersion,
}: UpdaterInstallOptions): UpdaterInstallState {
  const [installing, setInstalling] = useState(false);
  const [backingUp, setBackingUp] = useState(false);
  const [downloadPercent, setDownloadPercent] = useState<number | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Synchronous mirror of `installing` — see the re-entry guard below. */
  const installingRef = useRef(false);

  const install = useCallback(async () => {
    if (!instance) return;

    // 1. Version compatibility gate. The caller's control should already be
    //    disabled; this is the second line, because the flag can change between
    //    the render that drew the button and the click that lands on it.
    if (blocked) return;

    // 2. Re-entry guard. `downloadAndInstall()` downloads, installs AND
    //    RESTARTS the app, and it is preceded by a full database backup — so a
    //    replay takes two backups of the same store, writes the backup marker
    //    twice and then races two installers over one download directory. The
    //    state flag is committed on the next render, after the second tap.
    if (installingRef.current) return;
    installingRef.current = true;
    setInstalling(true);
    setBackingUp(true);
    setError(null);
    setDownloadPercent(null);

    try {
      // 3. Back up the database before touching the installed build.
      const backupResult = await createBackup();
      const currentVer = currentVersion || 'unknown';

      // 4. Store the rollback marker: which build was running, and which backup
      //    belongs to it. The banner's boot effect clears both once the new
      //    build is running; nothing else may write them.
      persistUpdaterSetting(PREVIOUS_VERSION_KEY, currentVer);
      persistUpdaterSetting(LAST_BACKUP_KEY, backupResult.path);

      setBackingUp(false);

      // 5. Install (Tauri downloads + installs + restarts). The callback fires
      //    for Started / Progress / Finished; only Progress carries a chunk
      //    length, and the total arrives once at Started.
      let total = 0;
      let received = 0;
      await instance.downloadAndInstall((event) => {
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
      // Installation failed — the surface stays usable for a retry.
      installingRef.current = false;
      setInstalling(false);
      setBackingUp(false);
      setDownloadPercent(null);
      setError(plainErrorMessage(err, 'Update failed'));
    }
  }, [instance, blocked, currentVersion]);

  return { installing, backingUp, downloadPercent, error, install };
}

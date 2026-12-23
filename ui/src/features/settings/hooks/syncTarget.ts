/**
 * Why a sync settings save cannot succeed, as the FTL message id to show, or
 * `null` when the pair is saveable.
 *
 * Mirrors the backend rule (`validate_sync_target` in
 * `crates/kasirmu-bridge/src/sync.rs`): enabling sync requires a server URL.
 * Checking it here first means the operator sees the reason instead of the
 * generic "save failed" toast, and the doomed IPC never fires.
 *
 * The message id is REUSED, not invented: `settings-sync-not-configured`
 * already tells the operator to enter a server URL, and the locale catalogs
 * already carry it.
 */
export function syncTargetProblem(input: {
  serverUrl: string | null | undefined;
  enabled: boolean;
}): string | null {
  if (!input.enabled) {
    return null;
  }
  return (input.serverUrl ?? '').trim() === '' ? 'settings-sync-not-configured' : null;
}

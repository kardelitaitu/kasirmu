// ── Updater handle release ─────────────────────────────────────────
//
// Shared by the probe hook (which drops handles on reset/superseded probes)
// and the install hook (which releases the handle after a successful install).

import type { Update } from '@tauri-apps/plugin-updater';

/**
 * Release a Tauri updater handle the shared store is about to drop.
 *
 * `updater.check()` adds an `Update` object to the webview's resource table and
 * hands JS a `Resource` whose only release path is `.close()` — there is no
 * finalizer (@tauri-apps/api core.js Resource has a WeakMap rid, not a
 * FinalizationRegistry), so a handle that is overwritten stays in Rust memory
 * for the life of the webview. `resetVersionStatus` is reachable from the
 * status pill, the Settings card and the unknown-retry path, so an operator
 * pressing "check again" on an available release minted one handle per press.
 *
 * Best effort on purpose: the handle is already unreachable from the store, and
 * a close that rejects must not break the reset or the probe that follows.
 * Test doubles and older plugin versions may not carry `close`.
 */
export function releaseUpdateHandle(instance: Update | null): void {
  if (!instance || typeof instance.close !== 'function') return;
  void Promise.resolve()
    .then(() => instance.close())
    .catch(() => {});
}


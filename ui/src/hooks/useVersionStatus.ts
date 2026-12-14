//! `useVersionStatus` — current app version + update availability.
//!
//! Reads the running app version via the Tauri core API and checks for
//! updates via `@tauri-apps/plugin-updater`. Returns a two-state result
//! (latest / update available) plus the version strings for display.
//!
//! **ONE probe per app session, shared by every consumer.** `updater.check()`
//! walks every endpoint in `tauri.conf.json` and logs an error per endpoint
//! that does not answer with a success status, so a per-component probe
//! multiplied that noise by the number of mounted consumers — and by
//! `React.StrictMode`'s double-invoke in dev. The check now runs once, its
//! settled result is reused, and the update handle is exposed so the update
//! banner can consume this hook instead of issuing a second probe of its own.

import { useSyncExternalStore } from 'react';
import { getVersion } from '@/api/tauri';
import { buildId } from '@/build-id';
import type { Update } from '@tauri-apps/plugin-updater';

export type VersionState = 'checking' | 'latest' | 'update';

export interface VersionStatusInfo {
  state: VersionState;
  /** The currently running app version (e.g. "0.0.39"). */
  currentVersion: string;
  /**
   * The commit this bundle was built from, e.g. "334f7f1" or "334f7f1+dirty".
   *
   * `currentVersion` is a RELEASE number and does not move between builds of
   * the same release, so it cannot tell two APKs apart. This can. `+dirty`
   * means the tree had uncommitted edits, so the code is NOT what that commit
   * contains. Exposed here rather than read directly by each caller so every
   * surface reports one value from one source.
   */
  buildId: string;
  /** The available update version, if any. */
  availableVersion: string | null;
  /**
   * The update handle, for consumers that install it (the update banner).
   * Non-null exactly when `state === 'update'`.
   */
  instance: Update | null;
}

// ── The shared probe (module singleton) ───────────────────────────
//
// `useSyncExternalStore` requires `getSnapshot` to be referentially stable
// between changes, so `snapshot` is replaced as a whole rather than mutated.

const INITIAL: VersionStatusInfo = {
  state: 'checking',
  currentVersion: '0.0.0',
  // Available synchronously: the build id is a compile-time constant, not a
  // probe result, so it is present from the first render rather than arriving
  // with the version. A footer can therefore show it while 'checking'.
  buildId: buildId(),
  availableVersion: null,
  instance: null,
};

let snapshot: VersionStatusInfo = INITIAL;
let inFlight: Promise<void> | null = null;
/**
 * Bumped by `resetVersionStatus`. A probe captures its generation and drops
 * its result if the store was reset while it was in flight, so a late
 * resolution can never overwrite a fresher probe's answer.
 */
let generation = 0;
const listeners = new Set<() => void>();

function emit(next: VersionStatusInfo): void {
  snapshot = next;
  for (const listener of listeners) listener();
}

async function probe(gen: number): Promise<void> {
  // Version first, and a failed read is a fallback rather than a reason to
  // skip the update check — the two are independent facts, so one throwing
  // must not erase the other's answer.
  let currentVersion = '0.0.0';
  try {
    currentVersion = await getVersion();
  } catch {
    currentVersion = '0.0.0';
  }

  try {
    const updater = await import('@tauri-apps/plugin-updater');
    const update = await updater.check();
    if (gen !== generation) return;
    if (update) {
      emit({
        state: 'update',
        currentVersion,
        buildId: buildId(),
        availableVersion: update.version,
        instance: update,
      });
      return;
    }
  } catch {
    // Updater plugin not available (browser / dev) — not an update.
  }

  if (gen !== generation) return;
  emit({
    state: 'latest',
    currentVersion,
    buildId: buildId(),
    availableVersion: null,
    instance: null,
  });
}

/** Start the probe unless one is running or an answer is already settled. */
function ensureProbe(): void {
  if (inFlight || snapshot.state !== 'checking') return;
  const gen = generation;
  const run: Promise<void> = probe(gen).finally(() => {
    // Identity check, not a blind clear: a probe superseded by a reset must
    // not null out the marker belonging to the probe that replaced it.
    if (inFlight === run) inFlight = null;
  });
  inFlight = run;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  ensureProbe();
  return () => {
    listeners.delete(listener);
  };
}

function getSnapshot(): VersionStatusInfo {
  return snapshot;
}

/**
 * Drop the shared answer and probe again — the "check again" entry point.
 *
 * Test seam: a module is a singleton within a test file, so without this the
 * first case's probe would be shared by every later case (including a probe
 * that never settles).
 *
 * It USED to only reset the module state, which made it useless as an
 * affordance: `useSyncExternalStore` re-reads `getSnapshot` on notification,
 * and nothing was notified, so a mounted consumer kept rendering the stale
 * answer. Nor did it restart the probe — `ensureProbe` runs from `subscribe`,
 * which does not fire again for an already-mounted consumer. Clicking "check
 * again" therefore did nothing at all, silently. An update check that fails
 * (offline, endpoint down) also sticks for the whole session for the same
 * reason: the settled answer is cached and never revisited.
 */
export function resetVersionStatus(): void {
  generation += 1;
  inFlight = null;
  emit(INITIAL);
  // Only start a probe when something is watching. With no listeners the next
  // mount's subscribe() starts one anyway, so probing here would spend a
  // request nobody can see.
  if (listeners.size > 0) ensureProbe();
}

/**
 * Check for update availability once per app session.
 *
 * - `checking` — initial state before the probe answers.
 * - `latest` — no updater plugin (browser/dev) or `check()` returned null.
 * - `update` — `check()` returned an Update with a valid version.
 */
export function useVersionStatus(): VersionStatusInfo {
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}

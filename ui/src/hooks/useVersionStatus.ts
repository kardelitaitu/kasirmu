//! `useVersionStatus` — current app version + update availability.
//!
//! Reads the running app version via the Tauri core API and checks for
//! updates via `@tauri-apps/plugin-updater`. Returns the version strings for
//! display plus the settled answers `latest`, `update`, or `unknown` (with
//! `checking` while the probe runs) — because "the check did not answer" and
//! "there is nothing newer" are different facts, and rendering both as the same
//! green tick is how a fleet silently believes it is current.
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
import { isTabletShell } from '@/utils/shellKind';
import type { Update } from '@tauri-apps/plugin-updater';

export type VersionState = 'checking' | 'latest' | 'update' | 'unknown';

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
 * How long the update check may take before it is treated as unanswered.
 *
 * This is a PER-REQUEST budget, not a budget for the whole check: the plugin
 * maps it to `ClientBuilder::timeout` (`commands.rs`), and `check()` walks the
 * endpoints in `tauri.conf.json` in sequence, one request each. So the worst
 * case is this times the number of endpoints — which is the right shape,
 * because a second endpoint deserves its own chance rather than inheriting what
 * the first one spent.
 *
 * It exists because the plugin's own default is NO TIMEOUT AT ALL: `check()`
 * builds its client with `timeout: None` (updater.rs:553) over a reqwest
 * builder whose `connect_timeout`, `read_timeout` and `timeout` all default
 * to `None`. A socket that connects and then goes silent therefore leaves the
 * promise pending forever — and the probe has no other waiter. `state` stays
 * `checking`, `ensureProbe` refuses to start a second attempt, and the
 * Settings card renders its spinner with no control at all, because its action
 * row is gated on `state !== 'checking'`. The only escape was restarting the
 * app.
 *
 * Fifteen seconds is longer than a healthy GitHub conditional GET by an order
 * of magnitude, and short enough that an operator watching the card sees the
 * honest `unknown` answer instead of a spinner that never resolves.
 */
export const CHECK_TIMEOUT_MS = 15_000;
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
  // Follows the state, so the retry exists exactly while there is a failed
  // question standing -- see `syncUnknownRetry`.
  syncUnknownRetry();
}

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
function releaseUpdateHandle(instance: Update | null): void {
  if (!instance || typeof instance.close !== 'function') return;
  void Promise.resolve()
    .then(() => instance.close())
    .catch(() => {});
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

  // The tablet shell does not register the desktop updater plugin: its
  // update surface is the Android flow in Settings -> System Diagnostics
  // (`check_app_update` + resumable APK download), which needs a session this
  // probe does not have and must not run on the login and lock screens. Asking
  // the unregistered plugin would reject on every mount and log a failed IPC
  // call, so the desktop probe is skipped and only the running version is
  // resolved. `StatusBar` also hides the update-status pill on this shell;
  // `unknown` is what the shared snapshot carries because it is the one state
  // that does not claim an answer the desktop plugin never gave.
  if (isTabletShell()) {
    if (gen !== generation) return;
    emit({
      state: 'unknown',
      currentVersion,
      buildId: buildId(),
      availableVersion: null,
      instance: null,
    });
    return;
  }

  try {
    const updater = await import('@tauri-apps/plugin-updater');
    // The timeout is passed here, not left to the plugin, whose default is no
    // timeout at all — see CHECK_TIMEOUT_MS. It is a per-request budget, so a
    // hung connection lands in the `catch` below as `unknown` rather than
    // leaving the card spinning forever.
    const update = await updater.check({ timeout: CHECK_TIMEOUT_MS });
    if (gen !== generation) {
      // The store was reset while this probe was in flight, so its answer is
      // dropped. The Update resource the check minted is still ours to release.
      releaseUpdateHandle(update);
      return;
    }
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
    // The plugin ANSWERED and named no newer release. That answer is the only
    // one allowed to claim 'latest'.
    emit({
      state: 'latest',
      currentVersion,
      buildId: buildId(),
      availableVersion: null,
      instance: null,
    });
    return;
  } catch {
    // The check THREW. Reporting that as 'latest' claimed something the plugin
    // never said: `check()` rejects when EVERY configured endpoint failed —
    // offline, rate-limited, or a release that does not exist yet (a GitHub
    // `releases/latest/download` URL 404s until the first release is cut) — so
    // the UI rendered a green "Version up to date" tick for a device that had
    // asked nothing and learned nothing. On the status bar that is the most
    // trusted indicator on screen, and a fleet reading it green cannot tell a
    // current install from one that has never once reached the update server.
  }

  if (gen !== generation) return;
  emit({
    // `unknown` unconditionally. `check()` returns Err only when EVERY
    // configured endpoint failed (updater.rs:523-525 -- a failed URL falls
    // through to the next and the last error is raised only after the loop),
    // so a throw is never a partial answer that a fallback covered. A browser
    // or E2E run has no shell to ask at all; the app has one and it did not
    // answer. Neither may borrow the green tick.
    state: 'unknown',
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

/**
 * Ask again after the machine regains connectivity, but ONLY when the last
 * answer was `unknown`.
 *
 * A settled answer is cached for the session on purpose — see `ensureProbe`.
 * That is correct for `latest` and `update`: neither can change inside one
 * running process. It is wrong for `unknown`, whose overwhelmingly common cause
 * is the machine starting before the network did. Without this, a till that
 * boots offline wears "Update status unknown" until someone opens Settings and
 * taps Check again, which is a support call for a condition that fixes itself.
 *
 * `resetVersionStatus` is the entry point because it already does the whole
 * job: bump the generation so a late answer from the failed probe is dropped,
 * notify mounted consumers, and start a probe when anyone is watching.
 */
function onOnline(): void {
  // Not gated on staleness: a link that just came back is the single best
  // reason to ask again immediately, however long the answer has stood.
  if (snapshot.state === 'unknown') {
    unknownSince = null;
    resetVersionStatus();
  }
}

/**
 * How long an `unknown` answer stands before it is asked again.
 *
 * A till stays up for days. The 'online' listener covers the one failure this
 * module was written for — a machine that started before its network did — but
 * it is not the only cause of `unknown`: an endpoint that was down when the
 * app mounted, a rate-limited GitHub API, a captive portal that came up before
 * the link did. None of those fire an 'online' event afterwards, so the status
 * bar wore "Update status unknown" until a human tapped Check again. Five
 * minutes is short enough that a shop opening its doors sees a fresh answer,
 * and long enough that a device which is genuinely offline makes twelve
 * requests an hour rather than one every few seconds. `check()` is a single
 * conditional GET.
 */
export const UNKNOWN_RETRY_MS = 5 * 60 * 1000;

/**
 * Re-probe only while the standing answer is a FAILED QUESTION, and only once it
 * has gone stale.
 *
 * A settled `latest` or `update` is deliberately cached for the process (see
 * `ensureProbe`): neither can change while this build runs. `unknown` is the
 * one state that describes a question nobody answered, so it is the one worth
 * repeating.
 */
function retryUnknownIfStale(): void {
  if (snapshot.state !== 'unknown' || unknownSince === null) return;
  if (Date.now() - unknownSince < UNKNOWN_RETRY_MS) return;
  resetVersionStatus();
}

/**
 * When the standing `unknown` answer was first observed, or null when there is
 * none to retry.
 *
 * A TIMESTAMP plus an EVENT, never a timer.
 *
 * The obvious implementation is `setTimeout(retry, 5 min)`, and it was written
 * that way first. It is wrong twice over: a five-minute timer armed in a module
 * singleton is a pending timer in every suite that shares this module, and
 * `runOnlyPendingTimersAsync()` flushes it — which fired an extra update probe
 * inside an unrelated provisioning test and broke its pairing assertion. It is
 * also a poll, so an idle till would spend requests even while nobody is
 * looking at the status bar.
 *
 * What the situation actually calls for is "ask again when the operator comes
 * back to the app". A till's WebView goes hidden every time the cash drawer
 * opens another activity, the screen locks, or the OS installer runs, and
 * `visibilitychange` fires when it returns. That is the moment somebody can see
 * the pill, which is the only moment its staleness matters.
 */
let unknownSince: number | null = null;

/**
 * Note when the answer became `unknown`, and forget it once it is not.
 *
 * Called from `emit`, so it follows the state rather than a mount.
 */
function syncUnknownRetry(): void {
  if (snapshot.state !== 'unknown' || listeners.size === 0) {
    unknownSince = null;
    return;
  }
  if (unknownSince === null) unknownSince = Date.now();
}

/** Ask again if the visible app is still wearing a stale `unknown` answer. */
function onVisibilityChange(): void {
  // Only on the way IN: the hidden transition is when work must stop, not start.
  if (document.visibilityState !== 'visible') return;
  retryUnknownIfStale();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  // Tied to having a consumer, not to module load: this is the same lifetime
  // rule `ensureProbe` follows, and it keeps the listener out of processes
  // where nothing ever asks for an update status.
  if (listeners.size === 1 && typeof window !== 'undefined') {
    window.addEventListener('online', onOnline);
    // The operator returning to the app is the moment a stale answer becomes
    // visible, and the only trigger that needs no timer. See `unknownSince`.
    document.addEventListener('visibilitychange', onVisibilityChange);
  }
  ensureProbe();
  // A consumer may be attaching AFTER the answer was already settled -- a
  // banner mounting later in the session. `emit` is what normally notes the
  // timestamp, and nothing new was emitted here.
  syncUnknownRetry();
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0 && typeof window !== 'undefined') {
      window.removeEventListener('online', onOnline);
      document.removeEventListener('visibilitychange', onVisibilityChange);
      // Nobody is watching, so there is nothing to refresh. The next mount
      // re-probes from `subscribe` anyway.
      unknownSince = null;
    }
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
  // Cleared BEFORE the emit: `emit` re-notes the timestamp only if the new
  // state is unknown, and a reset is by definition a fresh question rather than
  // a stale one.
  unknownSince = null;
  const replaced = snapshot.instance;
  emit(INITIAL);
  // The old handle is no longer in the store, so nothing can install it.
  releaseUpdateHandle(replaced);
  // Only start a probe when something is watching. With no listeners the next
  // mount's subscribe() starts one anyway, so probing here would spend a
  // request nobody can see.
  if (listeners.size > 0) ensureProbe();
}

/**
 * Check for update availability once per app session.
 *
 * - `checking` — initial state before the probe answers.
 * - `latest` — `check()` returned null: an endpoint answered and named no newer
 *   release. This is the ONLY path that claims the build is current.
 * - `update` — `check()` returned an Update with a valid version.
 * - `unknown` — `check()` threw, or there is no updater plugin to call (browser,
 *   dev preview, E2E). Consumers must not render it as up to date.
 */
export function useVersionStatus(): VersionStatusInfo {
  return useSyncExternalStore(subscribe, getSnapshot, getSnapshot);
}
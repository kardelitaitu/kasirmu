/**
 * Terminal heartbeat freshness — the ONE online window both location
 * surfaces share (the multi-store dashboard stat and the terminal status
 * panel). They each carried a private copy and drifted: the panel's was
 * made symmetric, the dashboard's stayed one-sided, so one dead terminal
 * read offline in the panel and online in the stat above it.
 */
export const TERMINAL_ONLINE_THRESHOLD_MS = 5 * 60 * 1000;

/**
 * Whether a terminal heartbeat counts as online.
 *
 * Symmetric window: a far-future stamp (skewed writer clock) has a
 * negative age that passes a one-sided `< threshold` check for as long as
 * the skew lasts, masking a dead terminal as online. Skew within the
 * window either side of now is tolerated. A null stamp is offline; an
 * unparseable stamp is NaN and fails both sides of the window.
 */
export function isTerminalOnline(lastSeenAt: string | null): boolean {
  if (!lastSeenAt) return false;
  const ageMs = Date.now() - new Date(lastSeenAt).getTime();
  return ageMs >= -TERMINAL_ONLINE_THRESHOLD_MS && ageMs < TERMINAL_ONLINE_THRESHOLD_MS;
}

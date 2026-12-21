// ── Updater manifest helpers ───────────────────────────────────────
//
// The compatibility floor is a MANIFEST field, not part of the release notes,
// and it can appear at the top level or under any `platforms[...]` entry. Both
// the desktop banner and the Settings card decide "is this build too old to
// install this release" from the same value, so the reading lives here rather
// than in either component.

/**
 * Compare two dotted version strings. Returns -1, 0, or 1.
 *
 * Numeric per segment and tolerant of a missing tail: `"1.2"` equals `"1.2.0"`.
 * Anything non-numeric becomes 0, which is why callers must not hand this a
 * version they have not looked at — see `knownVersion`, which every caller that
 * compares the RUNNING version must go through first.
 */
export function compareVersions(a: string, b: string): number {
  const pa = a.split('.').map(Number);
  const pb = b.split('.').map(Number);
  for (let i = 0; i < 3; i++) {
    const na = pa[i] || 0;
    const nb = pb[i] || 0;
    if (na > nb) return 1;
    if (na < nb) return -1;
  }
  return 0;
}

/**
 * The running version, or null when the build could not report one.
 *
 * `useVersionStatus` falls back to the string `'0.0.0'` when `getVersion()`
 * rejects, and that fallback is load-bearing state, not a version: it is what the
 * probe renders while it has no answer (and `formatDisplayVersion` in
 * `build-id.ts` renders the build stamp instead of it). So any decision that compares the running version
 * against a NUMBER has to read the version through this helper first, or it is
 * comparing a floor with a value nobody measured.
 *
 * Returns null for the sentinel, for the empty string, and for anything that is
 * not dotted-numeric — `compareVersions` maps a non-numeric segment to 0, which
 * would silently make `'unknown'` look like version 0.
 *
 * Reading `'0.0.0'` as "no answer" costs nothing real: the version is locked at a
 * released number, so no build ships as 0.0.0 bearing a floor above it.
 */
export function knownVersion(version: string | null | undefined): string | null {
  const trimmed = version?.trim();
  if (!trimmed) return null;
  if (trimmed === '0.0.0') return null;
  if (!/^\d+(\.\d+)*$/.test(trimmed)) return null;
  return trimmed;
}

/**
 * True only when the running build is PROVABLY below the manifest's floor.
 *
 * Both halves must be known: a floor with no readable running version is not
 * evidence of anything, and announcing "too old to update" is a claim about a
 * version that was never read. Every caller used to test
 * `!!minVersion && !!currentVersion && compareVersions(...) < 0`, and
 * `!!currentVersion` is TRUE for the `'0.0.0'` sentinel — so a desktop whose
 * `getVersion` failed while the update check succeeded rendered the full-screen
 * "Update not available" banner (and the Settings refusal box) and hid the
 * in-app install, while the rollback path three lines away already skipped the
 * very same sentinel.
 */
export function isBelowManifestFloor(
  currentVersion: string | null | undefined,
  minVersion: string | null | undefined,
): boolean {
  const current = knownVersion(currentVersion);
  const floor = knownVersion(minVersion);
  if (!current || !floor) return false;
  return compareVersions(current, floor) < 0;
}

/**
 * The lowest `min_version` the manifest announces, or null when it announces none.
 *
 * Read from `Update.rawJson` — the manifest VERBATIM, as the plugin parsed it.
 *
 * This used to be read by JSON-parsing the release BODY and looking for
 * `min_version` there. That never matched: `body` is `notes` (the release notes
 * text, "Release v0.0.42"), while the generator emits `min_version` as a
 * TOP-LEVEL field of the manifest — so the compatibility gate was dead code that
 * could not fire for any real release, and an old build was never told to
 * reinstall.
 *
 * The per-platform form is honoured too, and the LOWEST value across platforms
 * wins rather than "the one for my platform": the JS `Update` exposes no
 * `target`, so a caller cannot tell which `platforms[...]` entry the plugin
 * selected (`get_urls` picks `{os}-{arch}-{installer}`, then `{os}-{arch}`).
 * Taking the floor is the same rule `scripts/release/generate-latest-json.mjs` applies
 * when it merges fragments, and it errs toward refusing an incompatible install
 * rather than allowing one.
 */
export function minVersionFromManifest(
  rawJson: Record<string, unknown> | undefined,
): string | null {
  if (!rawJson) return null;

  const candidates: string[] = [];
  const top = rawJson['min_version'];
  if (typeof top === 'string' && top.trim()) candidates.push(top.trim());

  const platforms = rawJson['platforms'];
  if (platforms && typeof platforms === 'object') {
    for (const entry of Object.values(platforms as Record<string, unknown>)) {
      if (!entry || typeof entry !== 'object') continue;
      const value = (entry as Record<string, unknown>)['min_version'];
      if (typeof value === 'string' && value.trim()) candidates.push(value.trim());
    }
  }

  if (candidates.length === 0) return null;
  return candidates.reduce((lowest, candidate) =>
    compareVersions(candidate, lowest) < 0 ? candidate : lowest,
  );
}

/** Settings key naming the build that started the last install. */
export const PREVIOUS_VERSION_KEY = 'updater.previous_version';

/** Settings key naming the backup taken before the last install. */
export const LAST_BACKUP_KEY = 'updater.last_backup_path';

/**
 * Persist an updater setting through localStorage (F-007 / T11b).
 *
 * The scoped settings command requires a session token which is not available
 * in every context that writes this marker (the banner renders before login on
 * some routes). localStorage reliably survives app restarts and update binaries,
 * which is exactly the lifetime the rollback marker needs.
 */
export function persistUpdaterSetting(key: string, value: string): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.setItem(key, value);
    }
  } catch {
    // Non-critical — the backup already exists; persistence is best-effort.
  }
}

/**
 * Drop an updater setting once it no longer describes reality.
 *
 * The read side also falls back to `getSetting`, which is how a tablet-written
 * row would be seen — but the tablet shell mounts `TabletAppShell`, not the
 * desktop banner, so those rows are not read through this path either. They are
 * written by `prepare_and_launch_update` and read by nothing at all, which is
 * the write-only half of UPDR-01 in `docs/records/findings/audit-open-findings.md`.
 */
export function clearUpdaterSetting(key: string): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(key);
    }
  } catch {
    // Leaving a stale marker is the bug this fixes; failing to clear silently is
    // still better than throwing inside a boot effect.
  }
}

//! The shared entry-point guard for the checker/runner scripts.
//!
//! Every gate and runner in this tree is written to work BOTH as a CLI (run
//! directly) and as a library (imported by its own self-test, or by another
//! script). That is decided by one line at the bottom of the file, and the
//! line was written six times as a RAW string compare:
//!
//!     resolve(process.argv[1]) === fileURLToPath(import.meta.url)
//!
//! It read false for a symlinked invocation and every gate silently answered
//! exit 0 with no output -- TOOLING-SYMLINKGUARD-01, fixed in 9d953008d
//! (2026-12-10). Node resolves `import.meta.url` to the REAL path while
//! `process.argv[1]` keeps the name the caller typed, so on macOS /tmp ->
//! /private/tmp and /var -> /private/var were enough to break it. A green
//! check that never ran is the worst direction a checker can fail in.
//!
//! The compare therefore lives here, once, so the call sites cannot drift back
//! to it. `scripts/sabotage-selftests.py` stages its mutants through such a
//! symlink, which is how three self-tests were measured as "surviving" while
//! never having executed.

import { realpathSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

/**
 * True when THIS module was started directly rather than imported.
 *
 * @param argv1 `process.argv[1]` as the caller typed it. A missing value
 *   means the caller imported this file, so it is not the entry point.
 * @param moduleUrl the CALLER's own `import.meta.url`. It is a required
 *   argument on purpose: a default parameter would be evaluated inside THIS
 *   module and resolve to this helper, so every call site would end up
 *   comparing the helper against itself and answer true forever.
 * @returns {boolean} true when the file should run its CLI body.
 */
export function invokedAsMain(argv1, moduleUrl) {
  if (!argv1) return false;
  try {
    return realpathSync(resolve(argv1)) === realpathSync(fileURLToPath(moduleUrl));
  } catch {
    // A path that cannot be resolved is not this module's entrypoint -- the
    // same answer the pre-repair raw compare gave for an unknown path.
    return false;
  }
}

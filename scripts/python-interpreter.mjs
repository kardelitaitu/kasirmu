// ── python-interpreter.mjs ───────────────────────────────────────────────
// The Node-side half of the Python 3.12 floor (scripts/python-env.sh is the
// shell-side half, .githooks/pre-commit the third).
//
// WHY THIS EXISTS
//
// The gate scripts this repo runs are written to Python 3.12: they use PEP 604
// unions in annotations (`list[dict] | None`), which is a SYNTAX-level
// dependency and dies at import time with
//   TypeError: unsupported operand type(s) for |: 'types.GenericAlias' and 'NoneType'.
// A Node test that spawns the checker therefore has to pick the interpreter, and
// hardcoding `python3` picks whatever /usr/bin/python3 is -- 3.9.6 on this macOS
// dev host, where every such case fails as a RED HOST DEFECT that reads exactly
// like a broken checker. Measured 2026-12-09: all three cases of
// scripts/__tests__/verify-ci-docs-drift.test.mjs failed this way (the exit-0
// case reported `expected exit 0, got 1`), and the matrix step "script tests"
// reddened at step 204 for the same reason.
//
// The ladder is deliberately the SAME one as scripts/python-env.sh, newest-
// first, so a host never silently runs a gate under an interpreter that cannot
// parse it. The difference is that a test harness must not REFUSE (it would turn
// a host defect into an unrunnable suite), so when nothing new-enough exists this
// returns the plain `python3` and lets the checker's own traceback say why.
//
// Usage:
//   import { pythonInterpreter } from './python-interpreter.mjs';
//   execFileSync(pythonInterpreter(), ['scripts/some-checker.py'], { cwd: dir });
//
// $PYTHON is honoured first: scripts/check.sh exports it (via python-env.sh) for
// every gate step, so the matrix, the pre-commit hook and a bare `node --test`
// all agree on one interpreter instead of resolving twice and diverging.

import { spawnSync } from 'node:child_process';

// Newest first, matching scripts/python-env.sh exactly. python3.12 is the
// project floor; the newer names are probed so a future host does not have to
// be re-plumbed, and `python` covers a Windows host where `python3` may not
// exist.
export const LADDER = ['python3.13', 'python3.12', 'python3.11', 'python3.10', 'python3', 'python'];

/** The major.minor an exe reports, or null when it does not run. */
export function reportsVersion(exe) {
  const probe = spawnSync(exe, ['-c', 'import sys; print("%d.%d" % sys.version_info[:2])'], {
    encoding: 'utf8',
    timeout: 15_000,
  });
  if (probe.error || probe.status !== 0) return null;
  const m = /^(\d+)\.(\d+)/.exec(String(probe.stdout).trim());
  return m ? { major: Number(m[1]), minor: Number(m[2]) } : null;
}

/** True when the exe runs and reports at least 3.10 (PEP 604 unions parse). */
export function usable(exe) {
  const v = reportsVersion(exe);
  return v !== null && (v.major > 3 || (v.major === 3 && v.minor >= 10));
}

/**
 * Resolve the interpreter a Node gate/test should spawn for a Python checker.
 *
 * Order: $PYTHON (the shared resolution, when runnable), then the ladder
 * newest-first taking the first entry that is BOTH present and >= 3.10, then a
 * last-ditch plain `python3` so a host with nothing usable still gets the
 * checker's own traceback rather than a missing-binary crash.
 */
export function pythonInterpreter() {
  const fromEnv = process.env.PYTHON;
  if (fromEnv) {
    const probe = spawnSync(fromEnv, ['-c', 'pass'], { encoding: 'utf8', timeout: 15_000 });
    if (!probe.error && probe.status === 0) return fromEnv;
  }
  for (const exe of LADDER) {
    if (usable(exe)) return exe;
  }
  return 'python3';
}

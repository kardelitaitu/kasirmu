#!/usr/bin/env node
// ── check-ci-python-pin.mjs ──────────────────────────────────────────────
// WHY THIS EXISTS
//
// The gate scripts this repo runs are written to Python 3.12 (PEP 604 unions in
// annotations, `Path.write_text(newline=...)`). Three of the four runners already
// resolve that floor -- scripts/python-env.sh for the check.sh matrix,
// .githooks/pre-commit for the hook, scripts/python-interpreter.mjs for the Node
// tests -- and .github/workflows was the one that did not: measured 2026-12-11,
// 115 `run:` steps across 9 (workflow, job) pairs invoked `python3` with no pin, so
// the whole gate suite's green depended on whatever the runner image shipped. On a
// 3.10 image every one of them dies at IMPORT with
//   TypeError: unsupported operand type(s) for |: 'types.GenericAlias' and 'NoneType'
// (scripts/verify/verify-ci-docs-drift.py:204) -- a red that reads like a broken checker.
// 832b1b967 pinned those nine jobs with an actions/setup-python@v5 step each. This
// gate is what keeps it pinned: a step that drops its pin (or a job that invokes
// python without one) reddens here instead of at import time in CI, three weeks
// later, on a runner nobody can reproduce locally.
//
// WHAT COUNTS AS PINNED
//
// Either of the two shapes the repo already uses: a job-level
// `- uses: actions/setup-python@<sha>` step, or a `run:` line whose interpreter is
// versioned in place (`python3.12 scripts/x.py`). A `PYTHON` env reference is NOT a
// pin for this gate: nothing on the runner resolves it, which is the exact hole
// this gate exists to close.
//
// HOW IT READS
//
// Line-oriented, not a YAML parse: a workflow that does not parse is GitHub's
// problem (verify-workflow-syntax.py grades that), and this gate must still run on
// a file mid-edit. Live .github/workflows/*.yml only -- .bak and attic are never
// executed, so a reference in one affects nothing.
//
// Exit codes: 0 clean, 1 findings, 2 could not run.

import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';

export const WORKFLOW_DIR = '.github/workflows';

// A step line that invokes an interpreter without a version.
export const UNPINNED_PYTHON = /\bpython3?\s+[A-Za-z0-9_./-]+\.(?:py|mjs)\b/;
// A run line that already names a versioned interpreter.
export const VERSIONED_PYTHON = /\bpython3\.[0-9]+\s/;
export const SETUP_PYTHON = /-\s*uses:\s*actions\/setup-python@/;
export const RUN_LINE = /^\s*(?:-\s*)?run:\s*(.*)$/;
export const JOB_KEY = /^\s{2}([A-Za-z0-9_-]+):\s*$/;
export const WORKFLOW_FILE = /^[A-Za-z0-9_-]+\.yml$/;
export const PRAGMA = /ci-python-pin:\s*allow\b/;

export function workflowFiles(root) {
  const dir = join(root, WORKFLOW_DIR);
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((f) => WORKFLOW_FILE.test(f)).sort();
}

/**
 * One finding per unpinned invocation: { workflow, job, line, text }.
 *
 * The job-level pin is a property of the JOB, so the scan is two-pass: collect every
 * job that carries a setup-python step, then flag the python invocations in the jobs
 * that do not. One pass would grade the first steps of a job by a pin that appears
 * later in it -- and every job in this repo puts its setup steps before the ones
 * that need them.
 */
export function scanWorkflow(name, text) {
  const lines = text.split('\n');
  const pinnedJobs = new Set();
  let job = null;
  for (let i = 0; i < lines.length; i += 1) {
    const key = JOB_KEY.exec(lines[i]);
    if (key) job = key[1];
    if (SETUP_PYTHON.test(lines[i]) && job) pinnedJobs.add(job);
  }

  const findings = [];
  job = null;
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i];
    const key = JOB_KEY.exec(raw);
    if (key) job = key[1];
    const run = RUN_LINE.exec(raw);
    if (!run) continue;
    const cmd = run[1];
    if (!UNPINNED_PYTHON.test(cmd)) continue;
    if (VERSIONED_PYTHON.test(cmd)) continue;
    if (job && pinnedJobs.has(job)) continue;
    // The pragma lives on the line, the line above it, or the line below it, so a
    // step can carry its own exemption note without a second ceremony.
    const window = [lines[i - 1] || '', raw, lines[i + 1] || ''].join('\n');
    if (PRAGMA.test(window)) continue;
    findings.push({
      workflow: name,
      job: job || '(job not yet named)',
      line: i + 1,
      text: cmd.trim(),
    });
  }
  return findings;
}

export function runCheck(root) {
  const names = workflowFiles(root);
  if (names.length === 0) {
    return { exit: 2, out: 'could not run: no workflow files in ' + join(root, WORKFLOW_DIR) };
  }
  const findings = [];
  for (const n of names) {
    const p = join(root, WORKFLOW_DIR, n);
    findings.push(...scanWorkflow(n, readFileSync(p, 'utf8')));
  }
  if (findings.length === 0) {
    return { exit: 0, out: 'clean - ' + String(names.length) + ' workflow(s), every python invocation is pinned' };
  }
  const body = findings
    .map((f) => '  ' + f.workflow + ':' + String(f.line) + ' job ' + f.job + ' - ' + f.text)
    .join('\n');
  return { exit: 1, out: 'unpinned python invocation(s) in CI: ' + String(findings.length) + '\n' + body };
}

function want(got, expect, label) {
  if (got === expect) return;
  process.stdout.write('NOT OK  ' + label + ': got ' + JSON.stringify(got) + ' want ' + JSON.stringify(expect) + '\n');
  process.exit(1);
}

// The two spellings the repo actually used before 832b1b967, plus the pin shape.
const PINNED_JOB = [
  'jobs:',
  '  good:',
  '    steps:',
  '      - uses: actions/checkout@abc',
  '      - uses: actions/setup-python@a26af69be951a213d495a4c3e4e4022e16d87065 # v5',
  '        with:',
  "          python-version: '3.12'",
  '      - name: gate',
  '        run: python3 scripts/check-x.py',
].join('\n');
const UNPINNED_JOB = [
  'jobs:',
  '  bad:',
  '    steps:',
  '      - uses: actions/checkout@abc',
  '      - name: gate',
  '        run: python3 scripts/check-x.py',
].join('\n');
const MIXED_JOB = [
  'jobs:',
  '  mixed:',
  '    steps:',
  '      - name: a',
  '        run: python3 scripts/a.py',
  '      - name: b',
  '        run: python3.12 scripts/b.py',
  '      - name: c',
  '        run: python3 scripts/c.py  # ci-python-pin: allow legacy shim',
].join('\n');
const NO_JOB_KEY = [
  '    steps:',
  '      - run: python3 scripts/x.py',
].join('\n');

export function selfTest() {
  // 1. a job with a setup-python step passes, even when the step comes first.
  want(scanWorkflow('w.yml', PINNED_JOB).length, 0, 'pinned job is clean');
  // 2. a job without one is flagged, and the job name and line are carried.
  const f = scanWorkflow('w.yml', UNPINNED_JOB);
  want(f.length, 1, 'unpinned job flagged once');
  want(f[0].job, 'bad', 'job name carried');
  want(f[0].line, 6, 'line number carried');
  // 3. a versioned spelling is a pin in its own right.
  const m = scanWorkflow('w.yml', MIXED_JOB);
  want(m.length, 1, 'only the unpinned spelling is flagged');
  want(m[0].text, 'python3 scripts/a.py', 'the unpinned spelling is named');
  // 4. the pragma exempts the line it is attached to.
  const stripped = MIXED_JOB.replace('  # ci-python-pin: allow legacy shim', '');
  want(scanWorkflow('w.yml', stripped).length, 2, 'without the pragma two flag');
  // 5. a `python` (no 3) spelling is in scope too.
  const bare = ['jobs:', '  j:', '    steps:', '      - run: python scripts/x.py'].join('\n');
  want(scanWorkflow('w.yml', bare).length, 1, 'bare python is in scope');
  // 6. a step that invokes nothing python-related never matches.
  const sh = ['jobs:', '  j:', '    steps:', '      - run: bash scripts/x.sh'].join('\n');
  want(scanWorkflow('w.yml', sh).length, 0, 'non-python run is ignored');
  // 7. no job key still flags -- the file is mid-edit and the line is real.
  want(scanWorkflow('w.yml', NO_JOB_KEY).length, 1, 'no job key still flags');
  // 8. an empty population refuses rather than reporting clean.
  const root = join(process.cwd(), 'definitely-not-a-workflow-tree');
  want(runCheck(root).exit, 2, 'an unreadable tree refuses');
  process.stdout.write('self-test: 8 direction(s) ok\n');
  return 0;
}

function main(argv) {
  if (argv.includes('--self-test')) return selfTest();
  const ri = argv.indexOf('--root');
  const root = ri === -1 ? '.' : argv[ri + 1];
  const r = runCheck(root);
  process.stdout.write(r.out + '\n');
  return r.exit;
}

// The repo's own entry-point convention, shared so this file cannot re-introduce the
// raw-string compare it would otherwise grade: TOOLING-SYMLINKGUARD-01 (9d953008d,
// 7c485f41c, scripts/lib/entry-point.mjs). invokedAsMain takes the module URL
// EXPLICITLY because a defaulted import.meta.url is evaluated inside the helper and
// every call site would compare the helper against itself.
import { invokedAsMain } from '../lib/entry-point.mjs';

if (invokedAsMain(process.argv[1], import.meta.url)) {
  process.exit(main(process.argv.slice(2)));
}

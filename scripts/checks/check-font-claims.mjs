#!/usr/bin/env node
/**
 * check-font-claims.mjs -- execute the claims THIS LANE publishes, and report whether each
 * command still produces what the prose says it produces.
 *
 * The population widened in stages, and the sentence had to follow it: it began as the
 * reproduction block of todo-font-system.md, then took on the bundle-budget facts, and now
 * covers claims published in docs/plans/_active/todo-audit-and-analytics-deferred-index.md items 37 onward as well. Calling all of that
 * "the plan's reproduction block" would leave the tool's own description narrower than its
 * set -- the exact defect this file keeps finding in other people's counts.
 *
 * Why this exists: the block was written as "commands, not values", but the expectations
 * beside those commands were still prose, and prose drifts. Round 15 proved the point the
 * hard way -- one row's command (`git grep -c -e 'font-src'`, expected 2 per file) could
 * not fail: after adding a host to the shipped CSP it printed 2 and 2, identical to clean.
 * A documented check nobody executes becomes a description of a past run.
 *
 * What it does: for each row, run the command, compare against the expectation stated
 * HERE (this file, not the document, is the home of the value; the document points here),
 * and print DRIFT rather than a silent OK. Rows that need a browser are named and skipped
 * -- an uncovered row that says so is worth more than a fake one.
 *
 * Usage:  node scripts/checks/check-font-claims.mjs
 * Exit:   0 every covered row agreed | 1 at least one drifted | 2 a command could not run
 */
import fs from 'node:fs'; // skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { execFileSync } from 'node:child_process';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.join(HERE, '..', '..');
const results = [];
let cleanNote = '';
let worst = 0;

// vitest colourises whenever COLORTERM is set -- it is set on this machine
// (COLORTERM=truecolor), even through a pipe -- and the escapes land INSIDE the
// summary line, between the label and the numbers:
//   "      Tests \u001b[22m \u001b[1m\u001b[32m52 passed\u001b[39m\u001b[22m..."
// The summary regex below needs a digit straight after `Tests\s+`, so it matched
// nothing and the row reported "could not parse the vitest summary (did the run
// start?)" about a run that had started and passed all 52 cases. Strip once, in
// run(), so every row reads text rather than terminal control codes.
const stripAnsi = (s) => String(s).replace(/\u001b\[[0-9;]*m/g, '');

function run(args, opts = {}) {
  try {
    const out = stripAnsi(execFileSync(args[0], args.slice(1), { cwd: REPO, encoding: 'utf-8', ...opts }));
    return { out, status: 0, ran: true };
  } catch (e) {
    // git grep exits 1 when nothing matched, and for several rows that IS the expected
    // result, so a nonzero status is kept rather than flattened to success. The bug this
    // guard exists for: the first version returned { ok: true, out: '' } for ANY error,
    // which let `git ls-files` outside a repository -- status 128, empty stdout -- read
    // as the expected emptiness. A broken pipeline is not a zero.
    const out = typeof e.stdout === 'string' ? stripAnsi(e.stdout) : '';
    const status = typeof e.status === 'number' ? e.status : -1;
    return { out, status, ran: status >= 0 && status !== 128 };
  }
}

/** Did the command run at all, and (for emptiness rows) end with a status that means "no match"? */
function cleanAbsence(r, allowed) {
  return r.ran && allowed.includes(r.status) && r.out.trim() === '';
}


/**
 * A git-grep hit is a CALL only when its line is not a comment.
 *
 * The subagent-era defect this pins: a first draft of the tablet row counted a
 * COMMENT naming the script as a caller, so a page about the leg satisfied the row
 * that asks whether the leg runs. Extracted so --self-test grades it.
 */
function isCall(line) {
  // Strip the `path:line:` prefix here rather than through the later `strip` helper:
  // this function is defined above it, and calling it would be a temporal-dead-zone error
  // the moment the self-test runs at module top level. Measured 2026-10-23.
  const code = String(line).replace(/^[^:]+:\d+:/, '');
  return !/^\s*(#|\/\/|\*)/.test(code);
}

/**
 * The verdict for one run: exit 1 if any row drifted, 2 if too few rows were built.
 *
 * `MIN_ROWS` is the floor described at the summary. Kept here so the cases and the live
 * run cannot disagree about what "too few" means.
 */
const MIN_ROWS = 10;
function exitCodeFor(rows) {
  if (rows.length < MIN_ROWS) return 2;
  return rows.some((r) => !r.pass) ? 1 : 0;
}

/**
 * Self-test for the three rules above. No command runs, no file is read.
 */
function selfTest() {
  const failures = [];
  let cases = 0;
  const eq = (name, got, want) => {
    cases += 1;
    if (got !== want) failures.push(`  ${name}: expected ${want}, got ${got}`);
  };

  // cleanAbsence: a command that ran, ended in an allowed status, and printed nothing.
  eq('a clean absence passes', cleanAbsence({ ran: true, status: 1, out: '' }, [0, 1]), true);
  // THE BUG IT WAS WRITTEN FOR: a dead pipeline is not a zero.
  eq('a command that never ran is not a clean absence', cleanAbsence({ ran: false, status: 128, out: '' }, [0, 1]), false);
  // THE 'ran' GUARD NEEDS ITS OWN CASE. The one above cannot see it: status 128 is not in
  // the allowed list either, so the row fails for the OTHER reason and deleting the guard
  // leaves the suite green (measured). This case allows the status, so only 'ran' can
  // decide it.
  eq('a run that did not execute fails even when its status is allowed',
     cleanAbsence({ ran: false, status: 1, out: '' }, [0, 1]), false);
  eq('empty output with a bad status is not clean', cleanAbsence({ ran: true, status: 2, out: '' }, [0, 1]), false);
  eq('a real hit is not an absence', cleanAbsence({ ran: true, status: 0, out: 'a line' }, [0, 1]), false);

  // isCall: a mention in a comment is not a call.
  eq('a bare line is a call', isCall('scripts/f.mjs:12:node scripts/x.mjs'), true);
  eq('a # comment is not a call', isCall('scripts/f.mjs:12:  # node scripts/x.mjs'), false);
  eq('a // comment is not a call', isCall('a.mjs:3:// node scripts/x.mjs'), false);
  eq('a * block comment is not a call', isCall('a.mjs:3: * node scripts/x.mjs'), false);

  // exitCodeFor: the floor, the drift, and the clean run.
  const ok = Array.from({ length: MIN_ROWS }, () => ({ pass: true }));
  eq('a full clean set exits 0', exitCodeFor(ok), 0);
  eq('one drifted row exits 1', exitCodeFor([...ok.slice(1), { pass: false }]), 1);
  // THE VACUOUS CASE: an empty set is not a clean set.
  eq('an empty set exits 2', exitCodeFor([]), 2);
  eq('one row short of the floor exits 2', exitCodeFor(ok.slice(1)), 2);
  eq('exactly at the floor is enough', exitCodeFor(ok), 0);

  if (failures.length > 0) {
    console.error('SELF-TEST WRONG:');
    for (const line of failures) console.error(line);
    return 2;
  }
  console.log(`SELF-TEST OK (${cases} cases, no command run)`);
  return 0;
}

if (process.argv.includes('--self-test')) {
  process.exit(selfTest());
}


function check(name, pass, observed, expected) {
  results.push({ name, pass, observed, expected });
  if (!pass) worst = Math.max(worst, 1);
}

// ---- row: remote hosts still named under ui/ ---------------------------------------
const remote = run(['git', '--no-optional-locks', 'grep', '-l', '-e', 'fonts.googleapis.com', '-e', 'fonts.gstatic.com', '--', 'ui/']);
if (!remote.ran) { console.error('the remote-host grep could not run (status ' + remote.status + ')'); process.exit(2); }
const remotePaths = remote.out.trim().split('\n').filter(Boolean);
check('remote hosts named under ui/', remotePaths.length === 1 && remotePaths[0] === 'ui/src/__tests__/themeTokenCompliance.test.ts',
  `${remotePaths.length} path(s): ${remotePaths.join(', ') || '(none)'}`,
  'exactly 1, the compliance suite, where the strings exist only to fail on');

// ---- row: the CSP clause in both shells, both keys --------------------------------
const csp = run(['git', '--no-optional-locks', 'grep', '-o', '-e', 'font-src [^;\"]*', '--',
  'apps/desktop-tauri/tauri.conf.json', 'apps/mobile-tauri/tauri.conf.json']);
if (!csp.ran) { console.error('the CSP grep could not run (status ' + csp.status + ')'); process.exit(2); }
const clauses = csp.out.trim().split('\n').filter(Boolean);
const uniq = [...new Set(clauses.map((l) => l.split(':').slice(1).join(':').trim()))];
check('font-src clause, both shells and both keys', clauses.length === 4 && uniq.length === 1 && uniq[0] === "font-src 'self' data:",
  `${clauses.length} clause(s), ${uniq.length} distinct: ${JSON.stringify(uniq)}`,
  '4 clauses, all identical to `font-src \'self\' data:`');

// ---- row: first-party face RULES in ui/src (not prose) ----------------------------
const faces = run(['git', '--no-optional-locks', 'grep', '-nE', '@font-face[[:space:]]*\\{', '--', ':(glob)ui/src/**/*.css']);
if (!faces.ran) { console.error('the face-rule grep could not run (status ' + faces.status + ')'); process.exit(2); }
check('first-party @font-face rules under ui/src', cleanAbsence(faces, [0, 1]),
  faces.out.trim() === '' ? (faces.status === 0 || faces.status === 1 ? 'no output' : `no output but exit ${faces.status} -- not the same fact`) : `${faces.out.trim().split('\n').length} line(s)`,
  'no output -- the word occurs in ui/src only inside comments, and that gap is the point');

// ---- row: glyph-relative sizing --------------------------------------------------
// The boundary after the unit is spelled as an explicit non-word class plus
// end-of-line, not a word-boundary token: `\\b` is not honoured by every git grep -E
// backend (measured 2026-12-08 on the macOS dev host -- the row read 0 sites while GNU
// grep, `git grep -P`, and the Linux CI runner all see the six), so a GNU-only
// boundary made this row host-shaped. The class is the same match everywhere.
const ch = run(['git', '--no-optional-locks', 'grep', '-nE', '[0-9](\\.[0-9]+)?ch([^0-9A-Za-z_]|$)', '--', ':(glob)ui/src/**/*.css']);
if (!ch.ran) { console.error('the ch grep could not run (status ' + ch.status + ')'); process.exit(2); }
const chLines = ch.out.trim().split('\n').filter(Boolean);
check('ch sizing sites under ui/src', chLines.length === 9 && chLines.every((l) => l.includes('max-width')),
  `${chLines.length} line(s)${chLines.every((l) => l.includes('max-width')) ? ', all max-width' : ', NOT all max-width'}`,
  // 3 -> 5 on 2026-09-30: screens-placeholder.css:15 `max-width: 68ch` arrived at 224482e4f (feat(ui): scaffold blank settings screens with localized placeholders, 2026-09-09) -- seven weeks BEFORE this literal was written at 3aa02090f (2026-09-16), so it was never a recount, it was a wrong baseline: the first run of this row would have said 5 and been told it agreed. The four originals are the 32ch/24ch caps in AppLayout.css, tablet.css, CartPanel.css and PosScreen.css, all from before 2026-07-06. The added one is a prose measure cap on a placeholder, same rule, so 5 is the honest count and the floor worth keeping is "all max-width", not the number. 5 -> 6 on 2026-10-07: TopologyScreen.css:174 `max-width: 44ch` arrived at d7c80facc. 6 -> 8 on 2026-12-16: DesktopUpdateCard.css:37 `max-width: 60ch` (025cb484f, the desktop updater surface) and RetailPosScreen.css:1705 `max-width: 24ch` (cff5033c3, the Store POS cart empty state) -- both prose measure caps, so the floor stays "all max-width". 8 -> 9 on 2026-12-31: GeneralLedgerScreen.css:13 `max-width: 62ch` (85bd9e76e, the general-ledger settings screen intro) -- another prose measure cap, same rule, so 9 is the honest count and the floor stays "all max-width".
  'exactly 9, all max-width');

// ---- row: font binaries tracked in git -------------------------------------------
const bins = run(['git', '--no-optional-locks', 'ls-files', '*.woff2', '*.woff', '*.ttf', '*.otf', '*.eot']);
if (!bins.ran) { console.error('ls-files could not run (status ' + bins.status + ') -- outside a repository, an empty list means nothing'); process.exit(2); }
check('font binaries tracked in git', cleanAbsence(bins, [0]),
  bins.out.trim() === '' ? (bins.status === 0 ? 'empty' : `empty but exit ${bins.status}`) : `${bins.out.trim().split('\n').length} file(s): ${bins.out.trim().replace(/\n/g, ', ')}`,
  'empty -- the files live in ui/node_modules and reach the build through Vite');

// ---- row: the type scale the bench measures --------------------------------------
const scale = run(['git', '--no-optional-locks', 'grep', '-n', '-e', '--text-', '--', 'ui/src/theme/tokens.css']);
if (!scale.ran) { console.error('the scale grep could not run (status ' + scale.status + ')'); process.exit(2); }
const steps = scale.out.trim().split('\n').filter((l) => /--text-[a-z0-9]+:/.test(l));
const remOnly = steps.every((l) => /:\s*\.?[0-9.]+rem;/.test(l.split(/--text/)[1].replace(/^[^:]*:/, ':')) || /rem/.test(l));
check('the shipped --text-* scale', steps.length === 12 && remOnly,
  `${steps.length} step(s), ${remOnly ? 'all rem' : 'NOT all rem'}`,
  '12 steps from 2xs to hero, declared in rem');

// ---- row: faces, files, data:, bytes in the build (delegated to the checker) -----
const bundle = run(['node', path.join('scripts', 'checks', 'check-font-bundle.mjs')]);
if (!bundle.ran || bundle.status !== 0) {
  check('the built font surface', false, `checker exited ${bundle.status} (2 means there is no build to read)`, '13 blocks, 12 files + 1 data:, 13/13 swap, 0 absent, 0 orphans');
} else {
  const b = bundle.out;
  const m = {
    blocks: /@font-face blocks\s+(\d+)/.exec(b)?.[1],
    refs: /src url\(\) refs\s+(\d+)\s+=\s+(\d+) file refs \+ (\d+) inline/.exec(b),
    swap: /font-display: swap\s+(\d+) of (\d+)/.exec(b),
    absent: /referenced but absent\s+(\d+)/.exec(b)?.[1],
    orphans: /on disk, never ref'd\s+(\d+)/.exec(b)?.[1],
    // TWO facts, not one. The numeric line is 'unaskable' when git could not be asked, so
    // a pattern that only accepts digits yields undefined there and the row reports
    // "undefined commit(s)" -- right verdict, misleading sentence. Read both and say which.
    stale: /commits that could change these numbers since the build: (\d+)/.exec(b)?.[1],
    freshness: /verdict: (CURRENT|STALE|UNKNOWN)[:\s]?([^\n]*)/.exec(b)?.[1],
    // The verdict's own reason. The bare word was the whole report: "verdict STALE;
    // 0 commit(s)" reads as a contradiction (zero commits, not current?) when the
    // cause was a stylesheet modified after the build -- the OTHER input to the
    // verdict. Keep the reason so the row explains itself.
    freshnessReason: /verdict: (?:CURRENT|STALE|UNKNOWN)[:\s]?([^\n]*)/.exec(b)?.[1],
  };
  const okBundle = m.blocks === '13' && m.refs?.[1] === '13' && m.refs?.[2] === '12' && m.refs?.[3] === '1'
    && m.swap?.[1] === '13' && m.swap?.[2] === '13' && m.absent === '0' && m.orphans === '0';
  check('the built font surface', okBundle,
    `blocks=${m.blocks} refs=${m.refs?.[1]} (${m.refs?.[2]} files + ${m.refs?.[3]} data) swap=${m.swap?.[1]}/${m.swap?.[2]} absent=${m.absent} orphans=${m.orphans}`,
    '13 blocks; 13 refs = 12 files + 1 data:; 13/13 swap; 0 absent; 0 orphans');
  check('the artifact is current with HEAD', m.stale === '0' && m.freshness === 'CURRENT',
    m.freshness === undefined
      ? 'the checker printed no verdict line, so freshness was never measured'
      : `verdict ${m.freshness}; ${m.stale ?? 'an unaskable number of'} commit(s) on the font surface since the build${m.freshnessReason ? ` -- ${m.freshnessReason}` : ''}`,
    'verdict CURRENT with 0 commits -- rebuild (cd ui && npm run build) before trusting the figures above');
}

// ---- rows: the bundle-budget gate this plan now makes claims about ----------------
// Population, every time: these greps are scoped to the paths where the thing would HAVE
// to live, not to the whole repo. A whole-repo search for a script name counts prose about
// its absence as a hit; see the tablet row's message.
const WF = ['.github/workflows'];
const WIRING = ['.github/workflows', '.githooks', 'scripts/checks/check-ui.mjs', 'scripts/check.sh'];

const src = run(['git', '--no-optional-locks', 'grep', '-n', '-e', 'BUDGET_WOFF2_KB', '-e', "woff2:", '--', 'scripts/checks/check-bundle.mjs']);
const woff2Line = /BUDGET_WOFF2_KB\s*\?\?\s*(\d+)/.exec(src.out)?.[1];
check('the budget gate prices .woff2 (dd12da524)', src.ran && src.out.includes('woff2:'),
  `woff2 budget present, default prints as ${woff2Line ?? '?'} KB (value shown, not asserted)`,
  'a woff2 entry in `budgets` in scripts/checks/check-bundle.mjs');

const wfGate = run(['git', '--no-optional-locks', 'grep', '-l', '-i', '-e', 'check-bundle', '-e', 'bundle:check', '--', ...WF]);
// This claim was INVERTED by d3ae1e201, which added `Bundle budget (desktop)` and
// `(tablet)` steps to dev-ci.yml#ui-test. The row that asserted the absence fired, and now
// asserts the presence -- so a future edit that drops those steps goes red instead of
// quietly returning to the state this whole thread was about.
const wfFiles = wfGate.out.trim() === '' ? [] : wfGate.out.trim().split('\n').filter(Boolean);
check('the budget gate runs in a live workflow', wfGate.ran && wfFiles.length >= 1 && wfFiles.some((f) => /dev-ci\.yml$/.test(f)),
  `${wfFiles.length} live workflow(s) name it: ${wfFiles.join(', ') || 'none'}`,
  '>=1, with dev-ci.yml among them -- if this drifts the CI steps were deleted, and the `ci` block on the bundle-budget row became a lie in the same commit');

// This claim was INVERTED on 2026-10-23. It asserted the ABSENCE of a budget step in
// scripts/check.sh -- the half of notes.md item 37 that dd12da524 did not close -- and it
// fired, correctly, the moment that step landed (the bundle-budget self-test, added with
// the gate's own cases). That is the THIRD inversion of this shape in this file and the
// reason the row is written as a claim either way: pointing at the deficiency is what
// makes the fix announce itself, and pointing at the requirement afterwards is what stops
// the fix being deleted in silence.
//
// The row still separates a MENTION from a CALL, for the same reason the tablet row below
// does: the first draft of that one counted a comment naming the script as a caller.
/** A git-grep hit with its `path:line:` prefix removed, so comment detection sees the code. */
const strip = (l) => l.replace(/^[^:]+:\d+:/, '');

const shGate = run(['git', '--no-optional-locks', 'grep', '-i', '-n', 'bundle budget', '--', 'scripts/check.sh']);
const shLines = shGate.out.trim() === '' ? [] : shGate.out.trim().split('\n').filter(Boolean);
const shCalls = shLines.filter(isCall);
check('scripts/check.sh runs the budget gate', shGate.ran && shCalls.length >= 1,
  `${shLines.length} mention(s), ${shCalls.length} outside comments${shCalls.length ? ` -- ${strip(shCalls[0]).trim().replace(/\s+/g, ' ')}` : ''}`,
  '>=1 non-comment step -- notes.md item 37 is closed. If this drops the step was deleted, and the bundle-budget runner label in scripts/gates.json has become a lie');

// This claim was INVERTED by b89747b28: the tablet budget used to have no caller, and the
// row existed to say so. It fired the moment the leg landed, which is the whole point of
// putting it here -- but it also over-counted, reporting 2 calls where there is 1, because
// the second hit was this lane's own comment line naming the script inside the file that
// calls it. A line mentioning a command is not a line running it, and that is true inside
// code files as well as inside .md, so the row now separates the two numbers and shows the
// surviving line rather than asking to be believed.
const tabletHits = run(['git', '--no-optional-locks', 'grep', '-n', 'bundle:check:mobile', '--', ...WIRING]);
const allHits = tabletHits.out.trim() ? tabletHits.out.trim().split('\n').filter(Boolean) : [];
const codeHits = allHits.filter(isCall);
const tabletProse = run(['git', '--no-optional-locks', 'grep', '-l', 'bundle:check:mobile', '--', '.']);
const proseCount = tabletProse.out.trim().split('\n').filter(Boolean).length;
check('the tablet budget is called by the runner that exists', tabletHits.ran && codeHits.length >= 1,
  `${allHits.length} mention(s) in ${WIRING.join(', ')}, ${codeHits.length} outside comments${codeHits.length ? ` -- \`${strip(codeHits[0]).trim().replace(/\s+/g, ' ')}\`` : ''}; files repo-wide naming it: ${proseCount}`,
  '>=1 non-comment call -- notes.md item 38, closed by b89747b28. If this drifts the leg was deleted, and the `bundle budget (mobile)` needle in scripts/gates.json has become a lie as well');

const gateRows = run(['node', '-e', "const g=require('./scripts/gates.json').gates;const r=g.find(x=>x.id==='bundle-budget');console.log(JSON.stringify({found:!!r,status:r&&r.status,runners:r&&r.runners,ci:(r&&r.ci)??'absent'}))"]);
let gj = {};
try { gj = JSON.parse(gateRows.out.trim() || '{}'); } catch { gj = {}; }
// The row that used to assert `ci` was ABSENT now asserts it points somewhere real.
// Reading the workflow file is the difference: a ci block naming a retired `.bak`
// pipeline, or a job that no longer exists in it, satisfies "a key is present" and
// enforces nothing -- which is exactly the shape AGENTS.md documents for `required`.
const ciBlock = (gj.ci && gj.ci !== 'absent') ? gj.ci : null;
const ciWfPath = ciBlock ? path.join(REPO, '.github', 'workflows', path.basename(ciBlock.workflow ?? '')) : null;
const ciJobDeclared = !!(ciWfPath && fs.existsSync(ciWfPath) && String(ciBlock.job)
  && fs.readFileSync(ciWfPath, 'utf8').split('\n').includes(`  ${ciBlock.job}:`));
check('the manifest ci block points at a job declared in a live workflow',
  gateRows.status === 0 && gj.found === true && !!ciBlock && !/\.bak$/.test(String(ciBlock.workflow)) && ciJobDeclared,
  `ci=${JSON.stringify(ciBlock)} -> ${ciBlock ? path.basename(ciBlock.workflow) : 'none'}${ciJobDeclared ? ` job '${ciBlock.job}' declared` : ` job '${ciBlock.job ?? '-'}' NOT declared at job indent`}; status=${gj.status} is policy language, this row is the machine state beside it`,
  'a real workflow file (not .bak) with that job key -- if this drifts, either the steps or the row was edited and the other was left behind');

// ---- row: the rules themselves ---------------------------------------------------
// Spawned through process.execPath and the package's own bin script: `npx` is a .cmd
// shim on Windows and execFileSync does not resolve it, so the first version of this
// row reported "could not parse the vitest summary" when in fact nothing had run --
// which is a drift verdict about the instrument, not about the plan, and the worst kind.
const VITEST_BIN = path.join(REPO, 'ui', 'node_modules', 'vitest', 'vitest.mjs');
const dirty = run(['git', '--no-optional-locks', 'status', '--porcelain', '--', 'ui/src']);
if (!dirty.ran) { console.error('git status could not run (status ' + dirty.status + ')'); process.exit(2); }
const dirtyLines = dirty.out.trim().split('\n').filter(Boolean);
if (!fs.existsSync(VITEST_BIN)) {
  check('the sixteen rules', false, `vitest not installed at ${path.relative(REPO, VITEST_BIN)} -- row could not run`,
    'at most 1 failure, and that one only while a walked path is dirty');
} else {
  const suite = run([process.execPath, VITEST_BIN, 'run', 'src/__tests__/themeTokenCompliance.test.ts', '--reporter=verbose'], { cwd: path.join(REPO, 'ui') });
  const suiteOut = suite.out ?? '';
  const failed = /Tests\s+(?:(\d+) failed \| )?(\d+) passed(?: \((\d+)\))?/.exec(suiteOut);
  if (!failed) {
    check('the sixteen rules', false, 'could not parse the vitest summary (did the run start?)',
      'at most 1 failure, and that one only while a walked path is dirty');
  } else {
    const nf = Number(failed[1] ?? 0);
    // This row used to allow one failure while a walked path was dirty. The allowance was
    // written for a specific borrowed red -- `--shadow-md` in another session's UNCOMMITTED
    // ui/src/features/sales/CartPanelLineItem.css -- and that red cleared on 2026-09-16
    // while the tree stayed dirty. A temporary tolerance with no expiry condition becomes a
    // mask: it would have accepted any new failure silently. So: zero, and the dirty tree is
    // a NOTE about what the green covers, never a reason to grade a red as passing.
    check('the sixteen rules (frozen: zero failures since the borrowed red cleared)', nf === 0,
      `${nf} failed | ${failed[2]} passed (of ${failed[3] ?? '?'})`,
      '0 failures. If the only failure is again a borrowed one from a dirty walked path, that is a '
      + 'conversation with the lane that owns the file -- not a reason to loosen this row again.');

    // The two walkers in that suite print their own populations in their case titles. Take
    // the numbers from the run and the floors from the test's own source: restating 575 or
    // 120 here would create a second copy of a value whose whole purpose is to be one.
    const srcTest = fs.readFileSync(path.join(REPO, 'ui', 'src', '__tests__', 'themeTokenCompliance.test.ts'), 'utf8');
    const floor = (name) => Number(new RegExp(`const ${name} = (\\d+);`).exec(srcTest)?.[1] ?? NaN);
    const jsTitle = /the script walk opened every directory it was pointed at \((\d+) files in hand\)/.exec(suiteOut);
    const cssTitle = /the CSS walk opened every directory it was pointed at \((\d+) sheets in hand\)/.exec(suiteOut);
    const jsFloor = floor('scriptFloor');
    check('both walkers print their own denominator, above their own floor',
      !!jsTitle && !!cssTitle && Number.isFinite(jsFloor) && Number(jsTitle[1]) >= jsFloor,
      `script walk ${jsTitle ? jsTitle[1] : 'title not printed'} files against a floor of ${Number.isFinite(jsFloor) ? jsFloor : 'unreadable'} (item 36 quotes 671 at its writing); CSS walk ${cssTitle ? cssTitle[1] : 'title not printed'} sheets`,
      'both case titles present and the JS count at or above the floor declared in the test source -- if the title vanished the guard was deleted, and if the count fell the walk narrowed');

    // notes.md item 39's published number, executed rather than remembered.
    const reach = run(['node', '-e', "const g=require('./scripts/gates.json').gates;const r=g.filter(x=>x.status==='required'&&!x.ci);console.log(r.length+'|'+r.map(x=>x.id).join(','))"]);
    const [rc, ids] = (reach.out || '').trim().split('|');
    check('notes.md item 39: the count of required rows with no ci block', reach.status === 0 && rc === '5',
      `${rc} row(s): ${ids}`,
      `5 -- if this drifts a row gained or lost CI coverage: repair item 39 and this literal together. 6 -> 8 on 2026-09-19: root-policy had already joined without a re-count (the seventh), and the ADR #55 lane added server-origins, which is local-only by design. bundle-budget left this set in d3ae1e201. 8 -> 10 on 2026-09-20: env-docs joined at 226812432 (ci(gates): require every read env var to be documented) and unified-routes at eac292c91 (fix(unified): route the device-link endpoints to the licence server). Both carry status required, no ci key, and a single scripts/check.sh runner -- the same local-only shape as server-origins and root-policy, not a ci key that went missing. 10 -> 14 on 2026-09-30: NINE joins against FIVE leaves, and the class PEAKED at 17 on the way -- adr-status c830c89e7 and site-links e06264931 joined; data-testid-compliance and perf-smoke LEFT at 2af6b9e90 (chore(gates): label the two unenforceable gates advisory, per C25), which is a decision and not a lost pointer; unsafe-safety joined at e4e3937a2; auditor-selftests left at c76430ec12; shell-syntax and workflow-syntax joined at 18d665f8f and left again at 2bc3403ad; checker-selftest-companions joined at 94de1fcb3; local-matrix-checkers joined at 0d8e90286 and left at b821794b1; local-matrix-unlisted-gates joined at 326a44c7d. 14 -> 17 on 2026-10-02: THREE joins (core-size, gate-completeness, script-tests) rostered with status required and no CI blocks. 17 -> 21 on 2026-10-08: FOUR joins (docs-orphans, audit-stamps, nav-paths, ci-claims) rostered with status required and local runners. 21 -> 19 on 2026-10-15: TWO leaves (unsafe-safety, audit-stamps) wired into dev-ci.yml#static-gates with ci blocks. 19 -> 12 on 2026-10-19: SEVEN leaves, every one a gate that had been enforced only by check.sh and gained a real CI job -- measured commit by commit, not summed from intent: 17bc90e32 21 -> 20 (unsafe-safety gained its workflow step), 1b19253ca 20 -> 19 (audit-stamps re-checked and wired on every PR), 1022f35fa 19 -> 13 (SIX docs checkers -- orphans, site-links, nav-paths, env-docs, adr-status, ci-claims -- given jobs in dev-ci.yml#static-gates), ca463447d 13 -> 12 (clippy). NOTE this literal sat at 19 while the true count was already 12, and this row reported DRIFT for it on the first full-matrix run that reached it -- correct behaviour for a pinned figure, and the reason the pin exists. 12 -> 13 on 2026-10-23: ONE join, scratch-leak-gate at 52ac568ae (test(guards): add the scratch-leak gate and stop the fifth copy of the scratch root), rostered with status required and check.sh as its only runner -- the same local-only shape as the twelve already here, not a ci key that went missing. Raised by the author of that commit's gate, not by a CI job losing its pointer. 14 -> 5 on 2026-11-08: NINE leaves in TWO wiring commits, measured commit by commit against git show <rev>:scripts/gates.json and not summed from subjects: b76c7d563 (debt-ledger, core-size, server-origins, unified-routes, pipeline-verdicts) and 70ec6adab (root-policy, script-tests, gate-completeness, updater-signature) -- the late dev-ci.yml#static-gates wiring that gave each a real CI job. Zero joiners: all five current members were pin-time members. shell-registration also left this class at 222764655 but was never a pin-time member -- it joined and left inside the window, churn the count never saw. 5 -> 6 on 2026-11-09: ONE join, flake-receipt-junit added at 0ffeb554fb (fix(gates): see indented check.sh steps and classify the deliberate exceptions), rostered with status required and check.sh as its only runner -- local-runner-only by design as the cargo-test fallback emits no JUnit report. 6 -> 7 on 2026-12-22: ONE join, money-exponent-parity (a84885493 feat(verify): grade the three copies of the money exponent against each other) -- rostered status required with check.sh as its only runner, because its three subjects span Rust, the bridge and the UI and no single CI job builds all three; rust-clippy and updater-signature left this class by gaining dev-ci jobs, perf-smoke left by becoming advisory. 7 -> 6 on 2026-12-23 (development-goal round 106): money-exponent-parity gained ci: dev-ci.yml#static-gates -- its row had said no single CI job builds all three copies (Rust, bridge, UI), but the checker only READS those sources, so the wiring cost is a checkout rather than a build. 6 -> 5 on 2026-12-23 (development-goal round 107): migration -- the SQLite migrate-up smoke and idempotency -- gained a real dev-ci.yml job of its own (migration), which check.sh:97 had already been calling 'the CI migration job' while the job did not exist. 5 -> 4 on 2026-12-23 (development-goal round 108): flake-receipt-junit was not uncovered -- dev-ci.yml#cargo-nextest had been running Check Nextest flake receipt all along and the manifest simply lacked the ci block that said so. That is the understating direction of the same defect, and it is the reason the count is worth keeping. 4 -> 5 on 2026-12-26 (PR #159 round 3): ONE join, opener-scope rostered at 45f7e498c with status required and check.sh as its only runner -- local-only by design, its own gates.json note says no workflow step runs it yet and naming a ci block would claim CI enforcement that does not exist. The five are docker-dry-run, e2e, opener-scope, checker-selftest-companions, local-matrix-unlisted-gates. Note this expected text still led with a stale 6 while the literal pinned 4; both move to 5 together here.  Wave 7 gate repairs rowed opener-scope required with check.sh as its only runner -- its steps ran unrowed, and no workflow runs the checker yet, so the row honestly carries no ci block until CI wiring lands. `);

    // Informational, not a verdict: in a shared checkout the tree is dirty more often
    // than it is clean, and a tool that reports that as drift every day is a tool whose
    // drift signal gets ignored. It is recorded because AGENTS.md's rule binds every
    // walker -- a green over a dirty tree is a claim about the disk, not about HEAD.
    cleanNote = dirtyLines.length === 0
      ? 'walked tree clean -- the green above is a claim about HEAD'
      : `walked tree NOT clean (${dirtyLines.length} path(s) under ui/src dirty) -- the green above is a claim about the disk, not a revision`;
  }
}


console.log('\n  claims published by this lane (todo-font-system.md + notes.md items 37 onward), executed');
for (const r of results) {
  console.log(`   ${r.pass ? 'OK  ' : 'DRIFT'}  ${r.name}`);
  console.log(`          observed : ${r.observed}`);
  if (!r.pass) console.log(`          expected : ${r.expected}`);
}
if (cleanNote) console.log(`   NOTE   ${cleanNote}`);
console.log('\n  not covered here (needs a browser): `node ui/e2e/font-visual-audit.mjs` -- the');
console.log('  before/after pair, the type-scale table and the artifact age come from that run.');
const n = results.filter((r) => r.pass).length;

// THE FLOOR. "every covered row agreed" and "no row was covered at all" print the same
// shape and both exited 0: measured 2026-10-23 on an emptied results list, which printed
// "0 of 0 covered rows agreed with the plan." and returned 0. An empty reasong set is not
// a clean bill of health -- it means the rows stopped being built, which is what happens
// when an early return or a thrown error skips the block above.
// (MIN_ROWS is declared once, beside exitCodeFor above.)
console.log(`\n  ${n} of ${results.length} covered rows agreed with the plan.`);
if (results.length < MIN_ROWS) {
  console.error(`\n  DRIFT  only ${results.length} row(s) were covered, expected at least ${MIN_ROWS}.`);
  console.error('  The claim set did not build: an early exit, a throw, or a deleted block.');
  console.error('  Reporting a clean plan over no rows would be a pass over nothing.');
}
// The SAME function --self-test grades, so the floor and the drift rule cannot diverge.
process.exit(exitCodeFor(results));

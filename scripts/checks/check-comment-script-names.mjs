#!/usr/bin/env node
// ---------------------------------------------------------------------------
// check-comment-script-names.mjs
// ---------------------------------------------------------------------------
// WHY THIS EXISTS
//
// A comment that names a script path is read as a FACT by every checker that
// walks raw text with a path-shaped regex. Three rounds in one session paid
// that bill, and each was found by a DIFFERENT gate:
//
//   round 43  scripts/verify/verify-release-workflow.py extracts referenced paths from
//             the RAW workflow text, so a pin comment reading 'python3
//             a gate script spelled out produced 'referenced path missing: <that name>'
//             and reddened a CI-required gate.
//   round 44  scripts/verify/verify-runner-claims.py CLAIM_RES treats ANY script-looking
//             name within 40 chars of the phrase 'in CI' as a
//             CI-enforcement claim, so the SAME comment example read as a claim
//             that the named gate runs in CI -- red since the commit that added
//             it, invisible because round 43 ran the sibling
//             verify-runner-commands.py and not this one.
//
// Both were one defect: a name a human typed into a comment, unmetered. The two
// checkers above grade what a name MEANS (resolves / runs in CI); this gate
// grades the cheaper fact underneath them -- a comment-named script path that
// exists NOWHERE in the tree -- so the class ends here instead of being
// re-discovered by whichever raw-text checker runs next.
//
// WHAT IS FLAGGED
//
// A path-shaped token in a COMMENT that carries a 'scripts/' segment and ends
// in .py, .mjs or .sh, when no such file exists under the repo root or beside
// the file carrying the comment. Run positions are NOT this gate's population:
// scripts/verify/verify-runner-commands.py grades those and resolves them correctly.
//
// WHAT IS DELIBERATELY NOT GRADED, AND WHY
//
//   - A token the line itself records as history. The HISTORICAL vocabulary is
//     inherited from verify-runner-claims.py, which is the tested copy in this
//     repo: every entry describes a PAST state by construction (used to,
//     formerly, no longer, replaced by, superseded, at the time, once, dead,
//     did not run). A runner comment often says what a step USED to call, and
//     that record is evidence, not drift.
//   - A token expanded from a variable ($TMP/.../scripts/x.py): it names a
//     copy of the tree in a temp directory, not a path in this one.
//   - An absolute token (/opt/scripts/x.sh): not a repo-relative claim.
//   - docs/, journals and dated audits. A prose document quotes checker names
//     all day, usually as history; that population belongs to
//     verify-runner-claims.py, and this gate stays on the RUNNER SURFACES --
//     workflows, hooks and the check.sh matrix -- because that is where both
//     real defects lived, and because a checker's own body comments are full of
//     synthetic fixture paths (measured 2026-12-11: 150 files under scripts/
//     yield 7 rows, of which two are a temp-dir fixture named bad.sh
//     inside one checker's self-test narrative). A census there buys noise, not
//     signal: the same measurement is recorded in the plan row so a later round
//     can widen the population with the numbers in hand rather than on a hunch.
//
// HOW IT READS
//
// Disk, not HEAD. The question is whether a reader can resolve the name, and a
// lane mid-edit does not delete files -- unlike the citation gates, whose line
// numbers slide under a dirty tree and which therefore read HEAD.
//
// Exit codes: 0 clean, 1 findings, 2 could not run.

import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const WORKFLOW_DIR = '.github/workflows';
export const HOOKS_DIR = '.githooks';
export const SCRIPT_DIR = 'scripts';

export const WORKFLOW_FILE = /^[A-Za-z0-9_-]+\.yml$/;
export const SHELL_SUFFIX = '.sh';

// A path-shaped token. Deliberately permissive at the edges: the caller does
// the 'scripts/' and extension filtering, so a token is never cut in half by a
// trailing ':' (a trailing line number is not part of the path, and must not be
// mistaken for one). The
// optional leading dot is what keeps a dotfile path (.agents/..., .githooks/...)
// from being read as a bare name; without it a real path graded as missing.
export const TOKEN = /(?:\.{0,2}\/?)?[A-Za-z0-9_][A-Za-z0-9_./-]*/g;

// Extensions this gate grades: a comment naming one of these means a file a
// human can run.
export const GRADED_EXT = new Set(['py', 'mjs', 'sh']);

export const SCRIPTS_SEGMENT = 'scripts/';

// The per-line exemption, in the family's spelling (ci-python-pin uses the
// same shape).
export const PRAGMA = /comment-script-names:\s*allow\b/;

// Words that turn a sentence into a record of the past. Every entry describes a
// past state BY CONSTRUCTION, which is what keeps this from muting a live claim;
// the vocabulary is inherited from verify-runner-claims.py, the tested copy.
export const HISTORICAL = /\b(?:retired|was in|were in|used to|no longer|formerly|previously|replaced by|superseded|histor(?:y|ical)|at the time|once|dead|did not run|renamed to)\b/i;

/**
 * The comment half of a line, or null when it carries none.
 *
 * Quote-aware so a '#' inside a shell string is not read as a comment, and
 * boundary-aware so 'echo a#b' keeps its token: a '#' starts a comment only at
 * the start of the line or after whitespace.
 */
export function commentPart(line) {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (inSingle) {
      if (ch === "'") inSingle = false;
      continue;
    }
    if (inDouble) {
      if (ch === '"' && line[i - 1] !== '\\') inDouble = false;
      continue;
    }
    if (ch === "'") {
      inSingle = true;
      continue;
    }
    if (ch === '"') {
      inDouble = true;
      continue;
    }
    if (ch === '#' && (i === 0 || /\s/.test(line[i - 1]))) {
      return line.slice(i);
    }
  }
  return null;
}

/**
 * True when the token is a path-shaped name this gate can resolve.
 *
 * A token preceded by '$' is a variable expansion (a copy of the tree in a temp
 * directory, not a path in this one), and an absolute token is not a repo
 * claim. Everything else -- including '..' and '.' prefixes -- is resolved by
 * the caller against both the repo root and the carrying file's own directory,
 * which is where a relative spelling is actually pointing.
 */
export function gradeableToken(token, prevChar) {
  if (prevChar === '$') return false;
  if (token.startsWith('/')) return false;
  return true;
}

/**
 * Every directory a comment-named path could be relative to.
 *
 * The original rule resolved against exactly two places: the repo root and the
 * carrying file's own directory. That reads a nested directory's documented
 * commands as MISSING, because a usage line under a nested directory spells a
 * sibling name on purpose -- the documented cwd is that directory, not the
 * file's own one. Measured 2026-12-11 over 5,485 tracked text files: 51 tokens
 * resolve only through an intermediate directory, so the two-location rule
 * would have false-positived on every one of them. This returns the root,
 * then every prefix of the carrying file's own directory, which subsumes the
 * old two places and adds the ones between.
 */
export function candidateDirs(name, root, ownDir) {
  const dirs = [''];
  const push = (cand) => {
    if (cand !== '' && !dirs.includes(cand)) dirs.push(cand);
  };
  const own = name.includes('/') ? name.slice(0, name.lastIndexOf('/')) : '';
  push(own);
  const rel = ownDir === root ? '' : ownDir.startsWith(root + '/') ? ownDir.slice(root.length + 1) : ownDir;
  const parts = rel === '' ? [] : rel.split('/');
  for (let i = 1; i <= parts.length; i += 1) push(parts.slice(0, i).join('/'));
  return dirs;
}

/**
 * One finding per offending line: { file, line, text }.
 *
 * Resolution is the ancestor rule (see candidateDirs): a name spelled
 * relative to the root, to the carrying file's own directory, or to any
 * directory between them is not a finding, because the command it documents
 * is run from whichever of those is the cwd.
 */
export function scanFile(name, text, root, ownDir) {
  const lines = text.split('\n');
  const findings = [];
  for (let i = 0; i < lines.length; i += 1) {
    const raw = lines[i];
    const comment = commentPart(raw);
    if (comment === null) continue;
    const window = [lines[i - 1] || '', raw, lines[i + 1] || ''].join('\n');
    if (PRAGMA.test(window)) continue;
    if (HISTORICAL.test(comment)) continue;
    TOKEN.lastIndex = 0;
    let m = TOKEN.exec(comment);
    while (m !== null) {
      const token = m[0];
      const prev = m.index > 0 ? comment[m.index - 1] : '';
      const idx = token.indexOf(SCRIPTS_SEGMENT);
      const dot = token.lastIndexOf('.');
      const ext = dot === -1 ? '' : token.slice(dot + 1).toLowerCase();
      if (idx !== -1 && GRADED_EXT.has(ext) && gradeableToken(token, prev)) {
        const dirs = candidateDirs(name, root, ownDir);
        const resolves = dirs.some((dir) => existsSync(join(root, dir, token)));
        if (!resolves) {
          findings.push({ file: name, line: i + 1, text: comment.trim() });
          break;
        }
      }
      m = TOKEN.exec(comment);
    }
  }
  return findings;
}

/** The runner surfaces this gate walks, as root-relative paths, sorted. */
export function runnerFiles(root) {
  const out = [];
  // Recursive: check.sh and the other shell runners invoke nested scripts
  // (scripts/<area>/...), and those bodies carry comments too. One level
  // would have stopped seeing them the moment the subdirectories landed.
  const walk = (dir, filter) => {
    const full = join(root, dir);
    if (!existsSync(full)) return;
    let entries;
    try {
      entries = readdirSync(full, { withFileTypes: true }).sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    } catch (_e) {
      return;
    }
    for (const ent of entries) {
      const rel = join(dir, ent.name);
      if (ent.isDirectory()) {
        walk(rel, filter);
      } else if (filter(ent.name)) {
        out.push(rel);
      }
    }
  };
  walk(WORKFLOW_DIR, (f) => WORKFLOW_FILE.test(f));
  walk(HOOKS_DIR, (f) => !f.endsWith('.bak'));
  walk(SCRIPT_DIR, (f) => f.endsWith(SHELL_SUFFIX));
  return out.filter((rel) => {
    try {
      return statSync(join(root, rel)).isFile();
    } catch (_e) {
      return false;
    }
  });
}

export function runCheck(root) {
  const files = runnerFiles(root);
  if (files.length === 0) {
    return { exit: 2, out: 'could not run: no runner files under ' + root };
  }
  const findings = [];
  for (const rel of files) {
    const p = join(root, rel);
    let text;
    try {
      text = readFileSync(p, 'utf8');
    } catch (_e) {
      continue;
    }
    findings.push(...scanFile(rel, text, root, dirname(p)));
  }
  if (findings.length === 0) {
    return {
      exit: 0,
      out: 'clean - ' + String(files.length) + ' runner file(s), every comment-named script path resolves',
    };
  }
  const body = findings
    .map((f) => '  ' + f.file + ':' + String(f.line) + ' - ' + f.text)
    .join('\n');
  return {
    exit: 1,
    out: 'comment-named script path(s) that exist nowhere: ' + String(findings.length) + '\n' + body,
  };
}

function want(got, expect, label) {
  if (got === expect) return;
  process.stdout.write('NOT OK  ' + label + ': got ' + JSON.stringify(got) + ' want ' + JSON.stringify(expect) + '\n');
  process.exit(1);
}

export function selfTest() {
  // A real file under the tree, so the resolver direction is proved against
  // something that exists rather than a mock.
  const here = dirname(fileURLToPath(import.meta.url));
  // here is scripts/checks; the root the self-test resolves against is the
  // tree above scripts/.
  const root = dirname(dirname(here));
  const me = 'check-comment-script-names.mjs';
  const meRef = 'scripts/checks/' + me;

  // 1. a comment naming a real script is clean.
  want(scanFile('w.yml', '# see ' + meRef + ' for the rule', root, here).length, 0, 'a resolvable script name is clean');
  // 2. a comment naming a missing script is flagged, with file and line.
  const f = scanFile('check.sh', '# see scripts/no-such-gate-xyz.py for the rule', root, join(root, 'scripts'));
  want(f.length, 1, 'a missing script name is flagged once');
  want(f[0].file, 'check.sh', 'the carrying file is named');
  want(f[0].line, 1, 'the line number is carried');
  // 3. a RUN position is not this gate's population -- commentPart sees no comment.
  want(commentPart('run: python3 scripts/no-such-gate-xyz.py'), null, 'a run position has no comment half');
  // 4. a '#' inside quotes is not a comment.
  want(commentPart("run: echo '#'"), null, 'a quoted # is not a comment');
  want(commentPart('# real comment') !== null, true, 'a leading # is a comment');
  // 5. a trailing comment after a run line IS graded.
  const t = scanFile('dev-ci.yml', '      - name: gate  # uses scripts/no-such-gate-xyz.mjs', root, here);
  want(t.length, 1, 'a trailing comment is graded');
  // 6. the HIST vocabulary skips a line that records the past.
  const h = scanFile('check.sh', '# scripts/no-such-gate-xyz.py used to run here', root, here);
  want(h.length, 0, 'a historical record is not flagged');
  // 7. the pragma exempts the line it sits on.
  const p = scanFile('check.sh', '# scripts/no-such-gate-xyz.py  # comment-script-names: allow planned', root, here);
  want(p.length, 0, 'the pragma exempts');
  // 8. an absolute token, or a variable expansion, is not gradeable.
  want(gradeableToken('/opt/scripts/x.sh', ' '), false, 'an absolute token is not gradeable');
  want(gradeableToken('TMP/scripts/scratch.py', '$'), false, 'a variable expansion is not gradeable');
  const v = scanFile('check.sh', '# python3 $TMP/oz-headcopy/scripts/verify/verify-scoped-reads.py', root, here);
  want(v.length, 0, 'a temp-dir transcript is not a finding');
  // 9. a dotfile path resolves -- without the leading dot a real path reads as missing.
  const d = scanFile('w.yml', '# output of .agents/skills/skill-drift-guard/scripts/detect.sh', root, here);
  want(d.length, 0, 'a dotfile script path resolves');
  // 10. a sibling resolution inside a nested scripts/ directory is clean.
  const nested = scanFile('x.mjs', '# see scripts/check-seo.mjs', root, join(root, 'website', 'scripts'));
  want(nested.length, 0, 'a sibling name resolves too');
  // 11. an empty population refuses rather than reporting clean.
  const bogus = join(root, 'definitely-not-a-runner-tree');
  want(runCheck(bogus).exit, 2, 'an unreadable tree refuses');
  // 12. a name spelled relative to an ANCESTOR directory resolves, which the
  //     two-location rule would have read as missing.
  const anc = scanFile('website/src/lib/guides.ts', '# run node scripts/' + 'check-seo.mjs', root, join(root, 'website', 'src', 'lib'));
  want(anc.length, 0, 'a name relative to an ancestor directory resolves');
  process.stdout.write('self-test: ' + String(12) + ' direction(s) ok\n');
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

// The repo's own entry-point convention, shared so this file cannot
// re-introduce the raw-string compare it would otherwise grade:
// TOOLING-SYMLINKGUARD-01 (9d953008d, 7c485f41c, scripts/lib/entry-point.mjs).
// invokedAsMain takes the module URL EXPLICITLY because a defaulted
// import.meta.url is evaluated inside the helper and every call site would
// compare the helper against itself.
import { invokedAsMain } from '../lib/entry-point.mjs';

if (invokedAsMain(process.argv[1], import.meta.url)) {
  process.exit(main(process.argv.slice(2)));
}

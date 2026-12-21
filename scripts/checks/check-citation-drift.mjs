#!/usr/bin/env node
// Source comments cite line numbers that still hold what they say.
//
// The UI has graded this since round 153: `ui/src/__tests__/featureCommentPaths.test.ts`
// walks `ui/src/features` (widened to api/hooks/components/utils/app/theme) and fails when a
// cross-file `path:N` citation points at a blank or past-EOF line. Nothing graded the rest of
// the tree, and the rest of the tree is where the citations live: rounds 23-31 re-anchored
// about seventy of them BY HAND, in `crates/`, `apps/`, `platform/`, `modules/`, `scripts/`
// and `website/`, because no gate could see one.
//
// SCOPE IS COMPLEMENTARY, NOT ADDITIVE. Every prefix the UI gate roots its walk in is
// EXCLUDED here (EXCLUDED_PREFIXES). A citation graded by two gates is a citation with
// two places to disagree, and the UI gate's narrow scope is its own measured
// false-positive rate. `ui/src/__tests__` stays outside both gates by that gate's own
// recorded measurement (featureCommentPaths.test.ts, the 2026-10-27 note): widening the
// walk to it found 249 citations, 104 of them on blank or past-EOF lines — a backlog,
// not a one-line scope change.
//
// IT READS HEAD, NOT THE WORKING TREE. A working-tree census echoes another lane's dirty
// files forever: while `apps/desktop-tauri/src/lib.rs` is being gutted into `app_builder.rs`,
// every citation into it reads past-EOF. Grading the committed tree means a clean HEAD is
// green and an uncommitted edit is simply not graded yet.
//
// GRADED CLASS: a citation whose LINE NUMBER cannot reach what it names — the start line
// is past the end of the target file, or a range overruns it. NOT graded, and why: a line
// that exists but holds something else. That class needs the symbol the comment MEANS, which
// a line number does not carry, and the measured false-positive rate is real:
// `crates/kasirmu-core/src/db/regional_tests.rs` line 176 cites the empty-string literal of the
// org-layer COALESCE array (db/regional.rs, around line 114), which really is the claim.
// Punctuation is sometimes
// the claim. Only a LEADING comment line is scanned, which is the shape the UI gate grades
// too; a trailing `// note` beside code is out of scope until someone measures it.
//
// HISTORICAL RECORDS ARE EXEMPT, and the vocabulary is COPIED from the UI gate rather than
// reinvented: the verb list (moved / was / were / formerly / previously / used to / at tip /
// deleted / removed / retired) on the cite line or the line above it, an `AS OF <sha>` or
// `fixed <sha>` stamp within two lines, and a `citation-drift: allow <reason>` pragma on the
// line or either side. "Extracted verbatim from KdsScreen.tsx:718-855 AS OF 7d0dc4d60^" is a
// claim about a revision; demanding it resolve against a file that has since been cut in half
// would demand the opposite of the truth.
//
// EXIT: 0 clean, 1 findings, 2 could not run (nothing in scope, or git unavailable).

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { invokedAsMain } from '../lib/entry-point.mjs';

/** One newline, spelled once so no string literal has to carry a raw escape. */
const NL = String.fromCharCode(10);

/** A resolvable TARGET token: `name.ext:N` or `name.ext:N-M`. Targets may carry any extension. */
const CITE = /([A-Za-z0-9_./-]+\.(?:rs|tsx?|css|js|mjs|cjs|go|py|sh|sql|kt|java|swift|md|ftl|toml|ya?ml|json|html)):(\d+)(?:-(\d+))?/g;

/** Extensions a CITING file may carry. */
const CITING_EXT = new Set(['.rs', '.ts', '.tsx', '.css', '.js', '.mjs', '.cjs', '.go', '.py', '.sh', '.sql', '.kt', '.java', '.swift']);
/** The UI gate's own walk roots. Excluded so the two gates never grade the same line. */
const EXCLUDED_PREFIXES = ['ui/src/features', 'ui/src/api', 'ui/src/hooks', 'ui/src/components', 'ui/src/utils', 'ui/src/app', 'ui/src/theme', 'ui/src/__tests__'];
/** A citation whose line says one of these points at a REVISION, not the tree. */
const HIST_VERBS = /\b(moved|was|were|formerly|previously|used to|at tip|deleted|removed|retired)\b/i;
/** The second spelling: a range pinned to a commit is counterfactual by construction. */
const HIST_STAMP = /AS OF\s+[0-9a-f]{7,}|fix(?:ed)?\s+[0-9a-f]{7,}/i;
/** The pragma, this gate's own spelling of the `dead-ref: ok:` idiom. */
const PRAGMA = 'citation-drift: allow';
/** Comment openers per language family. A Rust attribute is not a comment. */
const SLASH_MARKERS = ['//', '/*', '*'];
const HASH_MARKERS = ['#'];
const SQL_MARKERS = ['--'];

/** Run git in `root`; hand back the raw spawn result so exit 1 is data, not a throw. */
function git(root, args, input) {
  const opts = { maxBuffer: 512 * 1024 * 1024 };
  if (input !== undefined) opts.input = input;
  const r = spawnSync('git', ['-c', 'user.name=citation-drift', '-c', 'user.email=citation-drift@invalid', '-C', root].concat(args), opts);
  if (r.error) throw r.error;
  return r;
}

function markersFor(ext) {
  if (ext === '.py' || ext === '.sh') return HASH_MARKERS;
  if (ext === '.sql') return SQL_MARKERS;
  return SLASH_MARKERS;
}

function lineCount(text) {
  if (text === '' || text === null || text === undefined) return 0;
  const parts = text.split(String.fromCharCode(10));
  return text.endsWith(String.fromCharCode(10)) ? parts.length - 1 : parts.length;
}

/** HEAD paths, NUL-separated, so a path containing a space cannot be split. */
function headPaths(root) {
  const r = git(root, ['ls-tree', '-r', 'HEAD', '--name-only', '-z']);
  if (r.status !== 0 || r.error) return null;
  return r.stdout.toString('utf8').split('\0').filter((s) => s.length > 0);
}

/** Citing files: our extensions, minus every prefix the UI gate already grades. */
function citingScope(paths) {
  return paths.filter((p) => {
    const ext = path.posix.extname(p).toLowerCase();
    if (!CITING_EXT.has(ext)) return false;
    return !EXCLUDED_PREFIXES.some((pre) => p === pre || p.startsWith(pre + '/'));
  });
}

/** One cat-file --batch round trip: HEAD blob text for every requested path. */
function headContents(root, relPaths) {
  const map = new Map();
  if (relPaths.length === 0) return map;
  const req = relPaths.map((x) => 'HEAD:' + x).join(String.fromCharCode(10)) + String.fromCharCode(10);
  const r = git(root, ['cat-file', '--batch'], req);
  if (r.status !== 0 || r.error) return map;
  const buf = r.stdout;
  let i = 0;
  let idx = 0;
  while (idx < relPaths.length && i < buf.length) {
    const nl = buf.indexOf(0x0a, i);
    if (nl < 0) break;
    const parts = buf.toString('utf8', i, nl).trim().split(' ');
    const size = Number(parts[2]);
    if (parts[1] !== 'blob' || !Number.isFinite(size)) {
      map.set(relPaths[idx], null);
      i = nl + 1;
      idx += 1;
      continue;
    }
    const start = nl + 1;
    map.set(relPaths[idx], buf.toString('utf8', start, start + size));
    i = start + size + 1;
    idx += 1;
  }
  return map;
}

/** Every citation in one HEAD blob, with its line index and the raw line text. */
function scanBlob(relPath, text) {
  const ext = path.posix.extname(relPath).toLowerCase();
  const markers = markersFor(ext);
  const lines = text.split(String.fromCharCode(10));
  const rows = [];
  let depth = 0;
  for (let i = 0; i < lines.length; i += 1) {
    const tr = lines[i].trim();
    const tracksBlocks = markers.indexOf('/*') >= 0;
    const opened = tracksBlocks ? (lines[i].match(/\/\*/g) || []).length : 0;
    const closed = tracksBlocks ? (lines[i].match(/\*\//g) || []).length : 0;
    const wasInBlock = depth > 0;
    depth = Math.max(0, depth + opened - closed);
    const isComment = wasInBlock || opened > 0 || markers.some((m) => tr.startsWith(m));
    if (!isComment) continue;
    CITE.lastIndex = 0;
    let m = CITE.exec(lines[i]);
    while (m !== null) {
      rows.push({ file: relPath, line: i + 1, target: m[1], from: Number(m[2]), to: m[3] === undefined ? null : Number(m[3]), text: tr });
      m = CITE.exec(lines[i]);
    }
  }
  return rows;
}

/** Near-path first, then a UNIQUE basename suffix. Ambiguous or absent means prose. */
function resolveTarget(citingRel, tgt, pathSet) {
  const dir = path.posix.dirname(citingRel);
  const cands = [tgt, dir === '.' ? tgt : path.posix.join(dir, tgt), path.posix.join(dir, '..', tgt)];
  for (const c of cands) {
    if (pathSet.has(c)) return c;
  }
  let hit = null;
  let count = 0;
  for (const p of pathSet) {
    if (p.endsWith('/' + tgt)) {
      hit = p;
      count += 1;
      if (count > 1) return null;
    }
  }
  return count === 1 ? hit : null;
}

/** A claim about the past, not the tree: verb list, a stamp, or this gate's pragma. */
function isHistorical(lines, idx) {
  const citeLine = ((lines[idx - 1] ?? '') + ' ' + (lines[idx] ?? ''));
  if (HIST_VERBS.test(citeLine)) return true;
  const lo = Math.max(0, idx - 2);
  const hi = Math.min(lines.length - 1, idx + 2);
  for (let k = lo; k <= hi; k += 1) {
    if (HIST_STAMP.test(lines[k] || '')) return true;
  }
  for (let k = Math.max(0, idx - 1); k <= Math.min(lines.length - 1, idx + 1); k += 1) {
    if ((lines[k] || '').includes(PRAGMA)) return true;
  }
  return false;
}

/** Grade one repository against its own HEAD. */
function analyse(root) {
  let error = null;
  const paths = headPaths(root);
  if (paths === null) {
    return { error: 'cannot read HEAD in ' + root + ' (not a git repository, or git is unavailable)', scanned: 0, citations: 0, unresolved: 0, exempt: 0, findings: [] };
  }
  const pathSet = new Set(paths);
  const scope = citingScope(paths);
  const first = headContents(root, scope);
  const rows = [];
  for (const rel of scope) {
    const t = first.get(rel);
    if (t === null || t === undefined) continue;
    const got = scanBlob(rel, t);
    for (const r of got) rows.push(r);
  }
  const wanted = new Set();
  for (const r of rows) {
    const t = resolveTarget(r.file, r.target, pathSet);
    if (t !== null) wanted.add(t);
  }
  const second = headContents(root, [...wanted].filter((t) => !first.has(t)));
  const contents = new Map();
  for (const [k, v] of first) contents.set(k, v);
  for (const [k, v] of second) contents.set(k, v);
  const findings = [];
  let citations = 0;
  let unresolved = 0;
  let exempt = 0;
  for (const row of rows) {
    citations += 1;
    const resolved = resolveTarget(row.file, row.target, pathSet);
    if (resolved === null) { unresolved += 1; continue; }
    const targetText = contents.get(resolved);
    if (targetText === null || targetText === undefined) continue;
    const lines = contents.get(row.file).split(String.fromCharCode(10));
    if (isHistorical(lines, row.line - 1)) { exempt += 1; continue; }
    const n = lineCount(targetText);
    if (n === 0) continue;
    if (row.from > n) {
      findings.push(Object.assign({}, row, { resolved, lines: n, kind: 'past-EOF' }));
    } else if (row.to !== null && row.to > n) {
      findings.push(Object.assign({}, row, { resolved, lines: n, kind: 'range-overrun' }));
    }
  }
  return { scanned: scope.length, citations, unresolved, exempt, findings, error };
}

/** One finding, one line, one obvious repair. */
function report(res) {
  const out = [];
  if (res.error) {
    out.push('error: ' + res.error);
    out.push('utility: reads HEAD, never the working tree - a dirty file is not graded yet');
    return out.join(NL);
  }
  out.push('citation-drift: ' + res.citations + ' citation(s) in ' + res.scanned + ' file(s) at HEAD; ' + res.findings.length + ' point past the end of their target (' + res.exempt + ' historical, ' + res.unresolved + ' unresolvable)');
  if (res.findings.length === 0) out.push('citation drift: no findings');
  for (const f of res.findings) {
    const span = f.to === null ? String(f.from) : String(f.from) + '-' + String(f.to);
    const tag = f.kind === 'range-overrun' ? 'range overruns' : 'past EOF';
    out.push('  ' + f.file + ':' + f.line + ' -> ' + f.target + ':' + span + ' (' + tag + ') target has ' + f.lines + ' line(s) at HEAD');
  }
  return out.join(NL);
}

/** A self-contained git repo built in the OS temp dir: two rounds, no fixture paths. */
function makeFixture(base, commitMsg) {
  if (fs.existsSync(base)) fs.rmSync(base, { recursive: true, force: true });
  fs.mkdirSync(base, { recursive: true });
  const r0 = git(base, ['init', '--quiet']);
  if (r0.status !== 0) return null;
  const w = (rel, text) => {
    const abs = path.join(base, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, text);
  };
  w('.gitignore', String.fromCharCode(10));
  w('crates/reg.rs', 'l1' + String.fromCharCode(10) + 'l2' + String.fromCharCode(10) + 'l3' + String.fromCharCode(10) + 'l4' + String.fromCharCode(10) + 'l5' + String.fromCharCode(10));
  w('other/reg.rs', 'unrelated' + String.fromCharCode(10));
  w('crs.rs', 'a' + String.fromCharCode(10) + 'b' + String.fromCharCode(10) + 'c' + String.fromCharCode(10));
  const r1 = git(base, ['add', '.']);
  if (r1.status !== 0) return null;
  const r2 = git(base, ['commit', '-m', 'seed', '--allow-empty']);
  if (r2.status !== 0) return null;
  const r3 = git(base, ['branch', '-M', 'main']);
  if (r3.status !== 0) return null;
  w('notes.txt', 'round two' + String.fromCharCode(10));
  const r4 = git(base, ['add', '.']);
  if (r4.status !== 0) return null;
  return git(base, ['commit', '-m', commitMsg]);
}

/** The ladder: one want() per measured case. */
function selfTest() {
  const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'citdrift-st-'));
  let ok = 0;
  let bad = 0;
  function want(got, expect, label) {
    const same = String(got) === String(expect);
    if (same) { ok += 1; } else { bad += 1; }
    console.log('  ' + (same ? 'PASS' : 'FAIL') + ' ' + label + ': got ' + String(got));
  }
  const NLJ = String.fromCharCode(10);
  const mk = makeFixture(tmp, 'add the sibling targets');
  if (mk === null || mk.status !== 0) {
    console.log('FIXTURE FAILED (cannot create a git repo)');
    fs.rmSync(tmp, { recursive: true, force: true });
    return 2;
  }
  function head(rel, text) {
    const abs = path.join(tmp, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, text);
    return git(tmp, ['add', '.']).status === 0 && git(tmp, ['commit', '-m', 'write ' + rel]).status === 0;
  }
  const probe = (n) => {
    const r = analyse(tmp);
    return r.error !== null ? 'ERR:' + r.error : String(r.findings.filter((f) => f.file === n).length);
  };
  const ok1 = head('crates/a.rs', '// cites crates/reg.rs:9 and crates/reg.rs:2-9' + NLJ);
  if (ok1) {
    want(probe('crates/a.rs'), 2, 'both the past-EOF start and the overrunning range are found');
  } else bad += 1;
  const ok2 = head('crates/a.rs', '// crates/reg.rs:4 and crates/reg.rs:1-2 point at real lines' + NLJ);
  if (ok2) {
    want(probe('crates/a.rs'), 0, 'an in-range start and a within-range span are findings-free');
  } else bad += 1;
  const ok3 = head('crates/a.rs', '// crates/reg.rs:99 moved to other/reg.rs' + NLJ);
  const ok4 = head('crates/a.rs', '// crates/reg.rs:98 was the third line' + NLJ);
  const ok5 = head('crates/a.rs', '// crates/reg.rs:97 AS OF 123456789abc' + NLJ);
  const ok6 = head('crates/a.rs', '// crates/reg.rs:96 citation-drift: allow: deliberate historical record' + NLJ);
  const ok7 = head('crates/a.rs', '// crs.rs:44' + NLJ);
  const ok8 = head('crates/a.rs', '// ghost.rs:44' + NLJ);
  const ok9 = head('crates/a.rs', 'fn real_code() -> u32 { 7 } // crates/reg.rs:9 outside a leading comment' + NLJ);
  const ok10 = head('crates/b.py', '# crates/reg.rs:9' + NLJ);
  if (ok3 && ok4 && ok5 && ok6 && ok7 && ok8 && ok9 && ok10) {
    want(probe('crates/a.rs'), 0, 'the verb the stamp and the pragma each exempt a record');
    want(probe('crates/b.py'), 1, 'a python hash comment is graded, and the same coordinate is found');
  } else bad += 1;
  const ok11 = head('crates/c.ts', '/* block open' + NLJ + ' * crates/reg.rs:9 inside a block comment' + NLJ + ' */' + NLJ);
  const ok12 = head('crates/d.rs', '#[derive(Debug)]' + NLJ + '// crates/reg.rs:9 after an attribute' + NLJ);
  if (ok11 && ok12) {
    want(probe('crates/c.ts'), 1, 'a citation inside a block comment is graded');
    want(probe('crates/d.rs'), 1, 'a rust attribute is not a comment opener');
  } else bad += 1;
  const grown = Array.from({ length: 9 }, (_, i) => 'grown ' + String(i + 1)).join(String.fromCharCode(10)) + String.fromCharCode(10);
  fs.writeFileSync(path.join(tmp, 'crates/reg.rs'), grown);
  want(probe('crates/d.rs'), 1, 'an uncommitted edit to the target is not graded (HEAD is read)');
  const badRoot = path.join(tmp, 'does-not-exist');
  want(analyse(badRoot).error !== null, true, 'an unreadable root reports could not run');
  const empty = fs.mkdtempSync(path.join(os.tmpdir(), 'citdrift-empty-'));
  want(analyse(empty).error !== null, true, 'a root that is not a repo reports could not run (not one nested INSIDE a repo: git discovery climbs)');
  fs.rmSync(empty, { recursive: true, force: true });
  fs.rmSync(tmp, { recursive: true, force: true });
  console.log(bad === 0 ? 'SELF-TEST OK (' + ok + ' case(s))' : 'SELF-TEST FAILED (' + bad + ')');
  return bad === 0 ? 0 : 1;
}

/** CLI entry: utility, then the two modes. */
function main(argv) {
  const args = argv.slice(2);
  const root = path.resolve(process.cwd());
  if (args.indexOf('--self-test') >= 0) return selfTest();
  if (args.indexOf('--help') >= 0 || args.indexOf('-h') >= 0) {
    console.log('usage: check-citation-drift.mjs [--self-test] [--quiet]');
    console.log('  --self-test  run the fixture ladder (exit 0 clean, 1 findings, 2 could not run)');
    console.log('  --quiet      print only the error line');
    console.log('reads HEAD, never the working tree: a dirty file is not graded yet');
    return 0;
  }
  const quiet = args.indexOf('--quiet') >= 0;
  let res;
  try {
    res = analyse(root);
  } catch (err) {
    console.log('error: ' + (err && err.message ? err.message : String(err)));
    return 2;
  }
  if (res.error !== null) {
    console.log('error: ' + res.error);
    return 2;
  }
  if (!quiet) console.log(report(res));
  if (res.findings.length > 0) return 1;
  return 0;
}

// The compare itself lives in ./lib/entry-point.mjs (TOOLING-SYMLINKGUARD-01, 9d953008d):
// this file first carried a homebrew compare of its own -- a seventh copy of the idiom
// the shared module exists to end. It answered false for a SYMLINKED invocation, because
// node resolves import.meta.url to the real path while process.argv[1] keeps the name the
// caller typed, so the checker exited 0 having run NOTHING. That is not theoretical here:
// scripts/sabotage-selftests.py stages its mutants through exactly such a symlink, which
// is how the copy was caught -- every gutted candidate scored a vacuous SURVIVED because
// the self-test never executed. The shared spelling realpaths both sides.
if (invokedAsMain(process.argv[1], import.meta.url)) process.exit(main(process.argv));

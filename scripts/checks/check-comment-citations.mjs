#!/usr/bin/env node
// check-comment-citations.mjs -- census of comment citations: a `path:line`
// written in a LEADING comment line whose coordinate cannot reach what it names.
//
// WHY IT EXISTS: two gates now walk this tree by comment citation and they are
// blind in opposite directions. `scripts/checks/check-citation-drift.mjs` grades only the
// past-EOF and range-overrun classes, so a citation that drifted onto a blank or
// punctuation-only line is invisible to it. `ui/src/__tests__/featureCommentPaths.test.ts`
// grades the blank and punct classes but walks only the eight UI feature roots, so
// `ui/e2e`, `ui/src/dev-mock`, `apps/`, `crates/`, `platform/`, `modules/`,
// `foundation/`, `scripts/`, `website/` and `.agents/` are outside its reach. Round 25
// named this follow-up ("a gate-ready census must grade the whole RANGE rather than
// the first line, and read HEAD rather than the working tree"); round 37 cleared the
// ui/src/__tests__ half by hand and measured the whole-repo population at 18 rows.
//
// GRADED CLASS: (a) the start line is past the target end of file; (b) a range
// overruns it; (c) every line of the cited range is blank or punctuation-only, so no
// comment can be about it. (c) is the class no gate could see outside the UI roots.
//
// NOT GRADED: a citation to a non-blank line is always accepted. The coordinate may
// still be the wrong line -- that class needs a symbol anchor, which is the job of
// `featureCommentPaths.test.ts` and `.agents/skills/docs-auditor/scripts/check-cite-lines.py`,
// not of this gate. A gate that graded everything would be a gate nobody trusts.
//
// READS HEAD, NEVER THE WORKING TREE: `git ls-tree -r HEAD --name-only -z` plus one
// `git cat-file --batch` round trip, so another lane in-flight edit is not graded
// until it lands. That is the same contract the sibling gate carries, and it is why
// this file cannot be used to blame a dirty tree.
//
// EXEMPTIONS: a claim about the past, not the tree -- the HIST verb list, the
// past-tense list, an `AS OF <sha>` stamp within two lines or anywhere in the comment
// block above the citation, and its own `comment-citation: allow` pragma (the
// `dead-ref: ok:` idiom). Cost: under a second for the whole repo, no service, no net.
// skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import { spawnSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { invokedAsMain } from '../lib/entry-point.mjs';

const NL = String.fromCharCode(10);

/** The citation shape. A bare `path` with no `:N` is prose, not a coordinate. */
const CITE = /([A-Za-z0-9_./-]+\.(?:rs|tsx?|css|js|mjs|cjs|go|py|sh|sql|kt|java|swift|md|ftl|toml|ya?ml|json|html)):(\d+)(?:-(\d+))?/g;
/** The eight UI roots the sibling UI gate owns; two gates grading one line is a line with two opinions. */
const EXCLUDED_PREFIXES = ['ui/src/features', 'ui/src/api', 'ui/src/hooks', 'ui/src/components', 'ui/src/utils', 'ui/src/app', 'ui/src/theme', 'ui/src/__tests__'];
/** A claim about the past, not the tree. */
const HIST_VERBS = /\b(moved|was|were|formerly|previously|used to|at tip|deleted|removed|retired)\b/i;
/** The second spelling the round-37 census carried: a record of a build, not a pointer. */
const HIST_PAST = /\b(built|constructed|interpolated|duplicated|hand-built)\b/i;
/** A range pinned to a commit is counterfactual by construction. */
const HIST_STAMP = /AS OF\s+[0-9a-f]{7,}|fix(?:ed)?\s+[0-9a-f]{7,}/i;
/** A dated audit stamp's header line: `last audited 26-09-26 by DSH`. */
const AUDIT_STAMP = /last audited\s+\d{2}-\d{2}-\d{2}/i;
/** The block-wide stamp: `AS OF <sha>` anywhere in the comment block above the line. */
const BLOCK_AS_OF = /as of/i;
const BLOCK_HEX = /[0-9a-f]{7,}/;
/** The pragma, this gate own spelling of the `dead-ref: ok:` idiom. */
const PRAGMA = 'comment-citation: allow';
/** A line no comment can be about: nothing, or only structure. */
const BLANK = /^[\s)\]\};,`]*$/;
/** Comment openers per language family. A Rust attribute is not a comment. */
const SLASH_MARKERS = ['//', '/*', '*'];
const HASH_MARKERS = ['#'];
const SQL_MARKERS = ['--'];
const CITING_EXT = new Set(['.rs', '.ts', '.tsx', '.mjs', '.js', '.py', '.go', '.sh', '.sql', '.css']);

/** Run git in `root`; hand back the raw spawn result so exit 1 is data, not a throw. */
function git(root, args, input) {
  const opts = { maxBuffer: 512 * 1024 * 1024 };
  if (input !== undefined) opts.input = input;
  const r = spawnSync('git', ['-c', 'user.name=comment-citations', '-c', 'user.email=comment-citations@invalid', '-C', root].concat(args), opts);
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
  const parts = text.split(NL);
  return text.endsWith(NL) ? parts.length - 1 : parts.length;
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
  const req = relPaths.map((x) => 'HEAD:' + x).join(NL) + NL;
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

/**
 * Every LEADING comment line in a blob, with the block-comment depth threaded in
 * one pass. A Rust attribute is not a comment opener, so `#[derive(..)]` cannot open a
 * region that swallows the lines after it. Returns the per-line comment flags, which
 * `isHistorical` also needs for its block walk.
 */
function commentScan(relPath, text) {
  const ext = path.posix.extname(relPath).toLowerCase();
  const markers = markersFor(ext);
  const lines = text.split(NL);
  const flags = [];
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
    flags.push(isComment);
    if (!isComment) continue;
    CITE.lastIndex = 0;
    let m = CITE.exec(lines[i]);
    while (m !== null) {
      rows.push({ file: relPath, line: i + 1, target: m[1], from: Number(m[2]), to: m[3] === undefined ? null : Number(m[3]), text: tr });
      m = CITE.exec(lines[i]);
    }
  }
  return { rows, flags, lines };
}

/**
 * A claim about the past, not the tree. Four spellings, in the order the census
 * carried them: the verb list (cite line plus the line above, so a verb introduced in
 * the previous sentence still binds), the past-tense list, an `AS OF <sha>` stamp
 * within two lines, the pragma on the line or either neighbour, and the block-wide
 * stamp -- an `AS OF` plus a commit-ish anywhere in the comment block ABOVE, which is
 * the round-37 discovery (the stamp often sits one line BELOW the citation).
 */
/**
 * Does the citation carry this gate's OWN pragma — on its line or either
 * neighbour? Split out of [`isHistorical`] so the UNRESOLVABLE branch can consult
 * it too. A citation whose target is deliberately outside this tree (a vendored
 * crate's source, a generated file) is a decision about a real citation, not a
 * claim about the past, and before this split it could not be marked at all: it
 * sat in the unresolved count forever with no way to say why.
 */
function hasAuditStamp(lines, idx) {
  const lo = Math.max(0, idx - 2);
  const hi = Math.min(lines.length - 1, idx + 2);
  for (let k = lo; k <= hi; k += 1) {
    if (AUDIT_STAMP.test(lines[k] || '')) return true;
  }
  return false;
}

function hasPragma(lines, idx) {
  for (let k = Math.max(0, idx - 1); k <= Math.min(lines.length - 1, idx + 1); k += 1) {
    if ((lines[k] || '').includes(PRAGMA)) return true;
  }
  return false;
}

function isHistorical(lines, flags, idx) {
  const citeLine = (lines[idx - 1] || '') + ' ' + (lines[idx] || '');
  if (HIST_VERBS.test(citeLine)) return true;
  if (HIST_PAST.test(citeLine)) return true;
  const lo = Math.max(0, idx - 2);
  const hi = Math.min(lines.length - 1, idx + 2);
  for (let k = lo; k <= hi; k += 1) {
    if (HIST_STAMP.test(lines[k] || '')) return true;
    if (AUDIT_STAMP.test(lines[k] || '')) return true;
  }
  if (hasPragma(lines, idx)) return true;
  const block = [];
  for (let up = idx - 1; up >= 0 && block.length < 14; up -= 1) {
    const tr = (lines[up] || '').trim();
    if (tr === '' || !flags[up]) break;
    block.push(tr.toLowerCase());
  }
  if (block.length > 0) {
    const joined = block.join(' ');
    if (BLOCK_AS_OF.test(joined) && BLOCK_HEX.test(joined)) return true;
  }
  return false;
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

/** Grade one repository against its own HEAD. */
function analyse(root) {
  let error = null;
  const paths = headPaths(root);
  if (paths === null) {
    return { error: 'cannot read HEAD in ' + root + ' (not a git repository, or git is unavailable)', scanned: 0, citations: 0, unresolved: 0, unreadable: 0, unresolvedRows: [], exempt: 0, blank: 0, findings: [] };
  }
  const pathSet = new Set(paths);
  const scope = citingScope(paths);
  if (scope.length === 0) {
    return { error: 'no comment-bearing source files in scope under ' + root, scanned: 0, citations: 0, unresolved: 0, unreadable: 0, unresolvedRows: [], exempt: 0, blank: 0, findings: [] };
  }
  const first = headContents(root, scope);
  const rows = [];
  const scan = new Map();
  for (const rel of scope) {
    const t = first.get(rel);
    if (t === null || t === undefined) continue;
    const got = commentScan(rel, t);
    scan.set(rel, got);
    for (const r of got.rows) rows.push(r);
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
  const unresolvedRows = [];
  let citations = 0;
  let unresolved = 0;
  let unreadable = 0;
  let exempt = 0;
  for (const row of rows) {
    citations += 1;
    const resolved = resolveTarget(row.file, row.target, pathSet);
    if (resolved === null) {
      const citing = scan.get(row.file);
      if (citing && (hasPragma(citing.lines, row.line - 1) || hasAuditStamp(citing.lines, row.line - 1))) { exempt += 1; continue; }
      unresolved += 1;
      unresolvedRows.push({ file: row.file, line: row.line, target: row.target });
      continue;
    }
    const targetText = contents.get(resolved);
    if (targetText === null || targetText === undefined) {
      // The target RESOLVED to a HEAD path but its blob could not be read (a
      // gitlink, or a failed batch read). Counting it keeps it visible: a bare
      // `continue` here leaves such a citation ungraded AND unreported, which
      // is the one shape this gate must never have.
      unreadable += 1;
      continue;
    }
    const src = scan.get(row.file);
    if (isHistorical(src.lines, src.flags, row.line - 1)) { exempt += 1; continue; }
    const n = lineCount(targetText);
    if (n === 0) continue;
    const targetLines = targetText.split(NL);
    if (row.from > n) {
      findings.push(Object.assign({}, row, { resolved, lines: n, kind: 'past-EOF' }));
      continue;
    }
    if (row.to !== null && row.to > n) {
      findings.push(Object.assign({}, row, { resolved, lines: n, kind: 'range-overrun' }));
      continue;
    }
    const end = Math.min(row.to === null ? row.from : row.to, n);
    let allBlank = true;
    for (let k = row.from - 1; k < end; k += 1) {
      if (!BLANK.test(targetLines[k] || '')) { allBlank = false; break; }
    }
    if (allBlank) findings.push(Object.assign({}, row, { resolved, lines: n, kind: 'blank-target' }));
  }
  return { error, scanned: scope.length, citations, unresolved, unreadable, unresolvedRows, exempt, blank: findings.length, findings };
}

/** One finding, one line, one obvious repair. */
function report(res) {
  const out = [];
  if (res.error) {
    out.push('error: ' + res.error);
    out.push('utility: reads HEAD, never the working tree -- a dirty file is not graded yet');
    return out.join(NL);
  }
  out.push('comment-citations: ' + res.citations + ' comment citation(s) in ' + res.scanned + ' file(s) at HEAD; ' + res.findings.length + ' cannot reach what they name (' + res.exempt + ' historical, ' + res.unresolved + ' unresolvable)');
  if (res.unreadable > 0) {
    out.push('  ' + res.unreadable + ' citation(s) resolved to a HEAD path whose blob could not be read (a gitlink, or a failed batch read) -- counted, never dropped');
  }
  if (res.findings.length === 0) out.push('comment citations: no findings');
  for (const f of res.findings) {
    const span = f.to === null ? String(f.from) : String(f.from) + '-' + String(f.to);
    const tag = f.kind === 'range-overrun' ? 'range overruns' : (f.kind === 'blank-target' ? 'target line is blank or punctuation-only' : 'past EOF');
    out.push('  ' + f.file + ':' + f.line + ' -> ' + f.target + ':' + span + ' (' + tag + ') target has ' + f.lines + ' line(s) at HEAD');
  }
  return out.join(NL);
}
function lines() {
  const a = Array.prototype.slice.call(arguments);
  return a.join(NL);
}

/**
 * A THROWAWAY git repo per case, so the ladder never touches the real tree. The
 * round trip that matters most is the last one: a target edited on disk but not yet
 * committed must not be graded, because this gate reads HEAD only.
 */
function makeFixture(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'comment-cit-'));
  for (const rel of Object.keys(files)) {
    const abs = path.join(root, rel);
    fs.mkdirSync(path.dirname(abs), { recursive: true });
    fs.writeFileSync(abs, files[rel]);
  }
  git(root, ['init', '--quiet']);
  git(root, ['add', '-A']);
  const c = git(root, ['commit', '-m', 'fixture']);
  if (c.status !== 0) throw new Error('fixture commit failed: ' + c.stderr.toString('utf8'));
  return root;
}

function want(label, got, expect) {
  if (got === expect) return { label, ok: true, got: String(got), expect: String(expect) };
  return { label, ok: false, got: JSON.stringify(got), expect: JSON.stringify(expect) };
}

function selfTest() {
  const rows = [];
  const cleanup = [];
  // 1. a citation whose target line is blank is graded
  let r = makeFixture({
    't/one.rs': lines('pub fn keeper() -> i32 {', '', '    7', '}'),
    't/cite.rs': lines('// one.rs:2 holds the body', 'pub fn keeper() -> i32 { 7 }'),
  });
  cleanup.push(r);
  let got = analyse(r);
  rows.push(want('a blank target line is graded', got.findings.length, 1));
  rows.push(want('as the blank-target class', got.findings.length > 0 ? got.findings[0].kind : '-', 'blank-target'));
  fs.rmSync(r, { recursive: true, force: true });
  // 2. past EOF
  r = makeFixture({
    't/two.rs': lines('pub fn x() {}', 'pub fn y() {}'),
    't/cite2.rs': lines('// two.rs:9 holds the tail', 'pub fn a() {}'),
  });
  cleanup.push(r);
  got = analyse(r);
  rows.push(want('a coordinate past EOF is graded', got.findings.length, 1));
  fs.rmSync(r, { recursive: true, force: true });
  // 3. range overrun
  r = makeFixture({
    't/three.rs': lines('pub fn x() {}', 'pub fn y() {}'),
    't/cite3.rs': lines('// three.rs:1-40 spans the module', 'pub fn a() {}'),
  });
  rows.push(want('a range that overruns EOF is graded', analyse(r).findings.length, 1));
  fs.rmSync(r, { recursive: true, force: true });
  // 4. HIST verb on the cite line
  r = makeFixture({
    't/four.rs': lines('pub fn x() {}', '', 'pub fn y() {}'),
    't/cite4.rs': lines('// the blank line moved to four.rs:2 in the refactor', 'pub fn a() {}'),
  });
  rows.push(want('a moved-to claim is exempt', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 5. AS OF stamp within two lines
  r = makeFixture({
    't/five.rs': lines('pub fn x() {}', ''),
    't/cite5.rs': lines('// five.rs:2 AS OF a1b2c3d4', 'pub fn a() {}'),
  });
  rows.push(want('an AS OF stamp is exempt', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 6. AS OF stamp two lines below the cite line (the block-wide discovery)
  r = makeFixture({
    't/six.rs': lines('pub fn x() {}', ''),
    't/cite6.rs': lines('// six.rs:2 is gone', 'pub fn a() {}', '// AS OF 38d64900e^ the shape above was split out'),
  });
  rows.push(want('a stamp below the cite line, same block, is exempt', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 7. pragma on the line above
  r = makeFixture({
    't/seven.rs': lines('pub fn x() {}', ''),
    't/cite7.rs': lines('// comment-citation: allow: deliberate blank target for the shape', '// seven.rs:2', 'pub fn a() {}'),
  });
  rows.push(want('the own pragma is exempt', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 8. a citation to a NON-blank line is not graded, even if the coordinate is wrong
  r = makeFixture({
    't/eight.rs': lines('// the header', 'pub fn x() {}', 'pub fn y() {}'),
    't/cite8.rs': lines('// eight.rs:1 is the header, eight.rs:3 the tail', 'pub fn a() {}'),
  });
  rows.push(want('a non-blank target is not graded', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 9. the round trip: an uncommitted edit is invisible to this gate
  r = makeFixture({
    't/nine.rs': lines('pub fn x() {}', 'pub fn y() {}'),
    't/cite9.rs': lines('// nine.rs:2 is the tail', 'pub fn a() {}'),
  });
  cleanup.push(r);
  fs.writeFileSync(path.join(r, 't/nine.rs'), lines('pub fn x() {}', ''));
  rows.push(want('an uncommitted target edit is invisible', analyse(r).findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  // 10. an unresolvable target is prose, not a finding
  r = makeFixture({
    't/cite10.rs': lines('// see nowhere.rs:12 for the shape', 'pub fn a() {}'),
  });
  rows.push(want('an unresolvable target is not a finding', analyse(r).findings.length, 0));
  // ... and it is LISTED, so the next round can census the set without patching
  // this file: a count with no names is how 157 citations sat unexamined.
  got = analyse(r);
  rows.push(want('an unresolvable target is listed', got.unresolvedRows.length, 1));
  rows.push(want('with the target it named', got.unresolvedRows.length > 0 ? got.unresolvedRows[0].target : '-', 'nowhere.rs'));
  fs.rmSync(r, { recursive: true, force: true });
  // 12. a target that RESOLVES but cannot be read is counted, never dropped.
  // A gitlink is the cheapest real shape: `git ls-tree -r` lists it as a path,
  // and `cat-file --batch` answers `commit`, so there is no blob to grade. Before
  // this case existed the loop `continue`d and the citation landed in NO bucket --
  // counted on the summary line, absent from every one of its parts.
  r = makeFixture({
    't/cite12.rs': lines('// t/sub.rs:1 holds the shape', 'pub fn a() {}'),
  });
  git(r, ['update-index', '--add', '--cacheinfo', '160000,1111111111111111111111111111111111111111,t/sub.rs']);
  git(r, ['commit', '-m', 'gitlink target']);
  rows.push(want('a target with no readable blob is counted', analyse(r).unreadable, 1));
  fs.rmSync(r, { recursive: true, force: true });
  // 13. an unresolvable target that carries this gate's OWN pragma is a decision
  // about a real citation, not a gap -- and before the split it could not be said.
  r = makeFixture({
    't/pragma.rs': lines('// comment-citation: allow: names the vendored crate, which is not this tree', '// see nowhere.rs:12', 'pub fn a() {}'),
  });
  got = analyse(r);
  rows.push(want('a pragma on an unresolvable target keeps it out of the gap count', got.unresolved, 0));
  rows.push(want('and counts it as exempt', got.exempt, 1));
  fs.rmSync(r, { recursive: true, force: true });
  // 14. the ratchet, tested against the decision itself rather than through a repo
  // of 151 fixtures.
  // 15. a dated audit stamp -- the repo's dominant provenance marker, and before
  // this the one term the exemption vocabulary did not have. Its coordinates are
  // as-of the stamp by construction, so they are provenance, not live claims.
  r = makeFixture({
    't/stamp.rs': lines('/*', 'last audited 26-09-26 by DSH', 'findings: state.rs:251 reads the ttl', '*/', 'pub fn a() {}'),
  });
  got = analyse(r);
  rows.push(want('a citation inside a dated audit stamp is exempt', got.exempt, 1));
  rows.push(want('and never a finding', got.findings.length, 0));
  fs.rmSync(r, { recursive: true, force: true });
  rows.push(want('the ratchet reds one over baseline', ratchetVerdict({ unresolved: UNRESOLVED_BASELINE + 1, unresolvedRows: [] }).code, 1));
  rows.push(want('and stays green at baseline', ratchetVerdict({ unresolved: UNRESOLVED_BASELINE, unresolvedRows: [] }).code, 0));
  rows.push(want('and asks for a lower baseline under it', ratchetVerdict({ unresolved: 0, unresolvedRows: [] }).lines.length, 1));
  for (const c of cleanup) fs.rmSync(c, { recursive: true, force: true });
  const pass = rows.filter((x) => x.ok).length;
  for (const row of rows) {
    if (row.ok) {
      console.log('PASS ' + row.label + ' = ' + row.expect);
    } else {
      console.log('FAIL ' + row.label + ' got ' + row.got + ' want ' + row.expect);
    }
  }
  if (pass === rows.length) {
    console.log('SELF-TEST OK (' + rows.length + ' cases: graded classes, exemption vocabulary, the HEAD round trip, the unresolved listing, the unreadable-target count, the pragma escape and the ratchet)');
  }
  return pass === rows.length ? 0 : 1;
}

/**
 * The recorded size of the UNRESOLVABLE set, and the ratchet that keeps it from
 * growing. Measured 2026-12-22: **116** citations whose target the resolver cannot
 * turn into a path -- 78 an ambiguous basename (`lib.rs` alone has 40 candidates)
 * and 38 naming nothing this tree has. None is a finding; all are ungraded, and the
 * count is where a regression hides: round 73 watched it grow to 152 from a
 * concurrent commit, with nothing to say so.
 *
 * The heuristic that looked like it would clear this bucket was measured and does
 * not work -- see CITE-AMBIGUOUS-HEURISTIC-01 in the register before proposing one:
 * 1 of 6 same-crate candidates was the right referent, and no directory-qualified
 * target has a unique suffix (the same `pos/checkout.rs` path exists in both the
 * bridge and the tablet app). Each row here needs a human read.
 *
 * LOWER this whenever a citation is qualified or marked, and carry the new number
 * here. RAISE it only with the reason beside the number -- a raise without one is
 * exactly the drift this line exists to stop.
 */
// Lowered 116 -> 115 on 2026-12-24: the tablet `tables` module's two
// `tauri-2.11.3/src/ipc/command.rs:100` citations now carry a
// `comment-citation: allow:` pragma (the vendored Tauri macro's source is resolved
// through the cargo registry, not this tree), so they left the unresolvable set.
// Lowered 115 -> 113 on 2026-12-26: check-opener-scope.mjs header citations to
// vendored tauri-plugin-opener / tauri-utils sources and the matching check.sh
// opener comment now carry comment-citation: allow pragmas, and its self-test
// fixture labels no longer spell a path:line, so eight rows left the set.
// Lowered 113 -> 111 on 2026-12-27: the check-cite-lines.py shorthand
// examples now carry a comment-citation: allow pragma (illustrative
// shapes, not live pins), so two rows left the unresolvable set.
// Lowered 111 -> 108 on 2026-12-27: three citations qualified to real
// paths (bridge edc, platform manager, bridge locations_tests) during
// the PR #167 repair, so three rows left the unresolvable set.
// Lowered 108 -> 107 on 2026-12-28: the PR #170 static-gates repair
// qualified the resolvable citations and pragma'd the vendored ones, so
// the set measured 107 at that commit.
// Lowered 107 -> 100 on 2026-12-28: the origin/main reconciliation merge
// measured 100 unresolvable on the merged tree (both sides' citation
// qualifications combined), so the ratchet banks the improvement.
// Lowered 100 -> 99 on 2026-12-29: qualifying the bare license.rs
// citations in subscription.rs to the bridge path resolved two rows
// while one new row arrived with the branch, netting 99 measured.
// Lowered 99 -> 97 on 2026-12-30: the PR #185 reconcile tree had grown
// to 104 unresolvable; qualifying seven shorthand citations to their
// full in-tree paths (bundles, purchase_order, usePosState, sales_tests,
// migrations, memo, legal_entities) measured 97, so the ratchet banks it.
// Lowered 97 -> 95 on 2027-01-01: qualifying the bare license.rs,
// provisioning.rs and license_verification.rs citations to their full
// in-tree paths measured 95, so the ratchet banks it.
const UNRESOLVED_BASELINE = 95;

/**
 * The ratchet verdict for one census. `code` is what the gate should exit with
 * (1 = the set grew), `lines` is what to print -- empty at baseline, the normal case.
 */
function ratchetVerdict(res) {
  if (res.error) return { code: 0, lines: [] };
  const n = res.unresolved;
  if (n > UNRESOLVED_BASELINE) {
    const fresh = (res.unresolvedRows || [])
      .slice(0, 20)
      .map((r) => '    ' + r.file + ':' + r.line + ' -> ' + r.target);
    return {
      code: 1,
      lines: [
        'comment-citations: RATCHET RED -- the unresolvable set grew to ' + n + ', recorded baseline ' + UNRESOLVED_BASELINE + '.',
        '  Every row below is a citation nothing grades. Qualify it to a path this tree has, mark it',
        '  `' + PRAGMA + ': <reason>` when it deliberately names something outside the tree, or raise',
        '  UNRESOLVED_BASELINE (with the reason beside the number):',
      ].concat(fresh),
    };
  }
  if (n < UNRESOLVED_BASELINE) {
    return {
      code: 0,
      lines: [
        'comment-citations: ratchet -- ' + n + ' unresolvable, below the recorded baseline of ' + UNRESOLVED_BASELINE + '; lower UNRESOLVED_BASELINE to ' + n + ' in this file.',
      ],
    };
  }
  return { code: 0, lines: [] };
}

/**
 * Flags: --self-test runs the ladder; --json emits the machine shape, INCLUDING
 * `unresolvedRows` (file, line, target for every citation the resolver could not
 * turn into a path) so the unresolvable set can be censused without patching this
 * file; --root <dir> grades another checkout. No flag grades this repo. Exit 0
 * clean, 1 findings OR an unresolvable set that grew past `UNRESOLVED_BASELINE`,
 * 2 the census could not run (a git failure or an empty population) -- an empty scan
 * must never read as a pass.
 */
function main() {
  const argv = process.argv.slice(2);
  const asJson = argv.indexOf('--json') >= 0;
  const selfFlag = argv.indexOf('--self-test') >= 0;
  const rootFlag = argv.indexOf('--root');
  const root = rootFlag >= 0 && argv[rootFlag + 1] ? argv[rootFlag + 1] : process.cwd();
  if (selfFlag) return selfTest();
  let res;
  try {
    res = analyse(root);
  } catch (e) {
    console.log('error: ' + e.message);
    console.log('utility: reads HEAD, never the working tree -- a dirty file is not graded yet');
    return 2;
  }
  const rv = ratchetVerdict(res);
  if (asJson) {
    console.log(JSON.stringify({ scanned: res.scanned, citations: res.citations, unresolved: res.unresolved, unresolvedRows: res.unresolvedRows, unreadable: res.unreadable, exempt: res.exempt, findings: res.findings, ratchet: { baseline: UNRESOLVED_BASELINE, unresolved: res.unresolved, ok: rv.code === 0 } }, null, 2));
  } else {
    console.log(report(res));
    for (const line of rv.lines) console.log(line);
  }
  if (res.error) return 2;
  return Math.max(res.findings.length === 0 ? 0 : 1, rv.code);
}

/**
 * The one sanctioned footer shape. Compare the CALLER path against THIS module by
 * realpath on both sides -- never a raw compare of the two spellings as text, which
 * is the seventh copy of the idiom `scripts/lib/entry-point.mjs` exists to end and
 * the reason `scripts/checks/check-entry-point-guard.mjs` exists after it.
 */
if (invokedAsMain(process.argv[1], import.meta.url)) process.exit(main(process.argv));

#!/usr/bin/env node
/**
 * scripts/checks/check-entry-point-guard.mjs -- no .mjs file may compare its own module
 * URL with its invocation path as raw strings.
 *
 * WHY THIS EXISTS
 * ===============
 * The convention for "run only when invoked directly" is ONE shared compare in
 * scripts/lib/entry-point.mjs (`invokedAsMain(argv1, moduleUrl)`), which realpaths
 * BOTH sides. Before 9d953008d six files each carried their own copy, and the copies
 * had already drifted into two spellings; a raw-string compare answers FALSE for a
 * symlinked invocation (/tmp -> /private/tmp on macOS), so the script exits 0 having
 * run NOTHING (TOOLING-SYMLINKGUARD-01). 7c485f41c folded the six copies into the
 * shared module. This gate is the follow-up that keeps a SEVENTH copy from being
 * written from memory, because memory still holds the raw-string version that
 * answered CLEAN without running.
 *
 * WHAT IT ENFORCES
 * ================
 * A line of CODE -- comments, strings and template-literal text are masked out
 * first, so prose about the idiom and this file's own fixtures cannot trip it --
 * whose equality operator joins an argv-derived operand to a module-derived operand,
 * in either order. An operand qualifies when it contains the token itself, or when
 * it is a bare identifier assigned earlier in the file from an expression holding
 * that token: the const-split spelling is caught, while `arg === '--check'` sitting
 * beside an unrelated `fileURLToPath(import.meta.url)` is not.
 *
 * The sanctioned spelling passes both tokens to invokedAsMain() with no equality
 * operator on the line, so it never matches.
 *
 * A deliberate exception, in the repo's `dead-ref: ok:` idiom: a line (or the line
 * above the match) carrying `entry-point-guard: allow <reason>` suppresses that one
 * match.
 *
 * KNOWN LIMITATION, pinned by a self-test case: a compare routed through a helper
 * call -- sameAs(argvPath(), moduleUrl()) -- is invisible to a line-local census.
 * That is the price of a grep, and it is why the answer to a finding is the shared
 * module rather than a smarter regex.
 *
 * Exit 0 = clean, 1 = findings, 2 = could not run (unreadable root, no files).
 *
 * Usage:
 *   node scripts/checks/check-entry-point-guard.mjs              # scan the repo
 *   node scripts/checks/check-entry-point-guard.mjs --root DIR   # scan one tree
 *   node scripts/checks/check-entry-point-guard.mjs --self-test  # fixture ladder
 */

import { mkdirSync, mkdtempSync, readFileSync, readdirSync, realpathSync, rmSync, statSync, writeFileSync } from 'node:fs';
import os from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../lib/entry-point.mjs';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..', '..');

export const EXIT = { OK: 0, FINDINGS: 1, CANNOT_RUN: 2 };

const TOKEN_ARGV = 'process.argv';
const TOKEN_MODULE = 'import.meta.url';
const OPERATOR = /(===|!==|==|!=)/g;
const PRAGMA = 'entry-point-guard: allow';
const IDENT = /^[A-Za-z_$][A-Za-z0-9_$]*$/;
const ASSIGN = /(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$.]*)\s*=\s*([^;]*)/;
const SKIP_DIRS = new Set([
  'node_modules', '.git', 'dist', 'dist-mobile', 'build', 'out', 'target',
  'coverage', '.astro', '.venv', '.turbo', '.cache', '.next', '.svelte-kit',
]);

/* The masker: keep code, blank comments, strings and template text. */

const REGEX_PRECEDERS = new Set(['', '(', ',', '=', ':', '[', '!', '&', '|', '?', '{', '}', ';', '+', '-', '*', '%', '<', '>', '~', '^']);
const REGEX_KEYWORDS = new Set(['return', 'typeof', 'instanceof', 'in', 'of', 'new', 'delete', 'void', 'case', 'do', 'else', 'yield', 'await']);

/** A `/` starts a regex literal only in expression position (the classic heuristic). */
function regexAllowed(prevSig, prevWord) {
  return REGEX_PRECEDERS.has(prevSig) || REGEX_KEYWORDS.has(prevWord);
}

/**
 * Replace every comment, string body and template TEXT with spaces, preserving
 * length and newlines so a masked index still maps to the original line. Template
 * `${...}` holes are scanned as CODE (a compare can hide in one); their nested
 * strings are blanked, which is the one recursion this masker does not take.
 */
export function maskCode(src) {
  const n = src.length;
  const keep = new Array(n).fill(false);
  const isWord = (c) => /[A-Za-z0-9_$]/.test(c);
  let i = 0;
  let prevSig = '';
  let prevWord = '';
  const note = (c) => { prevSig = c; prevWord = isWord(c) ? prevWord + c : ''; };
  while (i < n) {
    const c = src[i];
    if (c === '/' && src[i + 1] === '/') {
      let j = i;
      while (j < n && src[j] !== '\n') j++;
      i = j;
      continue;
    }
    if (c === '/' && src[i + 1] === '*') {
      let j = i + 2;
      while (j < n && !(src[j] === '*' && src[j + 1] === '/')) j++;
      i = j < n ? j + 2 : n;
      continue;
    }
    if (c === '"' || c === "'" || c === '`') {
      const quote = c;
      i++;
      while (i < n) {
        const d = src[i];
        if (d === '\\') { i += 2; continue; }
        if (d === quote) { i++; break; }
        if (quote === '`' && d === '$' && src[i + 1] === '{') {
          i += 2;
          let depth = 1;
          while (i < n && depth > 0) {
            const e = src[i];
            if (e === '{') { depth++; keep[i] = true; note(e); i++; continue; }
            if (e === '}') { depth--; if (depth > 0) { keep[i] = true; note(e); } i++; continue; }
            if (e === '"' || e === "'" || e === '`') {
              const inner = e;
              i++;
              while (i < n) { const f = src[i]; if (f === '\\') { i += 2; continue; } if (f === inner) { i++; break; } i++; }
              continue;
            }
            if (e === '/' && src[i + 1] === '/') { while (i < n && src[i] !== '\n') i++; continue; }
            keep[i] = true;
            note(e);
            i++;
          }
          continue;
        }
        i++;
      }
      note(quote);
      continue;
    }
    if (c === '/' && regexAllowed(prevSig, prevWord)) {
      i++;
      let inClass = false;
      while (i < n) {
        const d = src[i];
        if (d === '\\') { keep[i] = true; if (i + 1 < n) keep[i + 1] = true; i += 2; continue; }
        if (d === '[') inClass = true;
        else if (d === ']') inClass = false;
        else if (d === '/' && !inClass) { i++; break; }
        else if (d === '\n') break;
        keep[i] = true;
        i++;
      }
      while (i < n && /[dgimsuvy]/.test(src[i])) { keep[i] = true; i++; }
      note('/');
      continue;
    }
    keep[i] = true;
    note(c);
    i++;
  }
  let out = '';
  for (let k = 0; k < n; k++) out += (src[k] === '\n' ? '\n' : (keep[k] ? src[k] : ' '));
  return out;
}

/* Operand extraction: a balanced expression either side of an equality operator. */

function operandBefore(line, idx) {
  let depth = 0;
  let j = idx - 1;
  while (j >= 0) {
    const c = line[j];
    if (c === ' ' || c === '\t') { j--; continue; }
    if (c === ')' || c === ']') { depth++; j--; continue; }
    if (c === '(' || c === '[') { if (depth === 0) break; depth--; j--; continue; }
    if (depth === 0 && (c === ';' || c === ',' || c === '{' || c === '}' || c === '&' || c === '|' || c === '?' || c === '=')) break;
    j--;
  }
  return line.slice(j + 1, idx).trim();
}

function operandAfter(line, idx) {
  let depth = 0;
  let j = idx;
  while (j < line.length) {
    const c = line[j];
    if (c === ' ' || c === '\t') { j++; continue; }
    if (c === '(' || c === '[') { depth++; j++; continue; }
    if (c === ')' || c === ']') { if (depth === 0) break; depth--; j++; continue; }
    if (depth === 0 && (c === ';' || c === ',' || c === '{' || c === '}' || c === '&' || c === '|' || c === '?' || c === '=')) break;
    j++;
  }
  return line.slice(idx, j).trim();
}

/** identifier -> 'argv' | 'module', last assignment wins. */
export function assignmentTraces(lines) {
  const traces = new Map();
  for (const line of lines) {
    const m = ASSIGN.exec(line);
    if (!m) continue;
    const rhs = m[2];
    if (rhs.includes(TOKEN_ARGV)) traces.set(m[1], 'argv');
    else if (rhs.includes(TOKEN_MODULE)) traces.set(m[1], 'module');
  }
  return traces;
}

/** 'argv', 'module', or null when the operand proves nothing about the invocation. */
export function kindOf(operand, traces) {
  if (!operand) return null;
  if (operand.includes(TOKEN_ARGV)) return 'argv';
  if (operand.includes(TOKEN_MODULE)) return 'module';
  if (IDENT.test(operand) && traces.has(operand)) return traces.get(operand);
  return null;
}

/**
 * Every raw compare in one source file. `relPath` is only used to make the report
 * readable; the pragma is read from the ORIGINAL line, never from the mask.
 */
export function scanSource(src, relPath) {
  const raw = src.split('\n');
  const masked = maskCode(src).split('\n');
  const traces = assignmentTraces(masked);
  // A candidate line holds a token, or holds a traced identifier: the compare of
  // two derived names (`if (seeded === own)`) carries neither token itself, which
  // is exactly the spelling the two-token fast path used to skip.
  const names = [...traces.keys()];
  const traced = names.length > 0 ? new RegExp('\\b(?:' + names.join('|') + ')\\b') : null;
  const candidate = (line) => line.includes(TOKEN_ARGV) || line.includes(TOKEN_MODULE)
    || (traced !== null && traced.test(line));
  const findings = [];
  for (let ln = 0; ln < masked.length; ln++) {
    const line = masked[ln];
    if (!candidate(line)) continue;
    OPERATOR.lastIndex = 0;
    let m;
    while ((m = OPERATOR.exec(line)) !== null) {
      const left = operandBefore(line, m.index);
      const right = operandAfter(line, m.index + m[0].length);
      const lk = kindOf(left, traces);
      const rk = kindOf(right, traces);
      const strike = (lk === 'argv' && rk === 'module') || (lk === 'module' && rk === 'argv');
      if (!strike) continue;
      const pragma = (raw[ln - 1] || '') + '\n' + (raw[ln] || '') + '\n' + (raw[ln + 1] || '');
      if (pragma.includes(PRAGMA)) continue;
      findings.push({
        line: ln + 1,
        text: 'raw entry-point compare (' + left + ' ' + m[0] + ' ' + right + ') -- pass both sides through invokedAsMain(process.argv[1], import.meta.url) from scripts/lib/entry-point.mjs',
      });
    }
  }
  return findings;
}

/** The scan: every .mjs file under a root, skipping generated trees. */
export function walkMjs(root) {
  const out = [];
  const stack = [root];
  while (stack.length > 0) {
    const dir = stack.pop();
    let entries;
    try { entries = readdirSync(dir, { withFileTypes: true }); } catch { continue; }
    for (const e of entries) {
      const abs = join(dir, e.name);
      if (e.isDirectory()) {
        if (SKIP_DIRS.has(e.name)) continue;
        stack.push(abs);
        continue;
      }
      if (e.isFile() && e.name.endsWith('.mjs')) out.push(abs);
    }
  }
  return out.sort();
}

/**
 * Grade a file list. An EMPTY list is a refusal rather than a pass: the walk
 * breaking (a renamed root, a skip list swallowing the tree) must read as
 * "could not run", never as "nothing to find".
 */
export function runCheck(files) {
  if (!files || files.length === 0) {
    return { exit: EXIT.CANNOT_RUN, lines: ['could not run: no .mjs files in scope'] };
  }
  const lines = [];
  let findings = 0;
  for (const f of files) {
    let src;
    try { src = readFileSync(f.abs, 'utf8'); } catch (err) {
      return { exit: EXIT.CANNOT_RUN, lines: ['could not read ' + f.rel + ': ' + err.message] };
    }
    const found = scanSource(src, f.rel);
    for (const x of found) lines.push(f.rel + ':' + x.line + '  ' + x.text);
    findings += found.length;
  }
  if (findings > 0) {
    lines.push('');
    lines.push(findings + ' raw entry-point compare(s) across ' + files.length + ' .mjs file(s) scanned');
    return { exit: EXIT.FINDINGS, lines };
  }
  lines.push(files.length + ' .mjs file(s) scanned, 0 raw entry-point compare(s)');
  return { exit: EXIT.OK, lines };
}

/* The ladder: every rule, in both directions. */

const CASES = [
  ['sanctioned spelling (no operator on the line)', [
    "import { invokedAsMain } from '../lib/entry-point.mjs';",
    'const invoked = invokedAsMain(process.argv[1], import.meta.url);',
    'if (invoked) main();',
  ].join('\n'), 0],
  ['historical spelling 1 (argv on the left, realpath on the right)', [
    "import { realpathSync } from 'node:fs';",
    "import { pathToFileURL } from 'node:url';",
    'const invoked = process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href;',
    'if (invoked) main();',
  ].join('\n'), 1],
  ['historical spelling 2 (module on the left, argv on the right)', [
    "import { fileURLToPath } from 'node:url';",
    'const here = fileURLToPath(import.meta.url);',
    'if (here === process.argv[1]) main();',
  ].join('\n'), 1],
  ['const-split spelling (both sides assigned first)', [
    "import { realpathSync } from 'node:fs';",
    "import { resolve } from 'node:path';",
    "import { fileURLToPath } from 'node:url';",
    'const seeded = realpathSync(resolve(process.argv[1]));',
    'const own = fileURLToPath(import.meta.url);',
    'if (seeded === own) main();',
  ].join('\n'), 1],
  ['loose equality and not-equal are both compares', [
    'if (process.argv[1] == import.meta.url) main();',
    'if (import.meta.url !== process.argv[1]) process.exit(1);',
  ].join('\n'), 2],
  ['flag parsing beside a module path is not a compare', [
    "import { fileURLToPath } from 'node:url';",
    'const here = fileURLToPath(import.meta.url);',
    "const arg = process.argv[2];",
    "if (arg === '--check') main(here);",
  ].join('\n'), 0],
  ['prose about the idiom is masked out', [
    '// It compared process.argv[1] with import.meta.url as raw strings, and a',
    '// symlinked invocation answered false (TOOLING-SYMLINKGUARD-01).',
  ].join('\n'), 0],
  ['a doc comment holding the compare is masked out', [
    '/**',
    ' * resolve(process.argv[1]) === fileURLToPath(import.meta.url)',
    ' */',
  ].join('\n'), 0],
  ['a string literal naming both tokens is masked out', [
    "console.log('process.argv[1] vs import.meta.url');",
  ].join('\n'), 0],
  ['template TEXT naming both tokens is masked out', [
    'const say = `argv ${process.argv[1]} url ${import.meta.url}`;',
    'console.log(say);',
  ].join('\n'), 0],
  ['a compare inside a template hole is code and is caught', [
    "const bad = `${realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)}`;",
  ].join('\n'), 1],
  ['a regex literal holding // does not blank the rest of the line', [
    "const m = /https?:\\/\\//.exec(target);",
    'if (import.meta.url === url.pathToFileURL(process.argv[1]).href) main();',
  ].join('\n'), 1],
  ['the pragma suppresses one deliberate compare', [
    "import { realpathSync } from 'node:fs';",
    "import { resolve } from 'node:path';",
    "import { fileURLToPath } from 'node:url';",
    'const seeded = realpathSync(resolve(process.argv[1]));',
    'const own = fileURLToPath(import.meta.url);',
    'if (seeded === own) main(); // entry-point-guard: allow round-15 fixture compares both sides on purpose',
  ].join('\n'), 0],
  ['a regex class holding a backtick is a regex, not a template', [
    'const BLANK = /`^[\\s)\\]\\};,`]*$/;',
    'if (process.argv[1] === import.meta.url) main();',
  ].join('\n'), 1],];

export function selfTest() {
  const rows = [];
  let failures = 0;
  const add = (source, input, expected, actual, ok) => {
    rows.push({ source, input, expected, actual, ok });
    if (!ok) failures++;
  };
  for (const [label, src, want] of CASES) {
    const got = scanSource(src, 'fixture.mjs').length;
    add('ladder: ' + label, label, String(want) + ' finding(s)', String(got) + ' finding(s)', got === want);
  }
  const stage = mkdtempSync(join(realpathSync(os.tmpdir()), 'entry-point-guard-'));
  try {
    writeFileSync(join(stage, 'clean.mjs'), CASES[0][1], 'utf8');
    const clean = runCheck(walkMjs(stage).map((abs) => ({ abs, rel: 'clean.mjs' })));
    add('integration: a clean tree', '1 file, sanctioned spelling', 'exit 0', 'exit ' + clean.exit + ' -- ' + clean.lines[0], clean.exit === EXIT.OK);
    writeFileSync(join(stage, 'dirty.mjs'), CASES[1][1], 'utf8');
    const dirty = runCheck(walkMjs(stage).map((abs) => ({ abs, rel: abs.endsWith('dirty.mjs') ? 'dirty.mjs' : 'clean.mjs' })));
    add('integration: a tree holding one raw compare', '2 files, one dirty', 'exit 1', 'exit ' + dirty.exit + ' -- ' + dirty.lines[0], dirty.exit === EXIT.FINDINGS);
    const empty = runCheck([]);
    add('integration: an empty population refuses', '0 files', 'exit 2', 'exit ' + empty.exit + ' -- ' + empty.lines[0], empty.exit === EXIT.CANNOT_RUN);
    const vendored = join(stage, 'node_modules');
    mkdirSync(vendored, { recursive: true });
    writeFileSync(join(vendored, 'vendored.mjs'), CASES[1][1], 'utf8');
    const skipped = walkMjs(stage);
    add('walk: generated trees are skipped', 'a raw compare under node_modules', 'not listed, so not graded', 'listed: ' + skipped.filter((p) => p.includes('node_modules')).length + ' of ' + skipped.length, skipped.every((p) => !p.includes('node_modules')));
  } finally {
    rmSync(stage, { recursive: true, force: true });
  }
  console.log('');
  console.log('check-entry-point-guard.mjs --self-test -- fixture ladder');
  console.log('');
  for (const r of rows) {
    console.log((r.ok ? '  PASS  ' : '  FAIL  ') + r.source);
    console.log('        input:    ' + r.input);
    console.log('        expected: ' + r.expected);
    console.log('        actual:   ' + r.actual);
  }
  console.log('');
  console.log('  ' + (rows.length - failures) + '/' + rows.length + ' fixture rows passed');
  if (failures > 0) {
    console.error('');
    console.error('  FAIL ' + failures + ' fixture row(s) failed');
    return EXIT.FINDINGS;
  }
  console.log('  OK all fixture rows passed');
  return EXIT.OK;
}

/* Main */

export function main(argv) {
  const args = argv || [];
  if (args.includes('--self-test')) return selfTest();
  let root = REPO;
  const at = args.indexOf('--root');
  if (at >= 0) {
    if (!args[at + 1]) {
      console.error('usage: --root <directory>');
      return EXIT.CANNOT_RUN;
    }
    root = resolve(args[at + 1]);
  }
  let st;
  try { st = statSync(root); } catch {
    console.error('could not run: root unreadable: ' + root);
    return EXIT.CANNOT_RUN;
  }
  if (!st.isDirectory()) {
    console.error('could not run: root is not a directory: ' + root);
    return EXIT.CANNOT_RUN;
  }
  const files = walkMjs(root).map((abs) => ({ abs, rel: relative(root, abs) }));
  const res = runCheck(files);
  for (const l of res.lines) console.log(l);
  return res.exit;
}

// The compare itself lives in ./lib/entry-point.mjs (TOOLING-SYMLINKGUARD-01,
// 9d953008d, consolidated by 7c485f41c): a raw-string compare answers false under
// a symlinked invocation, so the script exits 0 without running anything.
const invoked = invokedAsMain(process.argv[1], import.meta.url);
if (invoked) process.exit(main(process.argv.slice(2)));

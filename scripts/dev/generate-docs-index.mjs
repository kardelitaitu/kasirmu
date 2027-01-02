#!/usr/bin/env node
// Generate docs/index.json — the machine-readable retrieval index over the
// documentation tree. Agents search this before grepping 1,000+ markdown files.
//
// Deterministic: sorted paths, stable key order, no timestamps. `--check`
// exits 1 when the committed index differs from a fresh generation, so CI
// can gate drift the same way generate-records-index.mjs does.
// Strict argv: no argument writes, exactly `--check` checks, anything else
// is refused (exit 2) without writing -- a typo'd flag used to fall
// through to write mode and silently regenerate the index. Pinned by
// scripts/__tests__/generate-docs-index.test.mjs.
import { readFileSync, writeFileSync, readdirSync, statSync, existsSync } from 'node:fs';
import { join, relative, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// KASIRMU_DOCS_ROOT points the generator at a throwaway tree so
// scripts/__tests__/generate-docs-index.test.mjs drives the live code
// (same precedent as KASIRMU_RECORDS_ROOT in generate-records-index.mjs).
const root = process.env.KASIRMU_DOCS_ROOT
  ? resolve(process.env.KASIRMU_DOCS_ROOT)
  : join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const docsDir = join(root, 'docs');
const outPath = join(docsDir, 'index.json');

const args = process.argv.slice(2);
if (args.length > 1 || (args.length === 1 && args[0] !== '--check')) {
  console.error(`error: unknown argument(s): ${args.join(' ')}; expected --check, ` +
    'or no argument to regenerate docs/index.json');
  process.exit(2);
}

const CLAIM_DIRS = new Set(['architecture', 'guides', 'operations', 'security', 'legal', 'decisions']);
const GENERATED = new Set(['docs/records/README.md', 'docs/architecture/codebase-map.md', 'docs/index.json']);

function classify(rel) {
  if (GENERATED.has(rel) || rel.startsWith('docs/src/')) return 'generated';
  const parts = rel.split('/');
  const top = parts[1];
  if (CLAIM_DIRS.has(top) || rel === 'docs/README.md') return 'claims';
  if (top === 'plans' || top === 'specs') return 'in-flight';
  if (top === 'records' || top === 'archived') return 'records';
  return 'claims';
}

function walk(dir) {
  const out = [];
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) out.push(...walk(p));
    else if (name.endsWith('.md')) out.push(p);
  }
  return out;
}

// `audited` means last audit date, derived only from explicit stamp
// evidence — never from a date that merely sits near the word "audit".
// The previous regex parsed the pointer filename
// (audits/decisions-2026-01-15-... -> audited: 2026-01-15, the ADR's own
// date) for 79 of 127 claim docs. Sources, in order: the stamp-history
// pointer target's newest `Audit stamp:` date; an in-file `Audit stamp:`
// date; the `last audited DD-MM-YY` footer. Absent evidence, absent field.
function auditedDate(text) {
  const head = text.split('\n').slice(0, 12).join('\n');
  const pointer = head.match(/<!-- Audited — full stamp history: (\S+) -->/);
  if (pointer) {
    const target = join(root, pointer[1]);
    if (existsSync(target)) {
      const dates = [...readFileSync(target, 'utf8').matchAll(/Audit stamp:\s*(20\d\d-\d\d-\d\d)/g)]
        .map((m) => m[1]).sort();
      if (dates.length) return dates[dates.length - 1];
    }
    return null;
  }
  const stamps = [...text.matchAll(/Audit stamp:\s*(20\d\d-\d\d-\d\d)/g)]
    .map((m) => m[1]).sort();
  if (stamps.length) return stamps[stamps.length - 1];
  const footers = [...text.matchAll(/last audited (\d\d)-(\d\d)-(\d\d)/gi)];
  if (footers.length) {
    const [, dd, mm, yy] = footers[footers.length - 1];
    return `20${yy}-${mm}-${dd}`;
  }
  return null;
}

// Body keywords (2026-12-25, Doc Auditor item 5): retrieval failed on
// body-only terms (dynamic QRIS, coverage floors, bluetooth pairing) that
// no heading carries. Measured on the audit lookups: TF-IDF penalizes
// exactly the mid-frequency domain terms agents search, and naive TF
// wastes ~69% of slots on terms already in path/title/headings. So:
// body-only NOVEL terms, plain TF, tf>=2, light stemming, alpha-sorted
// space-joined string (score reshuffles with an unchanged set diff to
// zero; array form costs ~2x bytes). Pure per-doc function -- no corpus
// df, so one doc's edit never churns another doc's entry. K by class:
// claims carry the retrieval value, records are mass.
const KEYWORD_K = { claims: 32, 'in-flight': 16, records: 8, generated: 0 };
// Length-scaled claims K (2026-12-25 retrieval round 3, measured): flat
// K=32 starves long claims docs (agent-gates 3,580 lines: coverage rank
// 62, floor rank 118, cutoff tf43). Scaling by length is monotonic
// (nothing displaced), +7.2KB (+0.8%) index, gains the canonical
// coverage-floors doc. Dynamic QRIS / bluetooth pairing have no bounded
// index-side fix measured (tf1-6; mates/IDF/boosts flood or displace).
function keywordK(cls, lineCount) {
  if (cls !== 'claims') return KEYWORD_K[cls] ?? 0;
  if (lineCount > 1500) return 128;
  if (lineCount > 500) return 64;
  return 32;
}
const STOPWORDS = new Set(('the and for with that this from are was were has have had not but all can will would should could ' +
  'into than then them they their there these those when where which while about after before between through during ' +
  'each other more most only also just like over under such same own too very once here what whom whose being been ' +
  'does did doing done get gets got make made take see use used using way ways per via etc one two first second ' +
  'new now out off our you your its it is as at by on in of to a an or if so no yes').split(' '));

function stem(w) {
  if (w.endsWith('ies') && w.length > 4) return w.slice(0, -3) + 'y';
  if (w.endsWith('es') && w.length > 4) return w.slice(0, -2);
  if (w.endsWith('s') && !w.endsWith('ss') && w.length > 3) return w.slice(0, -1);
  return w;
}

const MUST_INDEX = ['pause', 'resume', 'specta', 'envelope', 'quota', 'sideload', 'refund', 'bindings', 'dmg'];

// Stems already carried by path/title/headings: body keywords are the
// NOVEL terms only, so these never spend a keyword slot.
function knownStems(rel, title, headings) {
  const known = new Set();
  for (const s of [rel, title, ...headings]) {
    for (const w of s.toLowerCase().match(/[a-z][a-z0-9]*/g) ?? []) known.add(stem(w));
  }
  return known;
}

// Strip frontmatter, fenced code, HTML comments, URLs, link targets.
function stripBodyForKeywords(text) {
  let body = text.replace(/^---\n[\s\S]*?\n---\n/, '');
  body = body.replace(/```[\s\S]*?```/g, ' ');
  body = body.replace(/<!--[\s\S]*?-->/g, ' ');
  body = body.replace(/https?:\/\/\S+/g, ' ');
  body = body.replace(/\]\([^)]*\)/g, ']');
  return body;
}

// Short words and stopwords never count; digit-bearing tokens are
// hashes/ids, except v2-style version tokens, which are searchable.
function isCountableKeywordWord(w) {
  if ((w.length < 3 && !/^v\d+$/.test(w)) || STOPWORDS.has(w)) return false;
  if (/\d/.test(w) && !/^v\d+$/.test(w)) return false;
  return true;
}

// Count novel body stems: stem -> {n, forms: Map surface->n}.
function countBodyStems(body, known) {
  const counts = new Map();
  for (const w of body.toLowerCase().match(/[a-z][a-z0-9]*/g) ?? []) {
    if (!isCountableKeywordWord(w)) continue;
    const s = stem(w);
    if (known.has(s)) continue;
    let e = counts.get(s);
    if (!e) { e = { n: 0, forms: new Map() }; counts.set(s, e); }
    e.n += 1;
    e.forms.set(w, (e.forms.get(w) ?? 0) + 1);
  }
  return counts;
}

// Top-k stems by tf (tf>=2), each rendered as its most frequent
// surface form.
function rankedKeywordForms(counts, k) {
  return [...counts.entries()]
    .filter(([, e]) => e.n >= 2)
    .sort((a, b) => b[1].n - a[1].n || (a[0] < b[0] ? -1 : 1))
    .slice(0, k)
    .map(([, e]) => [...e.forms.entries()].sort((a, b) => b[1] - a[1] || (a[0] < b[0] ? -1 : 1))[0][0]);
}

// Must-index curated domain terms (2026-12-25 retrieval harvest):
// pause/resume/specta/envelope sat below K or tf>=2 in their canonical
// docs, so synonym mates (jeda/lanjutkan) never seeded -- zero hits in
// every class. Curated terms present in body bypass K/tf (beyond K, no
// displacement), which also seeds their synonym groups. Version tokens
// likewise always ride along.
function appendCuratedKeywords(ranked, counts) {
  for (const term of MUST_INDEX) {
    // Exact surface form only: stem matching seeded 'bindings' into every
    // doc containing singular 'binding' (109 hits, 73 false). 2026-12-26.
    if (counts.get(stem(term))?.forms.has(term) && !ranked.includes(term)) ranked.push(term);
  }
  for (const s of counts.keys()) {
    if (/^v\d+$/.test(s) && !ranked.includes(s)) ranked.push(s);
  }
}

function bodyKeywords(rel, text, title, headings, cls) {
  const k = keywordK(cls, text.split('\n').length);
  if (!k) return null;
  const counts = countBodyStems(stripBodyForKeywords(text), knownStems(rel, title, headings));
  const ranked = rankedKeywordForms(counts, k);
  appendCuratedKeywords(ranked, counts);
  ranked.sort();
  return ranked.length ? ranked.join(' ') : null;
}

// Curated synonym mates (2026-12-25 retrieval round 2): variant and
// Indonesian queries failed almost completely (1/10 probes) because
// retur/loyalitas/cadangan have zero corpus presence -- query-side
// only, so only expansion fixes them. Baked into keywords (beyond K,
// no displacement) when any mate is in the doc haystack: +9.7KB,
// probes 1/10 -> 8/10 top-1, core English lookups unchanged. Pure
// per-doc, like bodyKeywords. Keep groups small and domain-true.
const SYNONYM_GROUPS = [
  ['license', 'licence', 'lisensi'], ['refund', 'retur'],
  ['cashier', 'kasir', 'pos'], ['receipt', 'struk'],
  ['stock', 'stok', 'inventory', 'opname'], ['warehouse', 'gudang'],
  ['payment', 'pembayaran'], ['sale', 'penjualan'],
  ['discount', 'diskon'], ['tax', 'pajak'], ['backup', 'cadangan'],
  ['subscription', 'langganan'], ['store', 'toko'], ['user', 'pengguna'],
  ['loyalty', 'loyalitas'], ['revocation', 'pencabutan'],
  ['void', 'cancel'], ['branch', 'cabang', 'outlet'], ['staff', 'karyawan'],
  ['price', 'harga'], ['printer', 'printing'], ['sideload', 'sideloading'],
  // Round 4 (2026-12-25): zero-hit Indonesian domain terms harvested
  // from real-query testing (jeda/kuota/sinkronisasi etc. returned
  // nothing while English twins succeeded).
  ['pause', 'jeda'], ['resume', 'lanjutkan'], ['sync', 'sinkronisasi'],
  ['location', 'lokasi'], ['quota', 'kuota'], ['dynamic', 'dinamis'],
  ['category', 'kategori'], ['product', 'produk'], ['customer', 'pelanggan'],
  ['envelope', 'amplop'],
];

function synonymTerms(rel, title, headings, keywords, cls) {
  if (cls === 'generated') return [];
  const hay = new Set();
  for (const s of [rel, title, ...headings, keywords ?? '']) {
    for (const w of s.toLowerCase().match(/[a-z][a-z0-9]*/g) ?? []) hay.add(stem(w));
  }
  const out = [];
  for (const group of SYNONYM_GROUPS) {
    if (!group.some((mate) => hay.has(stem(mate)))) continue;
    for (const mate of group) if (!hay.has(stem(mate))) out.push(mate);
  }
  return out;
}

function parseDoc(rel, text) {
  const lines = text.split('\n');
  const headings = [];
  let title = null;
  let inFence = false;
  for (const line of lines) {
    if (line.startsWith('```')) inFence = !inFence;
    if (inFence) continue;
    const m = line.match(/^(#{1,4})\s+(.+?)\s*$/);
    // H3 sub-sections indexed for claims only (2026-12-25 retrieval
    // round 2; H4 claims round 3: sampled H4 source-in-hits 12/60 -> 60/60,
    // +11.4KB): sampled claims H3 phrases went 9/60 -> 60/60 in-set for
    // +57KB; records/in-flight H3 is +233KB of journal/register mass
    // that buys nothing for claims-first lookup.
    if (m && !((m[1] === '###' || m[1] === '####') && classify(rel) !== 'claims')) {
      const heading = m[2].replace(/[`*_]/g, '').trim();
      if (m[1] === '#') {
        if (!title) title = heading;
      }
      // No heading cap: the old 24-heading limit dropped 1,659 H2s
      // (journal, findings register, agent-gates), making exactly the
      // register entries an agent searches for unfindable in the index.
      headings.push(heading);
    }
  }
  if (!title) title = rel.split('/').pop().replace(/\.md$/, '').replace(/[-_]/g, ' ');
  const entry = {
    path: rel,
    class: classify(rel),
    title,
    lines: lines.length,
    headings,
  };
  const body = bodyKeywords(rel, text, title, headings, entry.class);
  const mates = synonymTerms(rel, title, headings, body, entry.class);
  const keywords = [...(body ? body.split(' ') : []), ...mates].sort().join(' ') || null;
  if (keywords) entry.keywords = keywords;
  const audited = auditedDate(text);
  if (audited) entry.audited = audited;
  // Lifecycle token is a filename PREFIX, anchored to the basename: the
  // unanchored match read `floor-plan-drag` as token `plan` and stripped
  // the done-ness from every `done-plan-*` file.
  const token = rel.split('/').pop().match(/^(done-todo|done-plan|done|todo|plan|prd)-/);
  if (token) entry.token = token[1];
  return entry;
}

const docs = walk(docsDir)
  .map((p) => relative(root, p).split('\\').join('/'))
  .sort()
  .map((rel) => parseDoc(rel, readFileSync(join(root, rel), 'utf8')));

const index = {
  _generated_by: 'scripts/dev/generate-docs-index.mjs',
  _note: 'GENERATED — never hand-edit. Regenerate: node scripts/dev/generate-docs-index.mjs',
  count: docs.length,
  docs,
};
const rendered = JSON.stringify(index, null, 1) + '\n';

if (args[0] === '--check') {
  let current = '';
  try { current = readFileSync(outPath, 'utf8'); } catch { /* missing */ }
  if (current !== rendered) {
    console.error('docs/index.json is stale — run: node scripts/dev/generate-docs-index.mjs');
    process.exit(1);
  }
  console.log(`docs/index.json current (${docs.length} docs)`);
} else {
  writeFileSync(outPath, rendered);
  console.log(`wrote docs/index.json (${docs.length} docs)`);
}

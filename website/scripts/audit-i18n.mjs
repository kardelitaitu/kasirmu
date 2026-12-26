// i18n audit (build gate): check every t() key referenced in source exists
// in both en.json and id.json, and both dicts have identical key sets.
// Missing keys or en/id parity drift EXIT 1 (fails `npm run prebuild`).
// Unused keys are reported for information only — dynamic keys built from
// template literals (e.g. `docs.categories.${group.category}`) are validated
// by prefix (the static part must resolve to a section in both dicts).
//
// Claim-guard foundation (2026-12-25 audit, Batch 1): flatKeys treats arrays
// as leaves, so three drift classes were invisible — array-length divergence
// between locales, numeric tokens disagreeing between locales for the same
// key, and banned absolute-claim phrases outside the dictionaries (guides,
// docs content, .astro copy). The dictionary phrase check stays owned by
// pricing-content-invariants.test.ts; this scan complements it and does not
// read en.json/id.json. Allowlists record intentional divergences with the
// exact lengths/tokens/counts measured, so further drift fails loudly
// instead of hiding behind the exemption.
// Run: node scripts/audit-i18n.mjs   Self-test: node scripts/audit-i18n-self-test.mjs
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, extname, relative } from 'node:path';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

const websiteRoot = join(import.meta.dirname, '..');
const root = join(websiteRoot, 'src');

// --- Allowlists: intentional divergences, recorded exactly -----------------

// Empty since the support FAQ reached 10/10 parity (2026-12-25): the old
// en=9/id=10 entry would have masked a future regression back to that shape.
export const ARRAY_LENGTH_ALLOWLIST = [];

// EN ordinal "3rd-Party (3PL)" carries the digit twice; ID "Pihak Ketiga
// (3PL)" spells the ordinal out. Tokens recorded exactly so a price/count
// change on this key still fails.
export const NUMERIC_ALLOWLIST = [
  {
    key: 'vertical.warehouse.features[2].title',
    en: ['3', '3'],
    id: ['3'],
    reason: 'EN ordinal digit vs ID spelled-out "Pihak Ketiga"',
  },
];

// The one banned-phrase hit in the wider corpus describes generic cloud-POS
// architecture (the competitor model the guide argues against), not a
// kasir.mu claim. Count recorded so a second use fails.
export const CLAIM_ALLOWLIST = [
  {
    path: 'src/content/guides/id/aplikasi-kasir-tanpa-internet.md',
    phrase: 'sinkronisasi instan',
    count: 1,
    reason: 'describes the generic cloud-POS model, not kasir.mu sync',
  },
];

// Absolute-claim classes Batch 1 fixed in the dictionaries, banned in the
// wider copy surface too. The invariants test owns the dictionary list
// ('never lose a sale', 'instant sync', ...); this is its complement.
export const BANNED_CLAIM_PHRASES = [
  'never lost',
  'never lose',
  'tidak pernah hilang',
  'tidak akan hilang',
  'cloud backup',
  'cadangan cloud',
  'backup cloud',
  'pencadangan cloud',
  'instant sync',
  'sinkronisasi instan',
];

// Free-plan cloud-sync phrasing, either order, within one sentence. Paid-plan
// sync copy ("cloud sync from Plus up", "syncs to the cloud when online")
// has no free/gratis in the sentence and passes.
const FREE_SYNC_RE =
  /(free plan|free tier|paket gratis|plan gratis|gratis)[^.!?\n]{0,60}(syncs? to the cloud|cloud sync|tersinkron ke cloud|sinkronisasi cloud)|(syncs? to the cloud|cloud sync|tersinkron ke cloud|sinkronisasi cloud)[^.!?\n]{0,60}(free plan|free tier|paket gratis|gratis)/gi;

// --- Pure checks (exported for the self-test) -------------------------------

function isPlainObject(v) {
  return v !== null && typeof v === 'object' && !Array.isArray(v);
}

/** Array-length parity between the two dictionaries, aligned by key path. */
export function arrayLengthProblems(en, id, allowlist = ARRAY_LENGTH_ALLOWLIST) {
  const problems = [];
  const walk = (a, b, path) => {
    if (Array.isArray(a) && Array.isArray(b)) {
      if (a.length !== b.length) {
        const allowed = allowlist.some(
          (e) => e.key === path && e.en === a.length && e.id === b.length,
        );
        if (!allowed) {
          problems.push(`ARRAY LENGTH: ${path} en=${a.length} id=${b.length}`);
        }
      }
      for (let i = 0; i < Math.min(a.length, b.length); i++) walk(a[i], b[i], `${path}[${i}]`);
    } else if (isPlainObject(a) && isPlainObject(b)) {
      for (const k of Object.keys(a)) {
        if (k in b) walk(a[k], b[k], path ? `${path}.${k}` : k);
      }
    }
  };
  walk(en, id, '');
  return problems;
}

/** Value category for shape parity; null is its own shape, not object. */
function shapeOf(v) {
  if (v === null) return 'null';
  if (Array.isArray(v)) return 'array';
  return typeof v;
}

/**
 * Type-shape parity at every aligned path. Flat-key parity cannot see
 * en a="x" vs id a=123/true/null, nor array elements changing from
 * objects to strings at the same length — both render wrong (or crash
 * a .map over objects) while keys and lengths agree.
 */
export function typeShapeProblems(en, id) {
  const problems = [];
  const walk = (a, b, path) => {
    const [sa, sb] = [shapeOf(a), shapeOf(b)];
    if (sa !== sb) {
      problems.push(`TYPE SHAPE: ${path || '(root)'} en=${sa} id=${sb}`);
      return;
    }
    if (Array.isArray(a)) {
      for (let i = 0; i < Math.min(a.length, b.length); i++) walk(a[i], b[i], `${path}[${i}]`);
    } else if (isPlainObject(a)) {
      // Key-set parity too: flat-key parity treats arrays as leaves, so
      // en [{q,r}] vs id [{q,s}] agreed on keys, lengths and shapes while
      // one locale rendered undefined for the renamed field.
      for (const k of Object.keys(a)) {
        const child = path ? `${path}.${k}` : k;
        if (k in b) walk(a[k], b[k], child);
        else problems.push(`TYPE SHAPE: ${child} en-only`);
      }
      for (const k of Object.keys(b)) {
        if (!(k in a)) problems.push(`TYPE SHAPE: ${path ? `${path}.${k}` : k} id-only`);
      }
    }
  };
  walk(en, id, '');
  return problems;
}

/**
 * Numeric tokens in a string, normalised across locale formatting:
 * thousands groups (separator + exactly 3 digits, repeated) lose their
 * separators (Rp3.990.000 == 3,990,000), a decimal comma becomes a point
 * (4,99 == 4.99), and anything else (versions like 0.0.43) compares as
 * written. Measured corpus 2026-12-25: separator-bearing leaves are only
 * version/OS strings, identical in both locales.
 */
export function numericTokens(text) {
  return [...String(text).matchAll(/\d+(?:[.,]\d+)*/g)].map(([tok]) => {
    const parts = tok.split(/[.,]/);
    if (parts.length > 1 && parts.slice(1).every((p) => p.length === 3)) {
      return parts.join('').replace(/^0+(?=\d)/, '');
    }
    if (parts.length === 2) return `${parts[0].replace(/^0+(?=\d)/, '')}.${parts[1]}`;
    return tok.replace(/^0+(?=\d)/, '');
  });
}

/** Numeric-token parity per key path (array elements aligned by index). */
export function numericParityProblems(en, id, allowlist = NUMERIC_ALLOWLIST) {
  const problems = [];
  const walk = (a, b, path) => {
    if (typeof a === 'string' && typeof b === 'string') {
      const enTokens = numericTokens(a);
      const idTokens = numericTokens(b);
      if (JSON.stringify(enTokens) !== JSON.stringify(idTokens)) {
        const allowed = allowlist.some(
          (e) =>
            e.key === path &&
            JSON.stringify(e.en) === JSON.stringify(enTokens) &&
            JSON.stringify(e.id) === JSON.stringify(idTokens),
        );
        if (!allowed) {
          problems.push(
            `NUMERIC PARITY: ${path}: en [${enTokens.join(', ')}] vs id [${idTokens.join(', ')}]`,
          );
        }
      }
    } else if (Array.isArray(a) && Array.isArray(b)) {
      for (let i = 0; i < Math.min(a.length, b.length); i++) walk(a[i], b[i], `${path}[${i}]`);
    } else if (isPlainObject(a) && isPlainObject(b)) {
      for (const k of Object.keys(a)) {
        if (k in b) walk(a[k], b[k], path ? `${path}.${k}` : k);
      }
    }
  };
  walk(en, id, '');
  return problems;
}

/**
 * Banned absolute-claim scan over rendered copy files ([{path, text}]).
 * HTML/Astro comments are stripped first: audit stamps quote the claims
 * they removed and are not rendered copy.
 */
export function claimProblems(files, allowlist = CLAIM_ALLOWLIST) {
  const problems = [];
  for (const { path, text } of files) {
    const rendered = text.replace(/<!--[\s\S]*?-->/g, '').replace(/\{\/\*[\s\S]*?\*\/\}/g, '');
    const lower = rendered.toLowerCase();
    for (const phrase of BANNED_CLAIM_PHRASES) {
      const count = lower.split(phrase).length - 1;
      if (count === 0) continue;
      const entry = allowlist.find((e) => e.path === path && e.phrase === phrase);
      if (entry && entry.count === count) continue;
      problems.push(
        entry
          ? `CLAIM: ${path} contains banned phrase "${phrase}" x${count}, allowlist recorded x${entry.count} (${entry.reason})`
          : `CLAIM: ${path} contains banned phrase "${phrase}" x${count}`,
      );
    }
    for (const m of rendered.matchAll(FREE_SYNC_RE)) {
      problems.push(`CLAIM: ${path} free-plan cloud-sync phrasing: "${m[0].trim()}"`);
    }
  }
  return problems;
}

/** Every dictionary key a source file references, however it is spelled:
 * t(locale,'k'), t('en','k'), t(labels,'k') (island label maps — 332 call
 * sites the locale-only patterns never saw, so their keys counted as
 * unused and a missing one passed this gate), ternary literals inside a
 * t(locale, ...) call, and template-literal prefixes. Pure for self-test. */
export function extractReferencedKeys(text) {
  const referenced = new Set();
  const tplPrefixes = new Set();
  for (const m of text.matchAll(/\bt\(\s*(?:locale|labels)\s*,\s*(['"])([^'"]+)\1\s*\)/g)) referenced.add(m[2]);
  for (const m of text.matchAll(/\bt\(\s*(['"])([^'"]+)\1\s*,\s*(['"])([^'"]+)\3\s*\)/g)) referenced.add(m[4]);
  for (const m of text.matchAll(/\bt\(\s*(?:locale|labels)\s*,\s*([^)]*)\)/g)) {
    for (const q of m[1].matchAll(/(['"])([a-zA-Z0-9]+\.[a-zA-Z0-9_.]+)\1/g)) referenced.add(q[2]);
  }
  for (const m of text.matchAll(/\bt\(\s*(?:locale|labels)\s*,\s*`([^`${]+)\$\{/g)) {
    tplPrefixes.add(m[1].replace(/\.$/, ''));
  }
  return { referenced, tplPrefixes };
}

/** dict(locale).a.b.c chains — the FULL chain must resolve, not just the
 * top section (the old check let dict(locale).features.typo pass). */
export function dictChains(text) {
  return [...text.matchAll(/\bdict\(locale\)\.([A-Za-z0-9_.]+)/g)].map((m) =>
    m[1].split('.').filter(Boolean),
  );
}

// --- CLI ---------------------------------------------------------------------

function flatKeys(obj, prefix = '') {
  return Object.entries(obj).flatMap(([k, v]) => {
    const p = prefix ? `${prefix}.${k}` : k;
    return v && typeof v === 'object' && !Array.isArray(v) ? flatKeys(v, p) : [p];
  });
}

// Collect files (excluding node_modules/dist/.astro and test fixtures —
// __tests__ only exercises keys with made-up strings that must not count as
// app references).
function collect(dir, exts) {
  return readdirSync(dir).flatMap((name) => {
    const p = join(dir, name);
    if (name === '__tests__') return [];
    if (statSync(p).isDirectory()) return collect(p, exts);
    return exts.includes(extname(p)) ? [p] : [];
  });
}

// Resolve a dotted chain against a dict; returns the value or undefined.
function resolveChain(obj, parts) {
  return parts.reduce((acc, part) => (acc && typeof acc === 'object' ? acc[part] : undefined), obj);
}

function main() {
  const en = JSON.parse(readFileSync(join(root, 'i18n', 'en.json'), 'utf8'));
  const id = JSON.parse(readFileSync(join(root, 'i18n', 'id.json'), 'utf8'));

  const enKeys = new Set(flatKeys(en));
  const idKeys = new Set(flatKeys(id));

  const src = collect(root, ['.astro', '.ts', '.tsx']);
  const referenced = new Set();
  const tplPrefixes = new Set();
  const problems = [];

  for (const file of src) {
    const got = extractReferencedKeys(readFileSync(file, 'utf8'));
    for (const k of got.referenced) referenced.add(k);
    for (const k of got.tplPrefixes) tplPrefixes.add(k);
  }

  for (const key of [...referenced].sort()) {
    if (!enKeys.has(key)) problems.push(`MISSING in en.json: ${key}`);
    if (!idKeys.has(key)) problems.push(`MISSING in id.json: ${key}`);
  }

  // Template-literal prefixes must resolve in both dicts: either a section
  // (docs.categories.${x}) or a leaf-key stem (account.pauseDuration${m}
  // -> pauseDuration1/2/3). A prefix matching neither is a typo'd key family.
  for (const prefix of [...tplPrefixes].sort()) {
    const parts = prefix.split('.');
    for (const [label, dict, keys] of [['en.json', en, enKeys], ['id.json', id, idKeys]]) {
      const val = resolveChain(dict, parts);
      const isSection = typeof val === 'object' && val !== null;
      const isStem = [...keys].some((k) => k.startsWith(prefix) && k !== prefix);
      if (!isSection && !isStem) {
        problems.push(`TEMPLATE PREFIX missing in ${label}: ${prefix}`);
      }
    }
  }

  // dict(locale).x.y chains must resolve in full in both dicts.
  for (const file of src) {
    const text = readFileSync(file, 'utf8');
    for (const chain of dictChains(text)) {
      for (const [label, dict] of [['en.json', en], ['id.json', id]]) {
        if (resolveChain(dict, chain) === undefined) {
          problems.push(`dict chain missing in ${label}: ${chain.join('.')}`);
        }
      }
    }
  }

  // Parity
  for (const k of enKeys) if (!idKeys.has(k)) problems.push(`PARITY: en-only key: ${k}`);
  for (const k of idKeys) if (!enKeys.has(k)) problems.push(`PARITY: id-only key: ${k}`);

  // Claim-guard foundation: array lengths, numeric tokens, wider claim scan.
  problems.push(...typeShapeProblems(en, id));
  problems.push(...arrayLengthProblems(en, id));
  problems.push(...numericParityProblems(en, id));
  const claimFiles = [
    ...collect(join(root, 'content'), ['.md']),
    ...collect(join(root, 'pages'), ['.astro']),
    ...collect(join(root, 'components'), ['.astro']),
    ...collect(join(root, 'layouts'), ['.astro']),
  ].map((p) => ({ path: relative(websiteRoot, p), text: readFileSync(p, 'utf8') }));
  problems.push(...claimProblems(claimFiles));

  // Unused keys (referenced set)
  const unused = [...enKeys].filter((k) => !referenced.has(k)).sort();

  console.log(`referenced keys: ${referenced.size}`);
  console.log(`en keys: ${enKeys.size}, id keys: ${idKeys.size}`);
  console.log(`claim scan files: ${claimFiles.length}`);
  if (problems.length) {
    console.log('\nPROBLEMS (failing build):');
    for (const p of problems) console.log('  ' + p);
    process.exitCode = 1;
  } else {
    console.log('parity + presence: OK');
  }
  if (unused.length) {
    console.log('\nUNUSED (informational — dynamic keys may be false positives):');
    for (const u of unused) console.log('  ' + u);
  }
}

if (invokedAsMain(process.argv[1], import.meta.url)) main();

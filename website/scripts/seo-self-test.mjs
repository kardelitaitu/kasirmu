/**
 * Self-test half of the SEO gate (`--self-test`), split out of check-seo.mjs.
 * It re-enters only the PURE decisions — the same functions the live arms
 * called, injected here as dependencies, never copies of them. A mutation
 * to any rule therefore changes both the live gate and this verdict, which
 * is the only arrangement in which a green self-test says anything about
 * the gate that just ran.
 */
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative, sep } from 'node:path';
import { parseHeadersText } from './check-seo-parse.mjs';

// ── Self-test: `--self-test` ────────────────────────────────────────────────
// Everything above this line has RUN by the time we get here (the file is a
// script, not a module with an entry point), so the block below re-enters only
// the PURE decisions — the same functions the live arms called a moment ago,
// never a copy of them. A mutation to any rule below therefore changes both the
// live gate and this verdict, which is the only arrangement in which a green
// self-test says anything about the gate that just ran.
//
// Each case states what it PINS, in both directions: the shape that must be
// reported and the shape that must not. The `empty-*` cases are the whole
// reason the block exists — every one of them names an input that makes a set
// comparison agree with itself for no reason.
export function runSeoSelfTest({ walkAll, sitemapVerdict, buildDocsCorpus, docsCorpusFrom, buildGuidesCorpus, corpusBuildFindings, unclassifiedPages, verdict, liveExitCode, findings, classify, guideCounterpart, descriptionFloorFinding }) {
const results = [];
const expect = (name, ok, detail) => results.push({ name, ok: Boolean(ok), detail });
/** The same finding, as the one line it would print — what a case matches on. */
const lines = (problems) => problems.map((p) => `${p.page} ${p.message}`);
const anyLine = (problems, re) => lines(problems).some((line) => re.test(line));
const describeTag = (loc) => `is a stand-in reason for ${loc}`;

// ── walkAll ───────────────────────────────────────────────────────────────
{
  // The one I/O helper the live gate leans on. Give it a fixture of its own
  // so a gutted walker cannot hide behind "the self-test never walks".
  const root = mkdtempSync(join(tmpdir(), 'check-seo-walk-'));
  mkdirSync(join(root, 'sub'), { recursive: true });
  writeFileSync(join(root, 'a.html'), '');
  writeFileSync(join(root, 'sub', 'b.html'), '');
  const walked = walkAll(root).map((p) => relative(root, p).split(sep).join('/')).sort();
  expect('walkAll-reaches-nested-files', walked.join(',') === 'a.html,sub/b.html', walked.join(',') || String(walked));
  rmSync(root, { recursive: true, force: true });
}

// ── parseHeadersText ─────────────────────────────────────────────────────
{
  // The _headers parser on its own text: comments, blank lines, a header line
  // under a path (the Name: prefix marks it — indentation cannot, because the
  // paths in public/_headers are themselves indented), and the empty input.
  const rules = parseHeadersText([
    '# a comment',
    '',
    '/en/*',
    '  X-Robots-Tag: noindex',
    '  Cache-Control: public, max-age=3600',
    '/id/pricing/',
    '  X-Robots-Tag: index',
  ].join('\n'));
  expect('headers-parses-paths-and-headers',
    rules.length === 2
    && rules[0].path === '/en/*'
    && rules[0].headers.length === 2
    && rules[0].headers[0][0] === 'x-robots-tag'
    && rules[0].headers[0][1] === 'noindex'
    && rules[1].path === '/id/pricing/'
    && rules[1].headers.length === 1,
    JSON.stringify(rules));
  expect('headers-empty-text-is-no-rules', parseHeadersText('').length === 0, String(parseHeadersText('').length));
}

// ── sitemapVerdict ────────────────────────────────────────────────────────
const S = 'https://kasir.mu';

{
  // The defect this function exists for: a sitemap read that produced nothing
  // and a page walk that produced nothing. Both set differences are empty, and
  // the emptiness must be reported rather than read as agreement.
  const r = sitemapVerdict({ expected: new Set(), entries: [], describe: describeTag });
  expect(
    'empty-both-sides',
    anyLine(r.problems, /0 indexable page\(s\) to compare against/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

{
  // Half-empty: pages exist, the sitemap file is missing. That reads as "every
  // page is missing from the sitemap", which is a finding, not a clean set.
  // Exactly one problem: the missing floor, which checks a DIFFERENT fact, must
  // not be what makes this case green — the missing page is.
  const r = sitemapVerdict({
    expected: new Set([`${S}/en/`]),
    entries: [],
    describe: describeTag,
  });
  expect(
    'empty-submitted',
    // Exactly ONE: one page above the floor, none submitted. The floor is a
    // fact in its own right (it has its own case) and must not be what makes
    // this one green — the missing page is.
    r.problems.length === 1 &&
      anyLine(r.problems, /is an indexable built page but is missing from the sitemap/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

{
  // Every page built and none of them indexable (a build of gated pages only)
  // is the same vacuity as nothing at all: reported, not passed.
  const r = sitemapVerdict({
    expected: new Set(),
    entries: [{ loc: `${S}/`, file: '/sitemap-0.xml' }],
    describe: describeTag,
  });
  expect(
    'empty-expected',
    anyLine(r.problems, /0 indexable page\(s\) to compare against/) &&
      anyLine(r.problems, /submits https:\/\/kasir\.mu\/, which is a stand-in reason/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

{
  // The agreeing case: one page, one matching <loc>. No problems at all, and
  // the floor is consulted (a floor that always fired would redden here).
  const r = sitemapVerdict({
    expected: new Set([`${S}/en/`]),
    entries: [{ loc: `${S}/en/`, file: '/sitemap-0.xml' }],
    describe: describeTag,
  });
  expect('sets-agree', r.problems.length === 0 && r.submitted === 1, lines(r.problems).join(' | ') || '(clean)');
}

{
  // A submission the build cannot index (a gated page, the locale-detect
  // root behind a higher floor) is reported with the caller's reason.
  const r = sitemapVerdict({
    expected: new Set([`${S}/en/`, `${S}/id/`]),
    entries: [
      { loc: `${S}/en/`, file: '/sitemap-0.xml' },
      { loc: `${S}/id/`, file: '/sitemap-0.xml' },
      { loc: `${S}/en/login/`, file: '/sitemap-0.xml' },
    ],
    describe: describeTag,
  });
  expect(
    'submits-unexpected',
    r.problems.length === 1 && anyLine(r.problems, /submits .*\/en\/login\/, which is a stand-in reason for/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

{
  // Duplicates are counted per loc, and the message names both files.
  const r = sitemapVerdict({
    expected: new Set([`${S}/en/`, `${S}/id/`]),
    entries: [
      { loc: `${S}/en/`, file: '/sitemap-0.xml' },
      { loc: `${S}/en/`, file: '/sitemap-1.xml' },
      { loc: `${S}/id/`, file: '/sitemap-0.xml' },
    ],
    describe: describeTag,
  });
  expect(
    'duplicate-submission',
    r.problems.length === 1 && anyLine(r.problems, /submits .*\/en\/ twice \(also in \/sitemap-0\.xml\)/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

{
  // The floor is a parameter, and it is CONSULTED: one page against a floor of
  // two is a finding even though the two sides agree perfectly.
  const r = sitemapVerdict({
    expected: new Set([`${S}/en/`]),
    entries: [{ loc: `${S}/en/`, file: '/sitemap-0.xml' }],
    minimumExpected: 2,
    describe: describeTag,
  });
  expect(
    'floor-counted',
    r.problems.length === 1 && anyLine(r.problems, /floor 2/),
    lines(r.problems).join(' | ') || '(nothing reported)',
  );
}

// ── docsCorpus / guides corpus ────────────────────────────────────────────
{
  // Nesting is preserved: the loader globs `**/*.md`, so a doc at any depth is
  // one page, and the locale is the FIRST directory, not the last.
  // No fixture segment is spelled "guides": that is one locale's guide
  // SEGMENT (en, via GUIDE_SEGMENT), and reusing it would make a later
  // directory rename look like a passing case.
  const corpus = buildDocsCorpus(['en/deep-guide.md', 'id/start.md', 'notes.txt']);
  expect(
    'docs-url-shape',
    corpus.docs.has('/en/docs/deep-guide/') &&
      corpus.docs.has('/id/docs/start/') &&
      corpus.docs.size === 2 &&
      corpus.unbuildable.length === 0,
    [...corpus.docs.keys()].join(', ') || '(no docs)',
  );
}

{
  // A doc outside a locale directory is unbuildable, and said so — not skipped.
  const corpus = buildDocsCorpus(['stray.md', 'en/ok.md']);
  expect(
    'docs-outside-locale',
    corpus.unbuildable.length === 1 && corpus.unbuildable[0].source === 'src/content/docs/stray.md',
    JSON.stringify(corpus.unbuildable),
  );
}

{
  // The empty corpus is NULL, not an empty map: the caller must be able to tell
  // "nothing was read" from "the layer is empty on purpose". No fixture here is
  // a stray ROOT-level .md: that is an UNBUILDABLE entry (a finding of its own),
  // not an empty corpus, and the first version of this case confused the two.
  const corpus = docsCorpusFrom(['README.md', 'images/logo.png'].filter((n) => n.startsWith('images/')));
  expect(
    'empty-docs-corpus',
    corpus === null,
    corpus === null ? 'docsCorpusFrom' : 'docsCorpusFrom returned a corpus instead of reporting it empty: ' + JSON.stringify([...corpus.docs.keys()]),
  );
}

{
  expect('nonempty-docs-corpus', docsCorpusFrom(['en/a.md'])?.docs.size === 1, 'docsCorpusFrom');
}

{
  const guides = buildGuidesCorpus(
    ['en/offline.md', 'id/offline.md', 'loose.md'],
    (relative) =>
      relative === 'en/offline.md'
        ? ['---', 'target: offline POS app', 'commercialParent: /en/download/', '---', 'body'].join('\n')
        : ['---', 'target: aplikasi kasir offline', 'commercialParent: download', 'pair: offline', '---'].join('\n'),
  );
  const en = guides.get('/en/guides/offline/');
  const id = guides.get('/id/panduan/offline/');
  const stale = buildGuidesCorpus(['en/stale.md'], () => ['---', 'target: stale', '---'].join('\n'));
  expect(
    'guides-corpus',
    en?.target === 'offline POS app' &&
      en?.commercialParent === '/en/download/' &&
      id?.pair === 'offline' &&
      id?.locale === 'id' &&
      stale.get('/en/guides/stale/')?.slug === 'stale',
    JSON.stringify({ en, id }),
  );
  expect(
    'guides-outside-locale',
    [...guides.keys()].some((k) => k === '__unbuildable__src/content/guides/loose.md'),
    [...guides.keys()].join(', '),
  );
}

{
  // classify() is the gate's top decision: one class per built page, null when
  // unknown. The corpus is passed in for the docs/guide arms.
  const docs = new Map([['/en/docs/deep/', 'src/content/docs/en/deep.md']]);
  const guides = new Map([['/en/guides/x/', { locale: 'en', slug: 'x' }]]);
  const kinds = [
    classify('/index.html', { docs, guides })?.kind,
    classify('/404.html', { docs, guides })?.kind,
    classify('/admin/tools.html', { docs, guides })?.kind,
    classify('/docs-portal/x.html', { docs, guides })?.kind,
    classify('/en/pricing/index.html', { docs, guides })?.kind,
    classify('/en/docs/deep/index.html', { docs, guides })?.kind,
    classify('/en/guides/x/index.html', { docs, guides })?.kind,
    classify('/llms.txt', { docs, guides })?.kind,
  ];
  expect(
    'classify-kinds',
    kinds.join('|') ===
      'root stub|404|static headless|vendored portal|content|docs article|guide|',
    kinds.map((k) => k ?? 'null').join('|'),
  );
}

{
  // The counterpart of a guide is asked of the corpus, never derived by
  // swapping the locale prefix (the segment is translated). A CRASH means the
  // derivation was read, so the case reddens on that too.
  //
  // Both guide lookups are null HERE, and that is correct: these two entries
  // are paired by `pair: offline`, but the matching rule compares `pair`
  // against the other entry's SLUG, so the live pairing works only because the
  // front matter pairs each translation with the OTHER locale's slug. The
  // fixture mirrors that rule rather than assuming it.
  //
  // WHAT THIS CASE PINS: the hub arm, the null arms (a non-guide page, a guide
  // whose locale holds no corpus), and that the answer is ASKED OF THE CORPUS
  // rather than derived by swapping the locale prefix — the swap mutation is
  // red.
  // WHAT IT DOES NOT PIN, stated rather than papered over: neither direction of
  // the paired-match test (`otherPaired === slug || selfPaired === other.slug`)
  // distinguishes a wrong form in this case, because every correct fixture here
  // already answers null. The right arm (`selfPaired`) was mutated and did NOT
  // redden this case (M19 in the audit); the left arm cannot be told apart
  // either. There is no source twin asserting this pairing either: the route
  // (src/pages/[locale]/[guideSegment]/[...slug].astro) builds the alternate
  // from `guide.data.pair` on its own side. What exercises the branch is the
  // live dist (2 guides, `hreflang ok`) — true today, and a single guide pair
  // edit away from untested. Not claimed here.
  const guides = new Map([
    ['/id/panduan/a/', { locale: 'id', slug: 'aplikasi-kasir-offline', pair: 'offline' }],
    ['/en/guides/b/', { locale: 'en', slug: 'offline-pos-app', pair: 'offline' }],
  ]);
  let verdicts;
  try {
    verdicts = [
      guideCounterpart('/id/panduan/a/', 'en', guides),
      guideCounterpart('/en/guides/b/', 'id', guides),
      guideCounterpart('/id/panduan/', 'en', guides),
      guideCounterpart('/en/pricing/', 'id', guides),
      guideCounterpart('/id/panduan/a/', 'en', new Map()),
    ];
  } catch (error) {
    verdicts = ['threw', String(error.message)];
  }
  expect(
    'guide-counterpart',
    JSON.stringify(verdicts) === JSON.stringify([null, null, '/en/guides/', null, null]),
    JSON.stringify(verdicts),
  );
}

// ── guideCounterpart: ONE-SIDED declarations are not a pair ────────────────
//
// The rule accepted a pair when the OTHER page named us, even if we named
// nobody. The route emits `guide.data.pair ?? slug`, so such a page ships no
// hreflang at all while this gate called the pair satisfied — the checker was
// greener than the site. Fixed 2026-10-23; these cases pin both directions.
{
  const reciprocal = new Map([
    ['/en/guides/a/', { locale: 'en', slug: 'a', pair: 'x' }],
    ['/id/panduan/x/', { locale: 'id', slug: 'x', pair: 'a' }],
  ]);
  const oneSided = new Map([
    ['/en/guides/a/', { locale: 'en', slug: 'a' }],                      // names nobody
    ['/id/panduan/x/', { locale: 'id', slug: 'x', pair: 'a' }],          // names a
  ]);
  const results = [
    guideCounterpart('/en/guides/a/', 'id', reciprocal),
    guideCounterpart('/en/guides/a/', 'id', oneSided),
  ];
  expect(
    'guide-counterpart-one-sided',
    JSON.stringify(results) === JSON.stringify(['/id/panduan/x/', null]),
    JSON.stringify(results),
  );
}

// ── corpusBuildFindings ───────────────────────────────────────────────────
{
  // BOTH sides empty: the vacuous pass. Before the requiredKinds arm this
  // returned no problems at all.
  const problems = corpusBuildFindings({
    docs: new Map(),
    unbuildable: [],
    guides: { guides: new Map() },
    builtPaths: new Set(),
    requiredKinds: [['docs article', false]],
  });
  expect(
    'empty-corpus-build',
    problems.length === 1 && /collection read no entry at all/.test(problems[0].message),
    // (corpusBuildFindings — the two-way comparison)
    lines(problems).join(' | ') || '(nothing reported)',
  );
}

{
  // Agreement: one doc, one built page, and the collection is NOT empty.
  const problems = corpusBuildFindings({
    docs: new Map([['/en/docs/deep/', 'src/content/docs/en/deep.md']]),
    unbuildable: [],
    guides: { guides: new Map() },
    builtPaths: new Set(['/en/docs/deep/']),
    requiredKinds: [['docs article', true]],
  });
  expect('corpus-builds', problems.length === 0, lines(problems).join(' | ') || '(clean)');
}

{
  // The original direction: a doc that produced no page.
  const problems = corpusBuildFindings({
    docs: new Map([['/en/docs/deep/', 'src/content/docs/en/deep.md']]),
    unbuildable: [],
    guides: { guides: new Map() },
    builtPaths: new Set(),
    requiredKinds: [['docs article', true]],
  });
  expect(
    'corpus-doc-unbuilt',
    problems.length === 1 && /the build produced no page for it/.test(problems[0].message),
    lines(problems).join(' | ') || '(nothing reported)',
  );
}

{
  // A guide with no page is caught against the guide's map, and an
  // unbuildable guide entry keeps its own message.
  const problems = corpusBuildFindings({
    docs: new Map(),
    unbuildable: [],
    guides: {
      guides: new Map([
        ['/en/guides/x/', { source: 'src/content/guides/en/x.md' }],
        ['__unbuildable__src/content/guides/y.md', { source: 'src/content/guides/y.md' }],
      ]),
    },
    builtPaths: new Set(),
    requiredKinds: [['guide', true]],
  });
  expect(
    'corpus-guide-unbuilt',
    problems.length === 2 &&
      anyLine(problems, /is loaded as a guide .*produced no page/) &&
      anyLine(problems, /can never be built: it sits outside any locale directory/),
    lines(problems).join(' | ') || '(nothing reported)',
  );
}

{
  // Unclassified pages are the ones with no class at all — not every page.
  const rec = { kind: 'content' };
  const found = unclassifiedPages([{ url: '/a.html', rec }, { url: '/b.html', rec: null }]);
  expect('unclassified', found.length === 1 && found[0].url === '/b.html', JSON.stringify(found));
}

// ── descriptionFloorFinding ───────────────────────────────────────────────
{
  // The floor is 110: docs/guides descriptions are snippet copy for
  // long-form articles and must not shrink back to the 43-92 character
  // stubs the corpus carried. Content pages (taglines, pageDesc) are
  // deliberately exempt — several are legitimately shorter.
  const below = descriptionFloorFinding({
    url: '/en/docs/settings/',
    rec: { kind: 'docs article' },
    description: 'x'.repeat(109),
  });
  expect('description-floor-docs-below-fails',
    typeof below === 'string' && /109-character description/.test(below) && /floor 110/.test(below),
    String(below));
  const atFloor = descriptionFloorFinding({
    url: '/en/docs/settings/',
    rec: { kind: 'docs article' },
    description: 'x'.repeat(110),
  });
  expect('description-floor-at-floor-passes', atFloor === null, String(atFloor));
  const guideBelow = descriptionFloorFinding({
    url: '/id/panduan/x/',
    rec: { kind: 'guide' },
    description: 'x'.repeat(80),
  });
  expect('description-floor-guide-below-fails',
    typeof guideBelow === 'string' && /80-character description/.test(guideBelow),
    String(guideBelow));
  const contentBelow = descriptionFloorFinding({
    url: '/en/warung/',
    rec: { kind: 'content' },
    description: 'x'.repeat(58),
  });
  expect('description-floor-content-exempt', contentBelow === null, String(contentBelow));
  const empty = descriptionFloorFinding({
    url: '/en/docs/settings/',
    rec: { kind: 'docs article' },
    description: '',
  });
  expect('description-floor-empty-left-to-presence-check', empty === null, String(empty));
}

// ── verdict ───────────────────────────────────────────────────────────────
{
  // The exit decision, both directions, and the empty list is a PASS (a gate
  // that failed on nothing would never be green).
  expect('verdict-clean', verdict([]).exitCode === 0, String(verdict([]).exitCode));
  // The LIVE line (see the exit decision above), asked of itself. `liveExitCode`
  // is computed by the same call the gate just made, so a run that disables it
  // — by deleting it, or by making it neutral — leaves this case with `0` on a
  // build that produced findings and reddens the gate.
  // `liveExitCode` comes from the call the gate made on its OWN findings a
  // moment ago, so "findings exist but the gate exited 0" reddens here — the
  // one mutation no pure case can see, because it lives in the live control
  // flow rather than in `verdict` itself.
  expect(
    'verdict-live',
    liveExitCode === (findings.length ? 1 : 0),
    `liveExitCode=${liveExitCode} with ${findings.length} finding(s)`,
  );
  expect(
    'verdict-finding',
    verdict([{ check: 'sitemap', page: '/x', message: 'y' }, { check: 'titles', page: '/z', message: 'w' }]).exitCode === 1,
    String(verdict([{ check: 'sitemap', page: '/x', message: 'y' }]).exitCode),
  );
}

const failed = results.filter((r) => !r.ok);
for (const r of results) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
console.log(`\ncheck-seo self-test: ${results.length - failed.length}/${results.length} passed`);
if (failed.length) process.exitCode = 1;
}

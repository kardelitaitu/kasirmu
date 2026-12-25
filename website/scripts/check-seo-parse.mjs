/**
 * Parsing half of the SEO gate: head/body extraction from built HTML and
 * the Cloudflare `_headers` format. Split out of check-seo.mjs, which keeps
 * page classification, the checks themselves, and the report. Everything
 * here is pure text-in/value-out except `createParsePage`, whose file
 * reading and classification arrive as injected dependencies.
 */

import { fileURLToPath } from 'node:url';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

// ── Head parsing ────────────────────────────────────────────────────────────
// Attribute reader: double- OR single-quoted values, and the name must not
// be the tail of a longer attribute (data-href must not answer for href).
// The old double-quote-only, unanchored form made a single-quoted canonical
// invisible and let data-* attributes shadow the real one.
export const attr = (tag, name) =>
  tag.match(new RegExp(`(?<![-\\w])${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, 'i'))?.slice(1).find((v) => v !== undefined);
export const all = (html, re) => [...html.matchAll(re)].map((m) => m[0]);

export const decode = (text) =>
  text
    .replace(/&#39;/g, "'")
    .replace(/&quot;/g, '"')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&amp;/g, '&');
export const collapse = (text) => text.replace(/\s+/g, ' ').trim();

export function createParsePage({ builtUrl, dirUrl, classify, renderedHeadings, readFileSync }) {
  return function parsePage(file) {
  const html = readFileSync(file, 'utf8');
  // Rendered markup only: a commented-out canonical/description/title
  // satisfied the head checks while the served page had none. Headings
  // and the raw `html` field keep the original (their rules strip
  // comments themselves); every extraction below reads `rendered`.
  const rendered = html.replace(/<!--[\s\S]*?(?:-->|$)/g, '');
  const url = builtUrl(file);
  const rec = classify(url);
  // The directory form is what the head checks compare against; carrying it on
  // the record keeps every check agreeing on "this page's own URL".
  if (rec) rec.path = dirUrl(url);
  const links = all(rendered, /<link\b[^>]*>/gi);
  const metas = all(rendered, /<meta\b[^>]*>/gi);
  const relHas = (t, tok) => (attr(t, 'rel') ?? '').toLowerCase().split(/\s+/).includes(tok);
  const canonical = links.filter((t) => relHas(t, 'canonical')).map((t) => attr(t, 'href'));
  const ogUrl = metas.filter((t) => (attr(t, 'property') ?? '').toLowerCase() === 'og:url').map((t) => attr(t, 'content'));
  const alternates = links
    .filter((t) => relHas(t, 'alternate'))
    .map((t) => ({ lang: attr(t, 'hreflang')?.toLowerCase(), href: attr(t, 'href') }));
  const metaValues = (name) => metas.filter((t) => (attr(t, 'name') ?? '').toLowerCase() === name).map((t) => attr(t, 'content') ?? '');
  const robotsTags = metaValues('robots');
  const descriptions = metaValues('description');
  const robots = robotsTags[0] ?? '';
  // The body as a crawler's structured-data validator would read it: no scripts,
  // no tags, whitespace collapsed — used to prove structured data describes
  // content that is actually on the page.
  const body = collapse(
    decode(rendered.replace(/<script[\s\S]*?<\/script>/gi, '').replace(/<[^>]+>/g, ' ')),
  );
  // `<main>` only, for check 11. The body also carries the header nav and the
  // footer sitemap — about 130 words that are on every page — so measuring
  // depth on it would let a stub pass on chrome alone.
  // Every heading the page RENDERS, in document order, for check 12. The rule
  // and the extractor both live in src/lib/heading-outline.ts, because
  // src/__tests__/heading-outline.test.ts runs the same two on the hand-written
  // HTML before this script ever sees a build, and because a heading inside
  // `<noscript>`, `<template>` or a comment is what the extractor has to strip.
  const headings = renderedHeadings(html);
  const mainHtml = /<main[^>]*>([\s\S]*?)<\/main>/i.exec(rendered)?.[1] ?? rendered;
  const main = collapse(
    decode(mainHtml.replace(/<script[\s\S]*?<\/script>/gi, '').replace(/<[^>]+>/g, ' ')),
  );
  return {
    file,
    url,
    // The rendered document itself, for the rules that need to walk it (13).
    // Kept raw rather than pre-parsed so the rule stays the only thing that
    // decides what counts as a landmark, a control or a rendered region.
    html,
    main,
    // The page's own URL as a crawler sees it (`/en/cafe/`, not the file path
    // `/en/cafe/index.html`) — what canonical and hreflang must agree with.
    path: dirUrl(url),
    rec,
    canonical,
    ogUrl,
    alternates,
    robots,
    robotsTags,
    descriptions,
    // Every <title> in the document, not just the first. The old form used
    // `.match(...)` WITHOUT /g, so a second <title> was invisible to this gate --
    // planted and measured 2026-10-24: a page carrying two titles still reported
    // "SEO/HEAD OK" at exit 0, while this file's own header claims titles are
    // "unique site-wide". A non-global match cannot see a duplicate, and a gate whose
    // header claims an invariant it cannot observe is worse than one that omits it.
    title: rendered.match(/<title[^>]*>([^<]*)<\/title>/i)?.[1] ?? '',
    titles: [...rendered.matchAll(/<title[^>]*>([^<]*)<\/title>/gi)].map((m) => decode(m[1])),
    description: descriptions[0] ?? '',
    // Any attribute order/quoting: a script whose type is ld+json, however
    // the tag is written — the old prefix form missed id-before-type.
    ld: [...rendered.matchAll(/<script\b([^>]*)>([\s\S]*?)<\/script>/gi)]
      .filter((m) => (attr(`<script${m[1]}>`, 'type') ?? '').trim().toLowerCase() === 'application/ld+json')
      .map((m) => m[2]),
    faqItems: (rendered.match(/class="faq-item/g) ?? []).length,
    headings,
    body,
    // Footer markup only, for check 8. Everything before the first `<footer` is
    // the page proper, which has no locale-copy invariant of its own here.
    footer: rendered.slice(Math.max(0, rendered.search(/<footer/i))),
    // The docs article proper, for check 9 — the shared docs layout wraps the
    // rendered markdown in <article>, so this is the reader's body text and not
    // the sidebar, header or footer that surround it.
    articleHtml: rendered.slice(Math.max(0, rendered.search(/<article/i)), rendered.search(/<\/article>/i) + 1),
  };
  };
}

// ── _headers (the only noindex mechanism for the static trees) ──────────────
// Cloudflare's format: a path line, then `Name: value` lines indented under
// it. A `Name:` prefix marks a header line, and its indentation must exceed
// its path line's — canonical 0/2 and the old 2/4 style both satisfy that,
// while the 2026-12-25 audit shape (security headers at the same indentation
// as the final /* path) is rejected instead of silently accepted: whether
// Cloudflare honours that shape is its parser's business, and a gate that
// cannot see the difference cannot report it.
export function parseHeadersText(text) {
  const rules = [];
  let current = null;
  let pathIndent = 0;
  for (const line of text.split('\n')) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith('#')) continue;
    const indent = line.length - line.trimStart().length;
    if (/^[A-Za-z0-9-]+:\s/.test(trimmed)) {
      if (current && indent <= pathIndent) {
        throw new Error(
          `_headers: header line "${trimmed.split(':')[0]}" is indented ${indent} under path "${current.path}" indented ${pathIndent} — header lines must be indented further than their path line`,
        );
      }
      if (current) current.headers.push([trimmed.split(':')[0].toLowerCase(), trimmed.slice(trimmed.indexOf(':') + 1).trim()]);
      continue;
    }
    current = { path: trimmed, headers: [] };
    pathIndent = indent;
    rules.push(current);
  }
  return rules;
}

export function parseHeadersFile(path, readFileSync) {
  return parseHeadersText(readFileSync(path, 'utf8'));
}

/** Vercel/Pages-style path patterns: `*` matches within the string. */
export const pathMatches = (pattern, url) =>
  new RegExp(`^${pattern.split('*').map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`).test(url);

export function headerValue(rules, url, name) {
  return rules.filter((rule) => pathMatches(rule.path, url)).flatMap((rule) => rule.headers.filter(([n]) => n === name)).map(([, v]) => v).at(-1);
}


// ── self-test ───────────────────────────────────────────────────────────────
function selfTest() {
  const rows = [];
  const want = (name, got, expected) =>
    rows.push({ name, ok: JSON.stringify(got) === JSON.stringify(expected), detail: JSON.stringify(got) });

  want('attr reads a quoted value', attr('<meta property="og:title" content="A &amp; B">', 'content'), 'A &amp; B');
  want('attr on a missing name is undefined', attr('<meta name="x">', 'property'), undefined);
  want('attr reads single-quoted values', attr("<link rel='canonical' href='/x/'>", 'href'), '/x/');
  want('attr is not shadowed by data-* tail', attr('<link data-href="/wrong/" href="/right/">', 'href'), '/right/');
  want('all keeps whole matches', all('<a id="1"></a><a id="2"></a>', /<a\b[^>]*>/g), ['<a id="1">', '<a id="2">']);
  want('decode unescapes the four entities', decode('&amp;&lt;&gt;&quot;'), '&<>"');
  want('collapse flattens runs of whitespace', collapse('  a \n  b\t c '), 'a b c');

  const headers = parseHeadersText(
    '# a comment\n/\n  X-Frame-Options: DENY\n\n/guide/*\n  Cache-Control: max-age=60',
  );
  want('two header rules parsed', headers.map((r) => r.path), ['/', '/guide/*']);
  want('rule headers lowered', headers[0].headers, [['x-frame-options', 'DENY']]);
  want('pathMatches honours the star', pathMatches('/guide/*', '/guide/deep/page'), true);
  want('pathMatches is anchored', pathMatches('/guide/*', '/other/guide/x'), false);
  want('headerValue takes the last matching rule', headerValue(headers, '/guide/a', 'cache-control'), 'max-age=60');
  want('headerValue names nothing on a miss', headerValue(headers, '/nope', 'cache-control'), undefined);

  // The 2026-12-25 audit shape: the final /* rule carried its security headers
  // at the SAME indentation as the path line. Cloudflare happened to honour
  // them live, but the format says header lines are indented under their path,
  // and this parser silently accepting the shape is why no gate could tell.
  const throws = (fn) => { try { fn(); return false; } catch { return true; } };
  want('equal-indentation header line is rejected',
    throws(() => parseHeadersText('  /*\n  X-Content-Type-Options: nosniff')), true);
  want('column-0 header under a column-0 path is rejected',
    throws(() => parseHeadersText('/*\nX-Content-Type-Options: nosniff')), true);
  want('old 2/4 indentation still parses',
    parseHeadersText('  /*\n    X-Content-Type-Options: nosniff')[0].headers,
    [['x-content-type-options', 'nosniff']]);

  const page = createParsePage({
    builtUrl: (file) => '/index.html',
    dirUrl: (url) => url,
    classify: () => ({ kind: 'home' }),
    renderedHeadings: () => [],
    readFileSync: () =>
      '<html><head><link rel="canonical" href="/"><meta name="description" content="d"></head><body><h1>Hi</h1></body></html>',
  })('/tmp/fake.html');
  want('parsePage carries the classified kind', page.rec && page.rec.kind, 'home');
  want('parsePage exposes the body text', page.body, 'Hi');
  const page2 = createParsePage({
    builtUrl: (file) => '/index.html', dirUrl: (url) => url,
    classify: () => ({ kind: 'home' }), renderedHeadings: () => [],
    readFileSync: () =>
      "<html><head><title lang='en'>T</title><link rel='canonical' href='/y/'>" +
      '<script id="ld" type=\'application/ld+json\'>{"@type":"Thing"}</script></head><body>x</body></html>',
  })('/tmp/fake2.html');
  want('single-quoted canonical is seen', page2.canonical, ['/y/']);
  want('title with attributes is seen', page2.titles, ['T']);
  want('ld+json with id before type is seen', page2.ld, ['{"@type":"Thing"}']);

  const page3 = createParsePage({
    builtUrl: (file) => '/index.html', dirUrl: (url) => url,
    classify: () => ({ kind: 'home' }), renderedHeadings: () => [],
    readFileSync: () =>
      '<HTML><HEAD><TITLE>Up</TITLE><LINK REL="Alternate Canonical" HREF="/z/">' +
      '<META NAME="Description" CONTENT="one"><meta name="description" content="two">' +
      '<META NAME="ROBOTS" CONTENT="noindex"><meta name="robots" content="index">' +
      '<link rel="ALTERNATE" hreflang="EN" href="/en/">' +
      '<SCRIPT TYPE="Application/LD+JSON">{"@type":"Thing"}</SCRIPT></HEAD><body>x</body></HTML>',
  })('/tmp/fake3.html');
  want('uppercase title/canonical seen', [page3.titles, page3.canonical], [['Up'], ['/z/']]);
  want('duplicate descriptions exposed', page3.descriptions, ['one', 'two']);
  want('duplicate robots exposed', page3.robotsTags, ['noindex', 'index']);
  want('hreflang case normalised', page3.alternates.map((a) => a.lang), [undefined, 'en']);
  want('uppercase ld+json seen', page3.ld, ['{"@type":"Thing"}']);

  const page4 = createParsePage({
    builtUrl: (file) => '/index.html', dirUrl: (url) => url,
    classify: () => ({ kind: 'home' }), renderedHeadings: () => [],
    readFileSync: () =>
      '<!-- <link rel="canonical" href="https://kasir.mu/ghost/"> -->' +
      '<!-- <meta name="description" content="ghost"> -->' +
      '<!-- <title>Ghost</title> --><title>Real</title><body>x</body>',
  })('/tmp/fake4.html');
  want('commented canonical/description/title are not head tags', [page4.canonical, page4.descriptions, page4.titles], [[], [], ['Real']]);

  for (const r of rows) console.log(`  ${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.ok ? '' : ` — ${r.detail}`}`);
  const failed = rows.filter((r) => !r.ok).length;
  console.log(`\ncheck-seo-parse self-test: ${rows.length - failed}/${rows.length} passed`);
  return failed === 0;
}

const invokedDirectly = invokedAsMain(process.argv[1], import.meta.url);
if (invokedDirectly && process.argv.includes('--self-test')) process.exitCode = selfTest() ? 0 : 1;

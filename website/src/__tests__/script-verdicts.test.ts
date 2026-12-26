import { describe, expect, it } from 'vitest';
// Plain .mjs script imports, same as the og-images / sitemap-options tests.
import {
  evaluate,
  evaluateClosures,
  evaluatePageJs,
  exitCodeFor,
  pageJsRefs,
  staticImports,
  transitiveClosures,
} from '../../scripts/check-budgets.mjs';
import { classify, isMeasuredPath, ratchet } from '../../scripts/check-file-sizes.mjs';
import {
  applyCspHashes,
  classifyInlineBody,
  evaluateInlineBodies,
  extractInlineScripts,
  hashInlineBody,
  injectReportOnlyHashes,
} from '../../scripts/csp-hashes.mjs';
import {
  arrayLengthProblems,
  claimProblems,
  numericParityProblems,
  numericTokens,
} from '../../scripts/audit-i18n.mjs';
import {
  createParsePage,
  decode,
  headerValue,
  parseHeadersText,
  pathMatches,
} from '../../scripts/check-seo-parse.mjs';

/**
 * Vitest pins for the gate scripts' pure verdict functions. Each script
 * also carries a --self-test graded in CI, but those files sit outside
 * the coverage scope (their IO shells and self-test bodies would swamp
 * the measured logic), so the refusal paths are pinned here where the
 * suite — and a mutation — can see them: a budget breach must fail, a
 * grown baselined file must fail, locale drift must be named, and the
 * _headers indentation trap must throw rather than parse silently.
 */

describe('check-budgets verdicts', () => {
  const budgets = [{ label: 'html', pattern: /\.html$/, max: 100 }];

  it('names an over-budget file and exits 1; at-budget passes', () => {
    expect(evaluate([{ rel: 'a.html', gzip: 100 }], budgets)).toEqual([]);
    const v = evaluate([{ rel: 'a.html', gzip: 101 }], budgets);
    expect(v).toEqual([{ rel: 'a.html', gzip: 101, budget: 'html', max: 100 }]);
    expect(exitCodeFor(v)).toBe(1);
    expect(exitCodeFor([])).toBe(0);
  });

  it('dedupes page JS refs and sums only referenced chunks', () => {
    const html = { 'en/index.html': '<script src="/_astro/a.js"></script><link href="/_astro/a.js">' };
    expect((pageJsRefs(html) as Record<string, string[]>)['en/index.html']).toEqual(['_astro/a.js']);
    const pageBudgets = [{ label: 'home js', pattern: /^en\/index\.html$/, max: 15 }];
    expect(evaluatePageJs(html, { '_astro/a.js': 20 }, pageBudgets)).toHaveLength(1);
    // A referenced chunk missing from dist is named, not counted as 0.
    expect(evaluatePageJs(html, {}, pageBudgets).map((v: { budget: string }) => v.budget)).toEqual([
      'missing chunk _astro/a.js',
    ]);
  });

  it('closure guard: dynamic import is deferred, static capture fails', () => {
    const sources = {
      '_astro/a.js': 'import "./b.js"; const x = () => import("./account-deferred.H.js");',
      '_astro/b.js': 'export const b = 1;',
      '_astro/account-deferred.H.js': 'export const d = 1;',
      '_astro/c.js': 'import { d } from "./account-deferred.H.js";',
    };
    expect(staticImports(sources['_astro/a.js'])).toEqual(['_astro/b.js']);
    const ok = { 'en/pricing/index.html': '<script src="/_astro/a.js"></script>' };
    expect((transitiveClosures(ok, sources) as Record<string, string[]>)['en/pricing/index.html'].sort()).toEqual([
      '_astro/a.js',
      '_astro/b.js',
    ]);
    expect(evaluateClosures(ok, sources, { '_astro/a.js': 10, '_astro/b.js': 10 }, [])).toEqual([]);
    const captured = { 'en/login/index.html': '<script src="/_astro/c.js"></script>' };
    const v = evaluateClosures(captured, sources, { '_astro/c.js': 10, '_astro/account-deferred.H.js': 10 }, []);
    expect(v.map((x: { budget: string }) => x.budget)).toEqual(['deferred chunk captured']);
    expect(exitCodeFor(v)).toBe(1);
  });

  it('closure ceiling sums the transitive graph, not just HTML refs', () => {
    const sources = { '_astro/a.js': 'import "./b.js";', '_astro/b.js': 'export const b = 1;' };
    const html = { 'en/account/index.html': '<script src="/_astro/a.js"></script>' };
    const budgets = [{ label: 'account closure gzip', pattern: /account/, max: 100 }];
    expect(evaluateClosures(html, sources, { '_astro/a.js': 60, '_astro/b.js': 30 }, budgets)).toEqual([]);
    expect(
      evaluateClosures(html, sources, { '_astro/a.js': 60, '_astro/b.js': 50 }, budgets),
    ).toHaveLength(1);
  });
});

describe('check-file-sizes verdicts', () => {
  it('classifies strictly-over files, largest first', () => {
    const files = [
      { path: 'at.ts', bytes: 25_000 },
      { path: 'over.ts', bytes: 25_001 },
      { path: 'big.ts', bytes: 40_000 },
    ];
    expect(classify(files, 25_000).map((f: { path: string }) => f.path)).toEqual(['big.ts', 'over.ts']);
  });

  it('ratchet: grown and new crossings fail, shrinking only warns stale', () => {
    const base = { 'big.ts': 40_000, 'shrunk.ts': 40_000, 'gone.ts': 30_000 };
    const { failures, stale } = ratchet(
      [
        { path: 'big.ts', bytes: 40_001 },
        { path: 'shrunk.ts', bytes: 30_000 },
        { path: 'new.ts', bytes: 25_001 },
      ],
      base,
      25_000,
    );
    expect(failures.map((f: { kind: string }) => f.kind)).toEqual(['grown', 'new']);
    expect(stale.map((f: { path: string }) => f.path)).toEqual(['shrunk.ts', 'gone.ts']);
  });

  it('measured scope excludes generated and static trees', () => {
    expect(isMeasuredPath('worker.ts')).toBe(true);
    expect(isMeasuredPath('public/admin/admin.js')).toBe(true);
    expect(isMeasuredPath('public/dev/bundle.js')).toBe(false);
    expect(isMeasuredPath('src/lib/foo.ts')).toBe(true);
    expect(isMeasuredPath('dist/chunk.js')).toBe(false);
  });
});

describe('audit-i18n pure checks', () => {
  it('array-length drift is named unless allowlisted exactly', () => {
    expect(arrayLengthProblems({ faq: [1, 2] }, { faq: [1] }, [])).toEqual([
      'ARRAY LENGTH: faq en=2 id=1',
    ]);
    expect(
      arrayLengthProblems({ faq: [1, 2] }, { faq: [1] }, [{ key: 'faq', en: 2, id: 1, reason: 'pin' }]),
    ).toEqual([]);
    // An allowlist entry for different lengths does not cover new drift.
    expect(
      arrayLengthProblems({ faq: [1, 2, 3] }, { faq: [1] }, [{ key: 'faq', en: 2, id: 1, reason: 'pin' }]),
    ).toHaveLength(1);
  });

  it('numeric tokens normalise locale separators but keep versions distinct', () => {
    expect(numericTokens('Rp3.990.000')).toEqual(['3990000']);
    expect(numericTokens('3,990,000')).toEqual(['3990000']);
    expect(numericTokens('4,99')).toEqual(['4.99']);
    expect(numericTokens('v0.0.43')).toEqual(['0.0.43']);
  });

  it('numeric parity flags a price that drifted between locales', () => {
    expect(numericParityProblems({ p: 'Rp49.000' }, { p: 'Rp49.000' }, [])).toEqual([]);
    expect(numericParityProblems({ p: 'Rp49.000' }, { p: 'Rp59.000' }, [])).toHaveLength(1);
  });

  it('banned claims are flagged in rendered copy, not in comments', () => {
    expect(claimProblems([{ path: 'a.md', text: 'sales are never lost' }], [])).toHaveLength(1);
    expect(claimProblems([{ path: 'a.md', text: '<!-- never lost -->\nok' }], [])).toEqual([]);
    expect(
      claimProblems([{ path: 'a.md', text: 'The free plan syncs to the cloud.' }], []),
    ).toHaveLength(1);
    expect(
      claimProblems([{ path: 'a.md', text: 'Cloud sync from Plus up.' }], []),
    ).toEqual([]);
  });
});

describe('check-seo-parse pure helpers', () => {
  it('decode unescapes entities without double-unescaping &amp;lt;', () => {
    expect(decode('&lt;b&gt; &amp; &quot;x&quot;')).toBe('<b> & "x"');
    expect(decode('&amp;lt;')).toBe('&lt;');
  });

  it('parseHeadersText rejects equal-indentation header lines', () => {
    expect(() => parseHeadersText('  /*\n  X-Content-Type-Options: nosniff')).toThrow(/indented/);
    const rules = parseHeadersText('/\n  X-Frame-Options: DENY\n/guide/*\n  Cache-Control: max-age=60');
    expect(rules.map((r: { path: string }) => r.path)).toEqual(['/', '/guide/*']);
    expect(headerValue(rules, '/guide/x', 'cache-control')).toBe('max-age=60');
    expect(headerValue(rules, '/nope', 'cache-control')).toBeUndefined();
  });

  it('pathMatches anchors and escapes regex metacharacters', () => {
    expect(pathMatches('/guide/*', '/guide/deep/page')).toBe(true);
    expect(pathMatches('/guide/*', '/other/guide/x')).toBe(false);
    expect(pathMatches('/a.b', '/aXb')).toBe(false);
  });

  it('createParsePage exposes duplicate titles instead of hiding the second', () => {
    const parse = createParsePage({
      builtUrl: () => '/index.html',
      dirUrl: (url: string) => url,
      classify: () => ({ kind: 'home' }),
      renderedHeadings: () => [],
      readFileSync: () =>
        '<html><head><title>One</title><title>Two</title></head><body><main>Hi</main></body></html>',
    });
    const page = parse('/tmp/fake.html');
    expect(page.titles).toEqual(['One', 'Two']);
    expect(page.main).toBe('Hi');
  });
});

describe('csp-hashes verdicts', () => {
  const html = [
    '<script>const applyTheme=()=>localStorage.getItem("kasirmu_theme")</script>',
    '<script type="application/ld+json">{"@type":"WebSite"}</script>',
    '<script src="/_astro/x.js"></script>',
    '<script type="module">(self.Astro||(self.Astro={})).load=()=>{}</script>',
    '<script>  </script>',
  ].join('\n');

  it('extracts only executable inline bodies (data blocks and src excluded)', () => {
    expect(extractInlineScripts(html)).toHaveLength(2);
  });

  it('hashes the exact body bytes as a CSP sha256 source', () => {
    // sha256("abc") base64, known vector.
    expect(hashInlineBody('abc')).toBe("'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='");
  });

  it('classifies pre-paint and bootstrap bodies, warns on the rest', () => {
    expect(classifyInlineBody('applyTheme kasirmu_theme')).toBe('theme-prepaint');
    expect(classifyInlineBody('applyRegion oz_region')).toBe('region-prepaint');
    expect(classifyInlineBody('oz_signed_in data-auth-nav')).toBe('header-hint');
    expect(classifyInlineBody('data-detected-platform')).toBe('platform-prepaint');
    expect(classifyInlineBody('(self.Astro||{}).load=1')).toBe('astro-bootstrap');
    expect(classifyInlineBody('alert(1)')).toBe('unexpected');
  });

  it('count pin fails when production bodies drift from the expected set size', () => {
    const bodies = new Map([["'sha256-a='", 'theme-prepaint']]);
    expect(evaluateInlineBodies(bodies, 7).ok).toBe(false);
    expect(evaluateInlineBodies(bodies, 1).ok).toBe(true);
    const odd = new Map([["'sha256-b='", 'unexpected']]);
    expect(evaluateInlineBodies(odd, 1).warnings).toHaveLength(1);
  });

  it('injects hashes into report-only script-src only, idempotently', () => {
    const headers = [
      "  Content-Security-Policy: script-src 'self' 'unsafe-inline'",
      "  Content-Security-Policy-Report-Only: script-src 'self' https://cdn.example; report-uri /__oz/csp-report",
    ].join('\n');
    const once = injectReportOnlyHashes(headers, ["'sha256-a='", "'sha256-b='"]);
    expect(once).toContain("Content-Security-Policy: script-src 'self' 'unsafe-inline'");
    expect(once).toContain("script-src 'self' 'sha256-a=' 'sha256-b=' https://cdn.example");
    expect(injectReportOnlyHashes(once, ["'sha256-a='", "'sha256-b='"])).toBe(once);
    expect(() => injectReportOnlyHashes('/*\n  X: y', ["'sha256-a='"])).toThrow();
  });

  it('default mode leaves enforcing unsafe-inline and hash-free', () => {
    const headers = [
      "  Content-Security-Policy: script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'",
      "  Content-Security-Policy-Report-Only: script-src 'self' https://cdn.example",
    ].join('\n');
    const out = applyCspHashes(headers, ["'sha256-a='"]);
    expect(out).toContain("Content-Security-Policy: script-src 'self' 'unsafe-inline';");
    expect(out).toContain("Report-Only: script-src 'self' 'sha256-a=' https://cdn.example");
    expect(applyCspHashes(out, ["'sha256-a='"])).toBe(out);
  });

  it('promote mode hashes enforcing, drops only script unsafe-inline, idempotent and reversible', () => {
    const headers = [
      "  Content-Security-Policy: script-src 'self' 'unsafe-inline' https://cdn.example; style-src 'self' 'unsafe-inline'",
      "  Content-Security-Policy-Report-Only: script-src 'self' https://cdn.example",
    ].join('\n');
    const promoted = applyCspHashes(headers, ["'sha256-a='"], { promote: true });
    expect(promoted).toContain(
      "Content-Security-Policy: script-src 'self' 'sha256-a=' https://cdn.example; style-src 'self' 'unsafe-inline'",
    );
    expect(applyCspHashes(promoted, ["'sha256-a='"], { promote: true })).toBe(promoted);
    // Rollback is the same script without the flag on the same dist.
    expect(applyCspHashes(promoted, ["'sha256-a='"])).toBe(
      headers.replace(
        "Report-Only: script-src 'self' https://cdn.example",
        "Report-Only: script-src 'self' 'sha256-a=' https://cdn.example",
      ),
    );
    expect(() => applyCspHashes("  Content-Security-Policy-Report-Only: script-src 'self'", ["'sha256-a='"], { promote: true })).toThrow();
  });
});

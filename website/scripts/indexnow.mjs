#!/usr/bin/env node
/**
 * indexnow.mjs — IndexNow ping for kasir.mu (Bing/Yandex/Naver/Seznam…).
 *
 * The key is PUBLIC BY DESIGN: IndexNow proves host ownership by fetching
 * https://kasir.mu/<key>.txt and comparing it with the key in the ping, so
 * the key file lives in public/ and ships in dist/ like robots.txt. It is
 * not a credential; rotating it means replacing that one file (the script
 * discovers it, nothing else names the key).
 *
 * DRY-RUN BY DEFAULT. Without --submit this prints what WOULD be sent and
 * touches no network — a deploy must never ping search engines as a side
 * effect nobody opted into. The deploy script runs the dry-run after
 * verify and only submits when INDEXNOW_SUBMIT=1.
 *
 * URLs come from the built sitemap (dist/sitemap-*.xml), the same set the
 * site submits to Google, so the two channels cannot disagree about what
 * exists. --since-days N keeps only URLs whose sitemap <lastmod> is within
 * N days: IndexNow is for changed URLs, and re-pinging all ~140 on every
 * deploy trains engines to ignore the signal (the same reason sitemap
 * lastmod is a real content date, never build time).
 *
 * Usage:
 *   node scripts/indexnow.mjs [--dist dist] [--since-days 7]
 *   node scripts/indexnow.mjs --submit [--since-days 7]
 *   node scripts/indexnow.mjs --self-test
 */
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { invokedAsMain } from '../../scripts/lib/entry-point.mjs';

export const HOST = 'kasir.mu';
export const ENDPOINT = 'https://api.indexnow.org/indexnow';
const KEY_FILE_RE = /^([a-f0-9]{32})\.txt$/;
const MAX_URLS_PER_POST = 10_000; // protocol cap

/**
 * The IndexNow key from a directory listing + file reader: exactly one
 * <32-hex>.txt whose contents are the key itself. Anything else is a
 * problem list, not a guess — two key files or a mismatched body means
 * ownership proof would fail at the engine, silently.
 */
export function keyFromFiles(names, read) {
  const candidates = names.filter((n) => KEY_FILE_RE.test(n));
  if (candidates.length !== 1) {
    return { problems: [`expected exactly one IndexNow key file (<32-hex>.txt), found ${candidates.length}`] };
  }
  const key = KEY_FILE_RE.exec(candidates[0])[1];
  if (read(candidates[0]).trim() !== key) {
    return { problems: [`${candidates[0]} contents do not match its filename key`] };
  }
  return { key, problems: [] };
}

/** {loc, lastmod} entries from sitemap XML text. */
export function parseSitemap(xml) {
  const entries = [];
  for (const block of xml.matchAll(/<url>([\s\S]*?)<\/url>/g)) {
    const loc = /<loc>([^<]+)<\/loc>/.exec(block[1])?.[1]?.trim();
    if (!loc) continue;
    const lastmod = /<lastmod>([^<]+)<\/lastmod>/.exec(block[1])?.[1]?.trim();
    entries.push({ loc, lastmod });
  }
  return entries;
}

/**
 * The URL list to ping: own-host https only (a foreign or http loc in the
 * sitemap is a sitemap bug, and IndexNow rejects the whole batch for one),
 * deduplicated, optionally lastmod-filtered. URLs with no lastmod are
 * dropped by the filter rather than assumed fresh.
 */
export function selectUrls(entries, { sinceDays, now = new Date() } = {}) {
  const cutoff = sinceDays == null ? null : now.getTime() - sinceDays * 86_400_000;
  const seen = new Set();
  const urls = [];
  for (const { loc, lastmod } of entries) {
    let url;
    try { url = new URL(loc); } catch { continue; }
    if (url.protocol !== 'https:' || url.host !== HOST) continue;
    if (cutoff != null) {
      const t = lastmod ? Date.parse(lastmod) : NaN;
      if (!(t >= cutoff)) continue;
    }
    if (seen.has(loc)) continue;
    seen.add(loc);
    urls.push(loc);
  }
  return urls;
}

/** IndexNow POST bodies, chunked at the protocol cap. */
export function payloads(key, urls) {
  const out = [];
  for (let i = 0; i < urls.length; i += MAX_URLS_PER_POST) {
    out.push({
      host: HOST,
      key,
      keyLocation: `https://${HOST}/${key}.txt`,
      urlList: urls.slice(i, i + MAX_URLS_PER_POST),
    });
  }
  return out;
}

function selfTest() {
  let pass = 0, fail = 0;
  const want = (name, cond) => { cond ? pass++ : (fail++, console.log(`FAIL ${name}`)); };
  const key = 'a'.repeat(32);
  want('key ok', keyFromFiles([`${key}.txt`, 'robots.txt'], () => key).key === key);
  want('key missing', keyFromFiles(['robots.txt'], () => '').problems.length === 1);
  want('key doubled', keyFromFiles([`${key}.txt`, `${'b'.repeat(32)}.txt`], () => key).problems.length === 1);
  want('key body mismatch', keyFromFiles([`${key}.txt`], () => 'nope').problems.length === 1);
  const xml = '<urlset><url><loc>https://kasir.mu/en/</loc><lastmod>2026-12-26</lastmod></url>' +
    '<url><loc>https://kasir.mu/en/</loc></url>' +
    '<url><loc>https://evil.example/x</loc><lastmod>2026-12-26</lastmod></url>' +
    '<url><loc>http://kasir.mu/id/</loc><lastmod>2026-12-26</lastmod></url></urlset>';
  const entries = parseSitemap(xml);
  want('parse', entries.length === 4 && entries[0].lastmod === '2026-12-26');
  want('select own-host dedupe', selectUrls(entries).length === 1);
  const now = new Date('2026-12-26T12:00:00Z');
  want('since keeps fresh', selectUrls(entries, { sinceDays: 7, now }).length === 1);
  want('since drops stale', selectUrls(
    [{ loc: 'https://kasir.mu/en/', lastmod: '2026-01-01' }], { sinceDays: 7, now }).length === 0);
  want('since drops no-lastmod', selectUrls(
    [{ loc: 'https://kasir.mu/en/' }], { sinceDays: 7, now }).length === 0);
  const p = payloads(key, ['https://kasir.mu/en/']);
  want('payload shape', p.length === 1 && p[0].host === HOST &&
    p[0].keyLocation === `https://${HOST}/${key}.txt` && p[0].urlList.length === 1);
  want('payload empty', payloads(key, []).length === 0);
  console.log(`indexnow self-test: ${pass} passed, ${fail} failed`);
  return fail ? 1 : 0;
}

function parseArgs(argv) {
  const arg = (name) => { const i = argv.indexOf(name); return i >= 0 ? argv[i + 1] : undefined; };
  const sinceRaw = arg('--since-days');
  return {
    submit: argv.includes('--submit'),
    dist: arg('--dist') ?? 'dist',
    sinceRaw,
    sinceDays: sinceRaw == null ? undefined : Number(sinceRaw),
  };
}

async function submitPayloads(bodies) {
  for (const body of bodies) {
    const res = await fetch(ENDPOINT, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json; charset=utf-8' },
      body: JSON.stringify(body),
      signal: AbortSignal.timeout(15_000),
    });
    // 200 accepted, 202 accepted-pending-key-validation; anything else is
    // a real refusal (400/403/422/429) the caller should see.
    console.log(`indexnow: POST ${body.urlList.length} URL(s) -> ${res.status}`);
    if (res.status !== 200 && res.status !== 202) return 1;
  }
  return 0;
}

async function main(argv) {
  if (argv.includes('--self-test')) return selfTest();
  const { submit, dist, sinceRaw, sinceDays } = parseArgs(argv);
  if (sinceDays !== undefined && !(sinceDays >= 0)) {
    console.error(`indexnow: --since-days must be a non-negative number, got ${sinceRaw}`);
    return 1;
  }
  // Key proof must exist in the DEPLOYED tree, not just public/: pinging
  // before the key file is live fails ownership at the engine.
  const { key, problems } = keyFromFiles(
    existsSync(dist) ? readdirSync(dist) : [],
    (n) => readFileSync(join(dist, n), 'utf8'),
  );
  if (problems.length) { problems.forEach((p) => console.error(`indexnow: ${p} (in ${dist}/)`)); return 1; }
  const sitemaps = readdirSync(dist).filter((f) => /^sitemap-\d+\.xml$/.test(f));
  if (!sitemaps.length) { console.error(`indexnow: no sitemap-*.xml in ${dist}/ — build first`); return 1; }
  const entries = sitemaps.flatMap((f) => parseSitemap(readFileSync(join(dist, f), 'utf8')));
  const urls = selectUrls(entries, { sinceDays });
  const bodies = payloads(key, urls);
  console.log(`indexnow: ${urls.length} URL(s) from ${entries.length} sitemap entries` +
    (sinceDays != null ? ` (lastmod within ${sinceDays}d)` : '') +
    `, key ${key.slice(0, 8)}…, ${submit ? 'SUBMITTING' : 'dry-run (pass --submit to ping)'}`);
  urls.slice(0, 5).forEach((u) => console.log(`  ${u}`));
  if (urls.length > 5) console.log(`  … and ${urls.length - 5} more`);
  if (!submit || !urls.length) return 0;
  return submitPayloads(bodies);
}

if (invokedAsMain(process.argv[1], import.meta.url)) {
  main(process.argv.slice(2)).then((code) => { process.exitCode = code; });
}

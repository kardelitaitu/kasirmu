import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';
import { HOST, keyFromFiles, parseSitemap, payloads, selectUrls } from '../../scripts/indexnow.mjs';

/**
 * IndexNow pins. The key is public by design (ownership is proven by
 * fetching https://kasir.mu/<key>.txt), so the failure mode is not
 * secrecy but drift: key file deleted/renamed/doubled, or its body no
 * longer matching its name, and every ping silently fails ownership.
 */
const PUBLIC = join(import.meta.dirname, '..', '..', 'public');

describe('indexnow key file', () => {
  it('exactly one key file in public/, body matching filename', () => {
    const { key, problems } = keyFromFiles(readdirSync(PUBLIC), (n: string) =>
      readFileSync(join(PUBLIC, n), 'utf8'),
    );
    expect(problems).toEqual([]);
    expect(key).toMatch(/^[a-f0-9]{32}$/);
  });

  it('_headers noindexes the key file like llms.txt', () => {
    const { key } = keyFromFiles(readdirSync(PUBLIC), (n: string) => readFileSync(join(PUBLIC, n), 'utf8'));
    const headers = readFileSync(join(PUBLIC, '_headers'), 'utf8');
    expect(headers).toContain(`/${key}.txt\n  X-Robots-Tag: noindex`);
  });
});

describe('indexnow selection', () => {
  it('pings own-host https URLs only, deduplicated', () => {
    const entries = parseSitemap(
      '<url><loc>https://kasir.mu/en/</loc></url>' +
        '<url><loc>https://kasir.mu/en/</loc></url>' +
        '<url><loc>https://example.com/</loc></url>',
    );
    expect(selectUrls(entries)).toEqual(['https://kasir.mu/en/']);
  });

  it('payload names host, key and keyLocation on the same host', () => {
    const [body] = payloads('a'.repeat(32), ['https://kasir.mu/en/']);
    expect(body.host).toBe(HOST);
    expect(body.keyLocation).toBe(`https://${HOST}/${'a'.repeat(32)}.txt`);
  });
});

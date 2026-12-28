import { describe, it, expect, vi, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import worker from '../../worker';

// Upstream redirects are never followed: most Worker fetches carry a
// Bearer secret, a request body, or a secret URL, and replaying any of
// those at a redirect target the upstream chose is a credential/body
// leak. A 3xx is an upstream failure, answered in each route's existing
// error shape — proxies must not relay its Location or body either.
const env = {
  ASSETS: { fetch: vi.fn(async (_req: Request) => new Response('static')) },
  LICENSE_API_URL: 'https://license.kasir.mu',
  CONTACT_WEBHOOK_URL: 'https://discord.com/api/webhooks/webhook-secret',
  NF_API_KEY: 'nf-secret',
  CF_API_KEY: 'cf-secret',
  CLOUDFLARE_ACCOUNT_ID: 'acct-1',
};
const H = { 'Content-Type': 'application/json', Origin: 'https://kasir.mu', 'Sec-Fetch-Site': 'same-origin', 'X-Oz-Bff': '1' };

type Call = [string, RequestInit | undefined];
function stubFetch(handler: (url: string) => Response): Call[] {
  const calls: Call[] = [];
  global.fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push([String(input), init]);
    return handler(String(input));
  }) as never;
  return calls;
}
const redirectRes = (status = 302) => new Response('upstream-secret-body', {
  status,
  headers: { Location: 'https://evil.example/steal', 'Retry-After': '9' },
});
function expectManual(calls: Call[]) {
  expect(calls.length).toBeGreaterThan(0);
  for (const [url, init] of calls) expect(init?.redirect, url).toBe('manual');
}
async function expectNoRelay(res: Response) {
  expect(res.headers.get('Location')).toBeNull();
  const text = await res.text();
  expect(text).not.toContain('evil.example');
  expect(text).not.toContain('upstream-secret-body');
  return text;
}

describe('Cloudflare Worker — upstream redirects', () => {
  beforeEach(() => vi.restoreAllMocks());

  it('census: every outbound fetch in worker.ts is manual, none follows', () => {
    const src = readFileSync(new URL('../../worker.ts', import.meta.url), 'utf-8');
    expect(src.match(/\bawait fetch\(/g)).toHaveLength(13);
    expect(src.match(/redirect: 'manual'/g)).toHaveLength(13);
    expect(src).not.toContain("redirect: 'follow'");
  });

  it('session validation: 3xx from the licence server is not an accepted session', async () => {
    const calls = stubFetch(() => redirectRes());
    const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/nf-status', {
      headers: { Cookie: 'kasirmu_session=tok' },
    }), env);
    expect(res.status).toBe(401);
    expect(await res.json()).toEqual({ error: 'not signed in' });
    expect(calls).toHaveLength(1);
    expectManual(calls);
  });

  it('exchange: 3xx mints no cookie and lands on the failure redirect', async () => {
    const calls = stubFetch(() => redirectRes(307));
    const res = await worker.fetch(
      new Request(`https://kasir.mu/en/account/?code=${'a'.repeat(48)}`), env);
    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
    expect(res.headers.getSetCookie()).toHaveLength(0);
    expectManual(calls);
  });

  it('session probe: 3xx keeps the fail-open-on-presence shape, email null', async () => {
    const calls = stubFetch(() => redirectRes());
    const res = await worker.fetch(new Request('https://kasir.mu/__oz/session', {
      headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
    }), env);
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ signedIn: true, email: null, token: 'tok' });
    expectManual(calls);
  });

  it('admin logout: 3xx revocation is a 502 and keeps the cookie for retry', async () => {
    const calls = stubFetch(() => redirectRes());
    const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/logout', {
      method: 'POST',
      headers: { Origin: 'https://admin.kasir.mu', 'Sec-Fetch-Site': 'same-origin', Cookie: 'kasirmu_session=tok' },
    }), env);
    expect(res.status).toBe(502);
    expect(JSON.parse(await expectNoRelay(res))).toEqual({ error: 'logout failed' });
    expect(res.headers.getSetCookie()).toHaveLength(0);
    expectManual(calls);
  });

  it.each([
    ['BFF mint', () => new Request('https://kasir.mu/__oz/auth/login', {
      method: 'POST', headers: H, body: JSON.stringify({ email: 'a@b.co', password: 'x' }),
    }), 'license api unreachable'],
    ['BFF api', () => new Request('https://kasir.mu/__oz/api/web/me', {
      headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
    }), 'license api unreachable'],
    ['enterprise trial', () => new Request('https://kasir.mu/__oz/enterprise-trial', {
      method: 'POST', headers: H,
      body: JSON.stringify({ approval_code: 'ENT-VALID-01', email: 'a@b.co' }),
    }), 'enterprise trial unavailable'],
  ])('%s: 3xx is a 502, Location/body/Retry-After never relayed', async (_name, mkReq, error) => {
    const calls = stubFetch(() => redirectRes(307));
    const res = await worker.fetch(mkReq(), env);
    expect(res.status).toBe(502);
    expect(JSON.parse(await expectNoRelay(res))).toEqual({ error });
    expect(res.headers.get('Retry-After')).toBeNull();
    expect(res.headers.getSetCookie()).toHaveLength(0);
    expectManual(calls);
  });

  it('admin proxy: 3xx is a 502, Location/body never relayed', async () => {
    const calls = stubFetch(() => redirectRes(308));
    const res = await worker.fetch(new Request('https://admin.kasir.mu/api/v1/admin/tenants', {
      headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
    }), env);
    expect(res.status).toBe(502);
    expect(JSON.parse(await expectNoRelay(res))).toEqual({ error: 'license api unreachable' });
    expect(res.headers.getSetCookie()).toHaveLength(0);
    expectManual(calls);
  });

  it.each([
    ['/__oz/nf-logs', 'Northflank'],
    ['/__oz/cf-deploys', 'Cloudflare'],
    ['/__oz/nf-status', 'Northflank'],
    ['/__oz/worker-logs', 'Cloudflare'],
    ['/__oz/traffic', 'Cloudflare'],
  ])('health %s: provider 3xx is the 502 health shape', async (path, provider) => {
    const calls = stubFetch((url) => url.includes('/api/v1/admin/tenants')
      ? new Response('{}', { status: 200 })
      : redirectRes());
    const res = await worker.fetch(new Request(`https://admin.kasir.mu${path}`, {
      headers: { Cookie: 'kasirmu_session=tok' },
    }), env);
    expect(res.status).toBe(502);
    expect(JSON.parse(await expectNoRelay(res))).toEqual({ ok: false, error: `${provider} responded 302` });
    expect(calls).toHaveLength(2);
    expectManual(calls);
  });

  it('uptime probe: 3xx is a down check in the existing shape', async () => {
    const calls = stubFetch((url) => url.includes('/api/v1/admin/tenants')
      ? new Response('{}', { status: 200 })
      : redirectRes());
    const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/uptime', {
      headers: { Cookie: 'kasirmu_session=tok' },
    }), env);
    expect(res.status).toBe(200);
    const body = await res.json() as { ok: boolean; checks: Array<Record<string, unknown>> };
    expect(body.ok).toBe(true);
    expect(body.checks).toHaveLength(1);
    expect(body.checks[0]).toMatchObject({
      name: 'license api', up: false, status: 302, error: 'HTTP 302', vantage: 'edge',
    });
    expectManual(calls);
  });

  it('contact webhook: 3xx is the 502 Discord shape, never followed', async () => {
    const calls = stubFetch(() => redirectRes(307));
    const res = await worker.fetch(new Request('https://kasir.mu/api/contact', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Origin: 'https://kasir.mu' },
      body: JSON.stringify({ name: 'Bob', email: 'bob@example.com', message: 'hi' }),
    }), env);
    expect(res.status).toBe(502);
    expect(JSON.parse(await expectNoRelay(res))).toEqual({ error: 'Discord send failed' });
    expectManual(calls);
  });
});

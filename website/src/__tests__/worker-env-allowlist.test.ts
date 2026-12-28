import { describe, it, expect, vi, beforeEach } from 'vitest';
import worker from '../../worker';

// Env base-URL allowlists: LICENSE_API_URL / CONTACT_WEBHOOK_URL are
// operator-set, but every fetch they steer carries a session Bearer
// (licence) or support-form PII (Discord). A typo'd or tampered value
// must fail closed in-worker, never fetch the named host.
const LICENSE = 'https://license.kasir.mu';
const WEBHOOK = 'https://discord.com/api/webhooks/123456789/abcDEF-123_xyz';
const H = {
  'Content-Type': 'application/json',
  Origin: 'https://kasir.mu',
  'Sec-Fetch-Site': 'same-origin',
  'X-Oz-Bff': '1',
};

function envWith(over: Record<string, string | undefined> = {}) {
  return {
    ASSETS: { fetch: vi.fn(async (_req: Request) => new Response('static')) },
    LICENSE_API_URL: LICENSE as string | undefined,
    CONTACT_WEBHOOK_URL: WEBHOOK as string | undefined,
    NF_API_KEY: 'nf-test-key',
    ...over,
  };
}
type Env = ReturnType<typeof envWith>;
type Call = [string, RequestInit | undefined];

function stubFetch(body: unknown = { ok: true }): Call[] {
  const calls: Call[] = [];
  global.fetch = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push([String(input), init]);
    return new Response(JSON.stringify(body), {
      status: 200,
      headers: { 'Content-Type': 'application/json' },
    });
  }) as never;
  return calls;
}

async function runtimeConfig(env: Env) {
  const res = await worker.fetch(new Request('https://kasir.mu/__oz/runtime-config.js'), env);
  expect(res.status).toBe(200);
  const text = await res.text();
  return JSON.parse(
    text.slice('window.__OZ_CONFIG__='.length, text.indexOf(';window')),
  ) as { licenseApiUrl: string | null; contactEndpoint: string | null };
}

const bffLogin = (env: Env) => worker.fetch(new Request('https://kasir.mu/__oz/auth/login', {
  method: 'POST',
  headers: H,
  body: JSON.stringify({ email: 'a@b.co', password: 'x' }),
}), env);

const contact = (env: Env) => worker.fetch(new Request('https://kasir.mu/api/contact', {
  method: 'POST',
  headers: { 'Content-Type': 'application/json', Origin: 'https://kasir.mu' },
  body: JSON.stringify({ name: 'Bob', email: 'bob@example.com', message: 'hi' }),
}), env);

describe('Cloudflare Worker — env base-URL allowlists', () => {
  beforeEach(() => vi.restoreAllMocks());

  describe('LICENSE_API_URL', () => {
    it.each([
      'https://evil.example',
      'http://license.kasir.mu',
      'https://license.test.kasir.mu',
      'https://license.kasir.mu.evil.example',
      'https://license.kasir.mu.',
      'https://user@license.kasir.mu',
      'https://license.kasir.mu:443',
      'https://license.kasir.mu:8443',
      'https://license.kasir.mu/api',
      'https://license.kasir.mu//',
      'https://license.kasir.mu?x=1',
      'https://license.kasir.mu#frag',
      'https://LICENSE.KASIR.MU',
      ' https://license.kasir.mu',
      'https://license.kasir.mu ',
      '//license.kasir.mu',
      '',
    ])('refuses %j: runtime-config null, BFF 502, no fetch', async (value) => {
      const calls = stubFetch({ token: 'tok' });
      const env = envWith({ LICENSE_API_URL: value });
      expect(await runtimeConfig(env)).toEqual({
        licenseApiUrl: null,
        contactEndpoint: '/api/contact',
      });
      const res = await bffLogin(env);
      expect(res.status).toBe(502);
      expect(await res.json()).toEqual({ error: 'license api unreachable' });
      expect(calls).toHaveLength(0);
    });

    it('unset falls back to the canonical origin for fetches, runtime-config stays null', async () => {
      const calls = stubFetch({ token: 'tok' });
      const env = envWith({ LICENSE_API_URL: undefined });
      // Unset is the documented "no runtime override" state: page JS
      // falls back to the build-time URL, so runtime-config sends null
      // even though Worker fetches use the canonical default.
      expect((await runtimeConfig(env)).licenseApiUrl).toBeNull();
      const res = await bffLogin(env);
      expect(res.status).toBe(200);
      expect(calls).toHaveLength(1);
      expect(calls[0][0]).toBe(`${LICENSE}/api/v1/web/login`);
      expect(calls[0][1]?.redirect).toBe('manual');
    });

    it.each([LICENSE, `${LICENSE}/`])(
      'accepts %j, normalised to the bare origin',
      async (value) => {
        const calls = stubFetch({ token: 'tok' });
        const env = envWith({ LICENSE_API_URL: value });
        expect((await runtimeConfig(env)).licenseApiUrl).toBe(LICENSE);
        const res = await bffLogin(env);
        expect(res.status).toBe(200);
        expect(calls.map(([url]) => url)).toEqual([`${LICENSE}/api/v1/web/login`]);
        expect(calls[0][1]?.redirect).toBe('manual');
      },
    );

    // Every licence fetch door fails closed on a refused base URL:
    // no fetch at all, and the route's existing closed/error shape.
    const evil = () => envWith({ LICENSE_API_URL: 'https://evil.example' });

    it('privileged routes: session check refuses without fetching', async () => {
      const calls = stubFetch();
      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/nf-status', {
        headers: { Cookie: 'kasirmu_session=tok' },
      }), evil());
      expect(res.status).toBe(401);
      expect(await res.json()).toEqual({ error: 'not signed in' });
      expect(calls).toHaveLength(0);
    });

    it('exchange: failure redirect, no cookie minted, no fetch', async () => {
      const calls = stubFetch({ token: 'tok' });
      const res = await worker.fetch(
        new Request(`https://kasir.mu/en/account/?code=${'a'.repeat(48)}`), evil());
      expect(res.status).toBe(302);
      expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
      expect(res.headers.getSetCookie()).toHaveLength(0);
      expect(calls).toHaveLength(0);
    });

    it('session probe: signed-out shape, token withheld, cookie kept for repair', async () => {
      const calls = stubFetch({ email: 'a@b.co', expires_at: 'x', absolute_expires_at: 'y' });
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
      }), evil());
      expect(res.status).toBe(200);
      expect(await res.json()).toEqual({ signedIn: false, email: null, token: null });
      // The session cookie itself is not expired: fixing the env value
      // restores the session instead of signing everyone out.
      const cookies = res.headers.getSetCookie().join('\n');
      expect(cookies).not.toContain('kasirmu_session=;');
      expect(cookies).toContain('oz_signed_in=;');
      expect(calls).toHaveLength(0);
    });

    it('admin logout: strict revocation is a 502 and keeps the cookie', async () => {
      const calls = stubFetch();
      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/logout', {
        method: 'POST',
        headers: {
          Origin: 'https://admin.kasir.mu',
          'Sec-Fetch-Site': 'same-origin',
          Cookie: 'kasirmu_session=tok',
        },
      }), evil());
      expect(res.status).toBe(502);
      expect(await res.json()).toEqual({ error: 'logout failed' });
      expect(res.headers.getSetCookie()).toHaveLength(0);
      expect(calls).toHaveLength(0);
    });

    it('marketing logout: local clear still happens, nothing is sent upstream', async () => {
      const calls = stubFetch();
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/logout', {
        method: 'POST',
        headers: {
          Origin: 'https://kasir.mu',
          'Sec-Fetch-Site': 'same-origin',
          Cookie: 'kasirmu_session=tok',
        },
      }), evil());
      expect(res.status).toBe(302);
      expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
      expect(res.headers.getSetCookie().join('\n')).toContain('kasirmu_session=;');
      expect(calls).toHaveLength(0);
    });

    it('BFF api proxy: 502 without fetching', async () => {
      const calls = stubFetch({ email: 'a@b.co' });
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/api/web/me', {
        headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
      }), evil());
      expect(res.status).toBe(502);
      expect(await res.json()).toEqual({ error: 'license api unreachable' });
      expect(calls).toHaveLength(0);
    });

    it('enterprise trial: 502 trial shape without fetching', async () => {
      const calls = stubFetch({ license_key: 'ENT-KEY' });
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/enterprise-trial', {
        method: 'POST',
        headers: H,
        body: JSON.stringify({ approval_code: 'ENT-VALID-01', email: 'a@b.co' }),
      }), evil());
      expect(res.status).toBe(502);
      expect(await res.json()).toEqual({ error: 'enterprise trial unavailable' });
      expect(calls).toHaveLength(0);
    });

    it('admin api proxy: 502 without fetching', async () => {
      const calls = stubFetch();
      const res = await worker.fetch(
        new Request('https://admin.kasir.mu/api/v1/admin/tenants?perPage=1', {
          headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
        }), evil());
      expect(res.status).toBe(502);
      expect(await res.json()).toEqual({ error: 'license api unreachable' });
      expect(calls).toHaveLength(0);
    });
  });

  describe('CONTACT_WEBHOOK_URL', () => {
    it.each([
      'https://discord.test/webhook-secret',
      'http://discord.com/api/webhooks/123/token',
      'https://evil.example/api/webhooks/123/token',
      'https://discord.com.evil.example/api/webhooks/123/token',
      'https://canary.discord.com/api/webhooks/123/token',
      'https://discordapp.com/api/webhooks/123/token',
      'https://user@discord.com/api/webhooks/123/token',
      'https://discord.com:443/api/webhooks/123/token',
      'https://discord.com:8443/api/webhooks/123/token',
      'https://discord.com/api/webhooks/123/token?wait=true',
      'https://discord.com/api/webhooks/123/token#frag',
      'https://discord.com/api/webhooks/',
      'https://discord.com/api/webhooks',
      'https://discord.com/api/webhook/123/token',
      'https://discord.com/other/123/token',
      'https://discord.com/api/webhooks/123/token/extra',
      'https://discord.com/api/webhooks/123//token',
      'https://discord.com/api/webhooks/123/token/',
      'https://discord.com/api/webhooks/..%2f..',
      '',
    ])('refuses %j: contactEndpoint null, contact 503, no fetch', async (value) => {
      const calls = stubFetch();
      const env = envWith({ CONTACT_WEBHOOK_URL: value });
      expect(await runtimeConfig(env)).toEqual({
        licenseApiUrl: LICENSE,
        contactEndpoint: null,
      });
      const res = await contact(env);
      expect(res.status).toBe(503);
      expect(await res.json()).toEqual({ error: 'Webhook not configured' });
      expect(calls).toHaveLength(0);
    });

    it.each([
      'https://discord.com/api/webhooks/mock',
      WEBHOOK,
    ])('accepts %j and posts to it verbatim, redirect manual', async (value) => {
      const calls = stubFetch();
      const env = envWith({ CONTACT_WEBHOOK_URL: value });
      expect((await runtimeConfig(env)).contactEndpoint).toBe('/api/contact');
      const res = await contact(env);
      expect(res.status).toBe(200);
      expect(await res.json()).toEqual({ ok: true });
      expect(calls).toHaveLength(1);
      expect(calls[0][0]).toBe(value);
      expect(calls[0][1]?.method).toBe('POST');
      expect(calls[0][1]?.redirect).toBe('manual');
    });
  });
});

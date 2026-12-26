import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import worker from '../../worker';

/** The inline pre-paint script's side of the hint-cookie contract. */
const HEADER_SRC = readFileSync(new URL('../components/Header.astro', import.meta.url), 'utf-8');

// Split from worker.test.ts for the size ratchet.
describe('Cloudflare Worker — session & hardening', () => {
  const mockEnv = {
    ASSETS: {
      fetch: vi.fn(async (_req: Request) => new Response('static asset')),
    },
    LICENSE_API_URL: 'https://license.test.kasir.mu',
    CONTACT_WEBHOOK_URL: 'https://discord.com/api/webhooks/mock',
  };

  beforeEach(() => {
    vi.restoreAllMocks();
  });

  // WEB-COOKIEAUTH-01: cookie existence is not a session — secret-relaying
  // routes must validate the token at the licence server (live 2026-12-10).

  describe('session validation on the privileged /__oz routes', () => {
    const SECRET_RELAY_PATHS = [
      '/__oz/nf-logs',
      '/__oz/cf-deploys',
      '/__oz/nf-status',
      '/__oz/uptime',
      '/__oz/worker-logs',
      '/__oz/traffic',
    ];

    afterEach(() => {
      vi.unstubAllGlobals();
    });

    it('rejects a fabricated cookie on every secret-relaying route without touching upstream', async () => {
      for (const path of SECRET_RELAY_PATHS) {
        // The license server says no; the upstream providers would say yes if
        // they were ever called (they are mocked 200 below).
        const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
          const url = String(input);
          if (url === 'https://license.test.kasir.mu/api/v1/admin/tenants?perPage=1') {
            return new Response(JSON.stringify({ error: 'unauthorized' }), { status: 401 });
          }
          return new Response(JSON.stringify({ ok: true, data: [] }), { status: 200 });
        });
        vi.stubGlobal('fetch', fetchMock);

        const res = await worker.fetch(new Request(`https://admin.kasir.mu${path}`, {
          headers: { Cookie: 'kasirmu_session=probe-not-a-real-token' },
        }), { ...mockEnv, NF_API_KEY: 'nf-key', CF_API_KEY: 'cf-key' });

        expect(res.status, path).toBe(401);
        expect(await res.json(), path).toEqual({ error: 'not signed in' });
        // Exactly one outbound call — the session check — and no upstream relay.
        expect(fetchMock.mock.calls.length, path).toBe(1);
        expect(String(fetchMock.mock.calls[0][0]), path).toBe('https://license.test.kasir.mu/api/v1/admin/tenants?perPage=1');
        const init = fetchMock.mock.calls[0][1] as RequestInit;
        expect((init.headers as Record<string, string>).Authorization, path).toBe('Bearer probe-not-a-real-token');
      }
    });

    it('relays to the provider when the license server accepts the session', async () => {
      const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = String(input);
        if (url === 'https://license.test.kasir.mu/api/v1/admin/tenants?perPage=1') {
          return new Response(JSON.stringify({ tenant: { id: 'tenant-1' } }), { status: 200 });
        }
        return new Response(JSON.stringify({ data: [] }), { status: 200 });
      });
      vi.stubGlobal('fetch', fetchMock);

      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/nf-status', {
        headers: { Cookie: 'kasirmu_session=real.jwt.token' },
      }), { ...mockEnv, NF_API_KEY: 'nf-key' });

      expect(res.status).toBe(200);
      const urls = fetchMock.mock.calls.map((c) => String(c[0]));
      expect(urls).toEqual([
        'https://license.test.kasir.mu/api/v1/admin/tenants?perPage=1',
        'https://api.northflank.com/v1/projects/oz-pos/services/cloud',
      ]);
      const upstreamInit = fetchMock.mock.calls[1][1] as RequestInit;
      expect((upstreamInit.headers as Record<string, string>).Authorization).toBe('Bearer nf-key');
    });

    it('rejects a valid customer session that is not admin-authorized', async () => {
      const fetchMock = vi.fn(async (input: RequestInfo | URL) => {
        const url = String(input);
        if (url.includes('/api/v1/admin/tenants')) return new Response('{}', { status: 403 });
        return new Response(JSON.stringify({ ok: true }), { status: 200 });
      });
      vi.stubGlobal('fetch', fetchMock);
      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/nf-logs', {
        headers: { Cookie: 'kasirmu_session=customer.jwt.token' },
      }), { ...mockEnv, NF_API_KEY: 'nf-test-key' });
      expect(res.status).toBe(401);
      expect(fetchMock.mock.calls.length).toBe(1);
    });

    it('fails closed when the session check cannot reach the license server', async () => {
      const fetchMock = vi.fn(async () => {
        throw new Error('network down');
      });
      vi.stubGlobal('fetch', fetchMock);

      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/traffic', {
        headers: { Cookie: 'kasirmu_session=real.jwt.token' },
      }), { ...mockEnv, CF_API_KEY: 'cf-key' });

      expect(res.status).toBe(401);
      expect(fetchMock.mock.calls.length).toBe(1);
    });

    it('rejects a missing cookie without asking the license server', async () => {
      const fetchMock = vi.fn();
      vi.stubGlobal('fetch', fetchMock);

      const res = await worker.fetch(new Request('https://admin.kasir.mu/__oz/nf-status'), {
        ...mockEnv, NF_API_KEY: 'nf-key',
      });

      expect(res.status).toBe(401);
      expect(fetchMock).not.toHaveBeenCalled();
    });
  });

  // ── Signed-in hint cookie ─────────────────────────────────────────
  //
  // The session cookie is httpOnly, so the page cannot read it and the header
  // shipped the signed-out label until a round trip corrected it (measured
  // 2026-10-11: ~150-200ms on the first view of a session). The Worker
  // maintains a JS-readable boolean — no token — that an inline script in
  // Header.astro reads before the first paint.

  describe('signed-in hint cookie', () => {
    const hintName = /const SIGNED_IN_COOKIE = '([^']+)'/.exec(
      readFileSync(new URL('../../worker.ts', import.meta.url), 'utf-8'),
    )?.[1];

    it('is named in worker.ts and spelled identically in Header.astro', () => {
      // Two spellings are unavoidable — an is:inline script cannot import —
      // so they are pinned to each other instead of banned.
      expect(hintName).toBeTruthy();
      expect(HEADER_SRC).toContain(hintName as string);
    });

    it('is set to 1 by /__oz/session when a session cookie is present', async () => {
      global.fetch = vi.fn(async () => new Response(JSON.stringify({ email: 'a@b.co', expires_at: 'x', absolute_expires_at: 'y' }), { status: 200 })) as never;
      const req = new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'kasirmu_session=abc123' },
      });
      const res = await worker.fetch(req, mockEnv);

      expect(res.status).toBe(200);
      expect(JSON.parse(await res.text())).toEqual({ signedIn: true, email: 'a@b.co', token: 'abc123' });
      const cookies = res.headers.get('Set-Cookie') ?? '';
      expect(cookies).toContain(`${hintName}=1`);
      expect(cookies).not.toContain('HttpOnly');
    });

    it('is expired by /__oz/session when there is no session', async () => {
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/session'), mockEnv);

      expect(JSON.parse(await res.text())).toEqual({ signedIn: false, email: null, token: null });
      const cookies = res.headers.get('Set-Cookie') ?? '';
      expect(cookies).toContain(`${hintName}=;`);
      expect(cookies).toContain('Max-Age=0');
    });

    it('is refreshed on every session probe, so existing sessions pick it up', async () => {
      // The point of setting it here rather than only at login: a visitor who
      // signed in before this shipped gets the flag on their next page view
      // instead of at their next login.
      global.fetch = vi.fn(async () => new Response(JSON.stringify({ email: 'a@b.co', expires_at: 'x', absolute_expires_at: 'y' }), { status: 200 })) as never;
      const legacy = new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'oz_session=legacy-token' },
      });
      const res = await worker.fetch(legacy, mockEnv);
      expect((res.headers.get('Set-Cookie') ?? '')).toContain(`${hintName}=1`);
    });

    it('is cleared by /__oz/logout alongside the session cookie', async () => {
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/logout', { method: 'POST' }), mockEnv);

      const cookies = res.headers.get('Set-Cookie') ?? '';
      expect(cookies).toContain('kasirmu_session=;');
      expect(cookies).toContain(`${hintName}=;`);
      expect(cookies).toContain('Max-Age=0');
    });

    it('clears both cookie scopes the marketing host ever wrote (WEB-COOKIESCOPE-01)', async () => {
      // Deployments before the fix minted the marketing session with
      // `Domain=kasir.mu`, and an apex-scoped cookie is ALSO sent to
      // admin.kasir.mu. The mint is now host-only, but a visitor who
      // logged in before the deploy and never logs out again keeps the
      // wide cookie for up to 30 days, so one logout must expire both.
      const res = await worker.fetch(
        new Request('https://kasir.mu/__oz/logout', { method: 'POST' }),
        mockEnv
      );

      const cookies = res.headers.get('Set-Cookie') ?? '';
      const scopes = cookies
        .split(', ')
        .filter((c) => c.startsWith('kasirmu_session='));
      expect(scopes.length).toBe(2);
      // One host-only clear (the scope minted now) and one apex-scoped
      // clear (the legacy scope the fix retired).
      expect(scopes.filter((c) => !c.includes('Domain=')).length).toBe(1);
      expect(scopes.filter((c) => c.includes('Domain=kasir.mu')).length).toBe(1);
      for (const c of scopes) expect(c).toContain('Max-Age=0');
    });
    it('carries no token — only the boolean', async () => {
      global.fetch = vi.fn(async () => new Response(JSON.stringify({ email: 'a@b.co', expires_at: 'x', absolute_expires_at: 'y' }), { status: 200 })) as never;
      const req = new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'kasirmu_session=SUPER-SECRET-TOKEN' },
      });
      const res = await worker.fetch(req, mockEnv);

      expect(res.headers.get('Set-Cookie') ?? '').not.toContain('SUPER-SECRET-TOKEN');
    });
  });

  describe('worker hardening (timeouts, assets failure, contact validation)', () => {
    const contactReq = (body: unknown, headers: Record<string, string> = {}) =>
      new Request('https://kasir.mu/api/contact', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Origin: 'https://kasir.mu', ...headers },
        body: typeof body === 'string' ? body : JSON.stringify(body),
      });
    const validContact = { name: 'Bob', email: 'bob@example.com', message: 'Hello!' };

    it('gives every outbound fetch a timeout signal (proxy, both exchanges, webhook)', async () => {
      const calls: Array<[string, RequestInit | undefined]> = [];
      global.fetch = vi.fn(async (input: string, init?: RequestInit) => {
        calls.push([String(input), init]);
        if (String(input).includes('exchange-consume')) {
          return { status: 200, ok: true, json: async () => ({ token: 't.jwt' }) } as Response;
        }
        return new Response(JSON.stringify({ ok: true }), { status: 200 });
      }) as typeof fetch;

      // Admin BFF proxy: admin/* only, Bearer injected from the cookie —
      // no cookie means 401 in-worker with no outbound fetch, so carry one
      // to exercise the proxy timeout. Login paths no longer proxy here;
      // they mint via /__oz/auth/* (timed in worker-bff.test.ts).
      await worker.fetch(new Request('https://admin.kasir.mu/api/v1/admin/tenants',
        { headers: { Cookie: 'kasirmu_session=t.jwt' } }), mockEnv);
      await worker.fetch(new Request('https://admin.kasir.mu/settings?code=abc'), mockEnv);
      await worker.fetch(
        new Request(`https://kasir.mu/en/account/?code=${'a'.repeat(48)}`),
        mockEnv,
      );
      await worker.fetch(contactReq(validContact), mockEnv);

      expect(calls.length).toBe(4);
      for (const [, init] of calls) {
        expect(init?.signal).toBeInstanceOf(AbortSignal);
      }
    });

    it('answers a controlled 502 when ASSETS.fetch throws on the marketing host', async () => {
      const env = {
        ...mockEnv,
        ASSETS: { fetch: vi.fn(async (_req: Request): Promise<Response> => { throw new Error('assets down'); }) },
      };
      const res = await worker.fetch(new Request('https://kasir.mu/en/'), env);
      expect(res.status).toBe(502);
      expect(res.headers.get('Cache-Control')).toContain('no-store');
    });

    it('answers a controlled 502 (strict CSP kept) when ASSETS.fetch throws on admin', async () => {
      const env = {
        ...mockEnv,
        ASSETS: { fetch: vi.fn(async (_req: Request): Promise<Response> => { throw new Error('assets down'); }) },
      };
      const res = await worker.fetch(
        new Request('https://admin.kasir.mu/', { headers: { Cookie: 'kasirmu_session=t.jwt' } }),
        env,
      );
      expect(res.status).toBe(502);
      expect(res.headers.get('Content-Security-Policy')).toContain("default-src 'none'");
      expect(res.headers.get('X-Robots-Tag')).toBe('noindex');
    });

    it('rejects an oversize contact body with 413 and never calls the webhook', async () => {
      global.fetch = vi.fn();
      const res = await worker.fetch(
        contactReq({ ...validContact, message: 'x'.repeat(20_000) }),
        mockEnv,
      );
      expect(res.status).toBe(413);
      expect(global.fetch).not.toHaveBeenCalled();
    });

    it('rejects a non-JSON contact body with 415 and never calls the webhook', async () => {
      global.fetch = vi.fn();
      const res = await worker.fetch(
        contactReq('name=Bob', { 'Content-Type': 'text/plain' }),
        mockEnv,
      );
      expect(res.status).toBe(415);
      expect(global.fetch).not.toHaveBeenCalled();
    });

    it.each([
      ['whitespace-only name', { ...validContact, name: '   ' }],
      ['non-string message', { ...validContact, message: 42 }],
      ['malformed email', { ...validContact, email: 'not-an-email' }],
      ['email with a newline', { ...validContact, email: 'bob@example.com\nBcc: x@y.z' }],
      ['name over the form cap', { ...validContact, name: 'n'.repeat(101) }],
      ['message over the form cap', { ...validContact, message: 'm'.repeat(2101) }],
    ])('rejects %s with 400 and never calls the webhook', async (_label, body) => {
      global.fetch = vi.fn();
      const res = await worker.fetch(contactReq(body), mockEnv);
      expect(res.status).toBe(400);
      expect(global.fetch).not.toHaveBeenCalled();
    });

    it('does not echo CORS for a disallowed origin', async () => {
      const res = await worker.fetch(
        new Request('https://kasir.mu/api/contact', {
          method: 'OPTIONS',
          headers: { Origin: 'https://evil.example' },
        }),
        mockEnv,
      );
      expect(res.headers.get('Access-Control-Allow-Origin')).toBeNull();
    });

    it('answers 502 (not 400) when the webhook itself is unreachable', async () => {
      global.fetch = vi.fn(async () => { throw new Error('discord down'); }) as typeof fetch;
      const res = await worker.fetch(contactReq(validContact), mockEnv);
      expect(res.status).toBe(502);
      const body = (await res.json()) as { error: string };
      expect(body.error).toBe('Discord send failed');
    });

    it('forwards a full-length form message intact, not truncated at 1024', async () => {
      let sentBody = '';
      global.fetch = vi.fn(async (_input: string, init?: RequestInit) => {
        sentBody = String(init?.body ?? '');
        return { ok: true, status: 200 } as Response;
      }) as typeof fetch;
      const message = 'm'.repeat(2000);
      const res = await worker.fetch(contactReq({ ...validContact, message }), mockEnv);
      expect(res.status).toBe(200);
      expect(sentBody).toContain(message);
    });

    it('session/logout semantics stay host-specific after dedupe', async () => {
      global.fetch = vi.fn(async () => new Response(JSON.stringify({ email: 'a@b.co', expires_at: 'x', absolute_expires_at: 'y' }), { status: 200 })) as never;
      const adminSession = await worker.fetch(
        new Request('https://admin.kasir.mu/__oz/session', {
          headers: { Cookie: 'kasirmu_session=t.jwt' },
        }),
        mockEnv,
      );
      // Admin never mints the JS-readable hint (marketing header only).
      expect(adminSession.headers.get('Set-Cookie')).toBeNull();

      const adminLogout = await worker.fetch(
        new Request('https://admin.kasir.mu/__oz/logout', { method: 'POST' }),
        mockEnv,
      );
      const clears = (adminLogout.headers.get('Set-Cookie') ?? '')
        .split(', ')
        .filter((c) => c.startsWith('kasirmu_session='));
      expect(clears.length).toBe(1);
      expect(clears[0]).toContain('Domain=admin.kasir.mu');
    });

    it('pins a protocol-relative marketing exchange path to this host', async () => {
      global.fetch = vi.fn().mockResolvedValue({
        status: 200,
        ok: true,
        json: async () => ({ token: 't.jwt' }),
      });
      const res = await worker.fetch(
        new Request(`https://kasir.mu//evil.example/?code=${'b'.repeat(48)}`),
        mockEnv,
      );
      expect(res.status).toBe(302);
      expect(res.headers.get('Location')).toBe('/evil.example/');
    });
  });

  describe('CSRF: exchange and logout', () => {
    const code = 'a'.repeat(48);
    const stubConsume = () => {
      const f = vi.fn(async () => new Response(JSON.stringify({ token: 't.jwt' }), { status: 200 }));
      vi.stubGlobal('fetch', f); return f;
    };
    afterEach(() => vi.unstubAllGlobals());

    it('cross-site exchange navigation does not consume the code or set a session (login CSRF)', async () => {
      const f = stubConsume();
      for (const u of [`https://kasir.mu/en/account/?code=${code}`, `https://admin.kasir.mu/?code=${code}`]) {
        const res = await worker.fetch(new Request(u, { headers: { 'sec-fetch-site': 'cross-site' } }), mockEnv);
        expect(res.status).toBe(302);
        expect(res.headers.get('Set-Cookie') ?? '').not.toContain('kasirmu_session=t.jwt');
      }
      expect(f).not.toHaveBeenCalled();
    });

    it('same-site exchange (marketing login -> admin) still consumes', async () => {
      const f = stubConsume();
      const res = await worker.fetch(new Request(`https://admin.kasir.mu/?code=${code}`, { headers: { 'sec-fetch-site': 'same-site' } }), mockEnv);
      expect(f).toHaveBeenCalledTimes(1);
      expect(res.headers.get('Set-Cookie') ?? '').toContain('kasirmu_session=t.jwt');
    });

    it('non-GET exchange does not consume', async () => {
      const f = stubConsume();
      const res = await worker.fetch(new Request(`https://kasir.mu/en/account/?code=${code}`, { method: 'POST' }), mockEnv);
      expect(res.headers.get('Set-Cookie') ?? '').not.toContain('kasirmu_session=t.jwt');
      expect(f).not.toHaveBeenCalled();
    });

    it('GET logout is 405 and clears nothing (logout CSRF)', async () => {
      for (const u of ['https://kasir.mu/__oz/logout', 'https://admin.kasir.mu/__oz/logout']) {
        const res = await worker.fetch(new Request(u, { headers: { 'sec-fetch-site': 'cross-site' } }), mockEnv);
        expect(res.status).toBe(405);
        expect(res.headers.get('Set-Cookie')).toBeNull();
      }
    });

    it('cross-site / foreign-Origin POST logout is 403 and clears nothing', async () => {
      for (const headers of [{ 'sec-fetch-site': 'cross-site' }, { 'sec-fetch-site': 'same-site' }, { Origin: 'https://evil.example' }] as Array<Record<string, string>>) {
        const res = await worker.fetch(new Request('https://kasir.mu/__oz/logout', { method: 'POST', headers }), mockEnv);
        expect(res.status).toBe(403);
        expect(res.headers.get('Set-Cookie')).toBeNull();
      }
    });

    it('same-origin POST logout clears and redirects', async () => {
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/logout', { method: 'POST', headers: { 'sec-fetch-site': 'same-origin', Origin: 'https://kasir.mu' } }), mockEnv);
      expect(res.status).toBe(302);
      expect(res.headers.get('Set-Cookie') ?? '').toContain('kasirmu_session=;');
    });
  });

  describe('security mediums: HSTS, contact Origin, exact connect-src', () => {
    it('rejects contact POST/OPTIONS without exact same Origin, no webhook', async () => {
      global.fetch = vi.fn();
      const body = JSON.stringify({ name: 'Bob', email: 'bob@example.com', message: 'Hello!' });
      const post = (headers: Record<string, string>) => new Request('https://kasir.mu/api/contact',
        { method: 'POST', headers: { 'Content-Type': 'application/json', ...headers }, body });
      for (const req of [post({}), post({ Origin: 'https://evil.example' }),
        post({ Origin: 'https://kasir.mu', 'sec-fetch-site': 'cross-site' }),
        new Request('https://kasir.mu/api/contact', { method: 'OPTIONS', headers: { Origin: 'https://evil.example' } }),
        new Request('https://kasir.mu/api/contact', { method: 'OPTIONS' })]) {
        const res = await worker.fetch(req, mockEnv);
        expect(res.status).toBe(403);
        expect(res.headers.get('Access-Control-Allow-Origin')).toBeNull();
      }
      expect(global.fetch).not.toHaveBeenCalled();
    });
    it('HSTS marketing+admin; exact connect-src, no wildcards', async () => {
      const hsts = 'max-age=31536000; includeSubDomains';
      const mkt = await worker.fetch(new Request('https://kasir.mu/en/'), mockEnv);
      expect(mkt.headers.get('Strict-Transport-Security')).toBe(hsts);
      const adm = await worker.fetch(new Request('https://admin.kasir.mu/',
        { headers: { Cookie: 'kasirmu_session=t.jwt' } }), mockEnv);
      expect(adm.headers.get('Strict-Transport-Security')).toBe(hsts);
      const connect = (adm.headers.get('Content-Security-Policy') ?? '').split(';')
        .map((d) => d.trim()).find((d) => d.startsWith('connect-src'));
      expect(connect).toBe("connect-src 'self' https://kasir.mu https://dashboard.kasir.mu https://license.kasir.mu https://open.er-api.com");
      const h = readFileSync(new URL('../../public/_headers', import.meta.url), 'utf-8');
      expect(h).toContain(`Strict-Transport-Security: ${hsts}`);
      for (const line of h.split('\n').filter((l) => l.includes('Content-Security-Policy'))) {
        const c = line.split(';').map((d) => d.trim()).find((d) => d.startsWith('connect-src')) ?? '';
        expect(c).not.toContain('*'); expect(c).toContain('https://license.kasir.mu');
      }
    });
  });

  describe('worker re-audit H5 (mentions, forwarding headers, error caching)', () => {
    it('contact webhook payload cannot ping @everyone', async () => {
      let sent = '';
      global.fetch = vi.fn(async (_i: string, init?: RequestInit) => { sent = String(init?.body ?? ''); return { ok: true, status: 200 } as Response; }) as typeof fetch;
      const res = await worker.fetch(new Request('https://kasir.mu/api/contact', { method: 'POST', headers: { 'Content-Type': 'application/json', Origin: 'https://kasir.mu' }, body: JSON.stringify({ name: '@everyone', email: 'bob@example.com', message: '@everyone hi' }) }), mockEnv);
      expect(res.status).toBe(200);
      expect(JSON.parse(sent).allowed_mentions).toEqual({ parse: [] });
    });
    it('api proxy does not forward spoofed forwarding headers', async () => {
      let hdrs: Headers | undefined;
      global.fetch = vi.fn(async (_i: string, init?: RequestInit) => { hdrs = new Headers(init?.headers); return new Response('{}'); }) as typeof fetch;
      // /api/v1/web/login no longer proxies (mint is /__oz/auth/*); the
      // admin proxy is the remaining forwarding surface. Spoofed headers
      // must be dropped; XFF is rebuilt from CF-Connecting-IP only.
      await worker.fetch(new Request('https://admin.kasir.mu/api/v1/admin/tenants', { headers: { Cookie: 'kasirmu_session=t.jwt', 'X-Forwarded-For': '1.2.3.4', 'X-Real-IP': '1.2.3.4', Forwarded: 'for=1.2.3.4', 'CF-Connecting-IP': '5.6.7.8' } }), mockEnv);
      expect(hdrs?.get('X-Forwarded-For')).toBe('5.6.7.8');
      expect(hdrs?.get('X-Real-IP')).toBeNull();
      expect(hdrs?.get('Forwarded')).toBeNull();
    });
    it('does not immutable-cache an _astro error response', async () => {
      const env = { ...mockEnv, ASSETS: { fetch: vi.fn(async () => new Response('nope', { status: 404 })) } };
      const res = await worker.fetch(new Request('https://kasir.mu/_astro/missing.js'), env);
      expect(res.status).toBe(404);
      expect(res.headers.get('Cache-Control') ?? '').not.toContain('immutable');
    });
  });
});

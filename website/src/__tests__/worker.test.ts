import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { readFileSync } from 'node:fs';
import worker from '../../worker';
import { RUNTIME_CONFIG_EVENT } from '../lib/runtime-config';

/** The inline pre-paint script's side of the hint-cookie contract. */
const HEADER_SRC = readFileSync(new URL('../components/Header.astro', import.meta.url), 'utf-8');

describe('Cloudflare Worker — worker.ts', () => {
  const mockEnv = {
    ASSETS: {
      // Takes a Request so `fetch.mock.calls[0][0]` is typed (a zero-arg mock
      // gives `calls` the tuple type `[]`, which has no index 0 — that broke
      // `npm run check` from 4dd0cfe6c). Matches Env['ASSETS'] in worker.ts.
      fetch: vi.fn(async (_req: Request) => new Response('static asset')),
    },
    LICENSE_API_URL: 'https://license.test.kasir.mu',
    CONTACT_WEBHOOK_URL: 'https://discord.com/api/webhooks/mock',
  };

  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('serves runtime-config.js with no-store headers', async () => {
    const req = new Request('https://kasir.mu/__oz/runtime-config.js');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    expect(res.headers.get('Content-Type')).toContain('application/javascript');
    expect(res.headers.get('Cache-Control')).toBe('no-store');

    const text = await res.text();
    expect(text).toContain('https://license.test.kasir.mu');
    expect(text).toContain('/api/contact');
    // The dispatch is what lets an island that hydrated first hear about the
    // URL (see onRuntimeConfigArrived in src/lib/runtime-config.ts). Asserted
    // against the shared constant at runtime, so the Worker's own copy of the
    // event name cannot drift away from the client's.
    expect(text).toContain(`window.dispatchEvent(new Event(${JSON.stringify(RUNTIME_CONFIG_EVENT)}))`);
  });

  it('states contactEndpoint as null when CONTACT_WEBHOOK_URL is unset', async () => {
    // The route can only answer 503 without a webhook, so advertising it would
    // send every visitor into a form that cannot send (measured live
    // 2026-09-23: /api/contact returned 503 "Webhook not configured" while the
    // support page still offered the form). The support page reads this to lead
    // with its mailto path instead.
    const req = new Request('https://kasir.mu/__oz/runtime-config.js');
    const res = await worker.fetch(req, { ...mockEnv, CONTACT_WEBHOOK_URL: undefined });

    expect(res.status).toBe(200);
    const text = await res.text();
    expect(text).toContain('"contactEndpoint":null');
    expect(text).not.toContain('/api/contact');
  });

  it('still advertises the contact route when a webhook is configured', async () => {
    const req = new Request('https://kasir.mu/__oz/runtime-config.js');
    const res = await worker.fetch(req, mockEnv);

    const text = await res.text();
    expect(text).toContain('"contactEndpoint":"/api/contact"');
  });

  it('handles CORS OPTIONS preflight for /api/contact', async () => {
    const req = new Request('https://kasir.mu/api/contact', {
      method: 'OPTIONS',
      headers: { Origin: 'https://kasir.mu' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    // Echoed allow-list origin, never '*': the form is same-origin, so a
    // wildcard only lets any site script submissions through a visitor.
    expect(res.headers.get('Access-Control-Allow-Origin')).toBe('https://kasir.mu');
    expect(res.headers.get('Access-Control-Allow-Methods')).toContain('POST, OPTIONS');
  });

  it('returns 405 Method Not Allowed for GET /api/contact', async () => {
    const req = new Request('https://kasir.mu/api/contact', { method: 'GET' });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(405);
    const body = (await res.json()) as { error: string };
    expect(body.error).toBe('Method Not Allowed');
  });

  it('returns 400 when required contact fields are missing', async () => {
    const req = new Request('https://kasir.mu/api/contact', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ name: 'Alice' }),
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(400);
    const body = (await res.json()) as { error: string };
    expect(body.error).toBe('Missing fields');
  });

  it('forwards valid contact message to Discord webhook', async () => {
    global.fetch = vi.fn().mockResolvedValue({
      ok: true,
      status: 200,
    });

    const req = new Request('https://kasir.mu/api/contact', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        name: 'Bob',
        email: 'bob@example.com',
        message: 'Hello kasir.mu team!',
      }),
    });

    const res = await worker.fetch(req, mockEnv);
    expect(res.status).toBe(200);
    const body = (await res.json()) as { ok: boolean };
    expect(body.ok).toBe(true);
    expect(global.fetch).toHaveBeenCalledWith(
      'https://discord.com/api/webhooks/mock',
      expect.objectContaining({ method: 'POST' })
    );
  });

  it('delegates unmatched paths to static ASSETS', async () => {
    const req = new Request('https://kasir.mu/en/docs');
    const res = await worker.fetch(req, mockEnv);

    expect(mockEnv.ASSETS.fetch).toHaveBeenCalledWith(req);
    expect(res.status).toBe(200);
    expect(await res.text()).toBe('static asset');
  });

  // ── Canonical host: www → apex ──────────────────────────────────

  it('301s www.kasir.mu to the apex, preserving path and query', async () => {
    // Before this, www.kasir.mu was a proxied CNAME with no Worker route, so it
    // fell through to the dummy origin and answered 522 on every path.
    const req = new Request('https://www.kasir.mu/en/docs/offline-mode/?tab=setup');
    // Counted before/after rather than asserted absent: the ASSETS mock is shared
    // across this file, so earlier tests have already called it.
    const assetsCallsBefore = mockEnv.ASSETS.fetch.mock.calls.length;
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(301);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/docs/offline-mode/?tab=setup');
    // The redirect is answered by the Worker itself; nothing is served from www.
    expect(mockEnv.ASSETS.fetch.mock.calls.length).toBe(assetsCallsBefore);
  });

  it.each([
    ['/', 'https://kasir.mu/'],
    ['/en/', 'https://kasir.mu/en/'],
    ['/id/pricing/?plan=plus', 'https://kasir.mu/id/pricing/?plan=plus'],
    ['/en/account/', 'https://kasir.mu/en/account/'],
    ['/robots.txt', 'https://kasir.mu/robots.txt'],
    ['/__oz/runtime-config.js', 'https://kasir.mu/__oz/runtime-config.js'],
  ])('canonicalises www path %s', async (path, expected) => {
    const res = await worker.fetch(new Request(`https://www.kasir.mu${path}`), mockEnv);

    expect(res.status).toBe(301);
    expect(res.headers.get('Location')).toBe(expected);
  });

  // ── Canonical scheme: http → https ──────────────────────────────

  it('301s a plain-http request to https on the same path and query', async () => {
    // Measured live 2026-09-23: http://kasir.mu/en/ answered 200 (the zone's
    // always_use_https is off), so the same page existed on both schemes.
    const res = await worker.fetch(new Request('http://kasir.mu/en/docs/offline-mode/?tab=setup'), mockEnv);

    expect(res.status).toBe(301);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/docs/offline-mode/?tab=setup');
  });

  it('sends http+www to the apex https in ONE hop', async () => {
    const res = await worker.fetch(new Request('http://www.kasir.mu/en/pricing/?plan=plus'), mockEnv);

    expect(res.status).toBe(301);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/pricing/?plan=plus');
  });

  it('keeps the host on an http request to a subdomain', async () => {
    const admin = await worker.fetch(new Request('http://admin.kasir.mu/settings'), mockEnv);
    expect(admin.status).toBe(301);
    expect(admin.headers.get('Location')).toBe('https://admin.kasir.mu/settings');

    const dash = await worker.fetch(new Request('http://dashboard.kasir.mu/'), mockEnv);
    expect(dash.status).toBe(301);
    expect(dash.headers.get('Location')).toBe('https://dashboard.kasir.mu/');
  });

  it('preserves the method on a non-GET redirect (308, not a 301 that becomes GET)', async () => {
    const res = await worker.fetch(
      new Request('http://kasir.mu/api/contact', { method: 'POST', body: '{}' }),
      mockEnv,
    );

    expect(res.status).toBe(308);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/api/contact');
  });

  it('collapses a double-slash www path (B24: no protocol-relative Location)', async () => {
    const res = await worker.fetch(new Request('https://www.kasir.mu//evil.example/x'), mockEnv);

    expect(res.status).toBe(301);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/evil.example/x');
  });

  it('leaves https apex, dashboard and admin alone (no self-redirect)', async () => {
    const apex = await worker.fetch(new Request('https://kasir.mu/en/docs'), mockEnv);
    expect(apex.status).toBe(200);
    expect(apex.headers.get('Location')).toBeNull();

    const dashboard = await worker.fetch(new Request('https://dashboard.kasir.mu/'), mockEnv);
    expect(dashboard.status).toBe(302);
    expect(dashboard.headers.get('Location')).toBe('https://kasir.mu/en/account/');

    const admin = await worker.fetch(new Request('https://admin.kasir.mu/'), mockEnv);
    expect(admin.status).toBe(200);
    expect(admin.headers.get('Location')).toBeNull();
  });

  // ── Auth gate (ADR #42) ─────────────────────────────────────────

  it('redirects dashboard.kasir.mu / to kasir.mu/en/account/', async () => {
    const req = new Request('https://dashboard.kasir.mu/');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/account/');
  });

  it('redirects dashboard.kasir.mu/login to kasir.mu/en/login', async () => {
    const req = new Request('https://dashboard.kasir.mu/login');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
  });

  it('redirects dashboard.kasir.mu/account to kasir.mu/en/account/', async () => {
    const req = new Request('https://dashboard.kasir.mu/account');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/account/');
  });

  it('redirects dashboard.kasir.mu even with a valid cookie', async () => {
    const req = new Request('https://dashboard.kasir.mu/', {
      headers: { Cookie: 'oz_session=valid.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/account/');
  });

  it('serves dedicated admin login page when no cookie', async () => {
    const req = new Request('https://admin.kasir.mu/');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    expect(mockEnv.ASSETS.fetch).toHaveBeenCalled();
  });

  it('clears the httpOnly cookie on /__oz/logout and redirects to login', async () => {
    const req = new Request('https://admin.kasir.mu/__oz/logout', {
      headers: { Cookie: 'oz_session=stale.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    // Logout redirects to the admin subdomain itself (login page served via
    // the Worker proxy), not the marketing host.
    expect(res.headers.get('Location')).toBe('https://admin.kasir.mu/');
    const setCookie = res.headers.get('Set-Cookie');
    expect(setCookie).toContain('kasirmu_session=;');
    expect(setCookie).toContain('Max-Age=0');
    expect(setCookie).toContain('HttpOnly');
  });

  it('serves placeholder admin page when cookie is present', async () => {
    const req = new Request('https://admin.kasir.mu/', {
      headers: { Cookie: 'oz_session=valid.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    expect(mockEnv.ASSETS.fetch).toHaveBeenCalled();
  });

  it('returns 200 {token:null} from /__oz/session when no cookie (not 401)', async () => {
    // Was 401. This endpoint is a session QUERY the header asks on every page,
    // so a 401 made the browser log a console error for every signed-out
    // visitor. Callers already treat a missing token as signed-out.
    const req = new Request('https://admin.kasir.mu/__oz/session');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const body = await res.json() as { token: string | null };
    expect(body.token).toBeNull();
  });

  it('returns token from /__oz/session when cookie present', async () => {
    const req = new Request('https://admin.kasir.mu/__oz/session', {
      headers: { Cookie: 'oz_session=my.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const body = await res.json() as { token: string };
    expect(body.token).toBe('my.jwt.token');
  });

  it('exchanges a one-time code for a session cookie and strips the code param', async () => {
    // Hardening F1: the login page redirects here with ?code=<code>. The
    // Worker POSTs the code to /exchange-consume, sets the httpOnly cookie,
    // and redirects to a clean URL (the real token never appears in a URL).
    global.fetch = vi.fn().mockResolvedValue({
      status: 200,
      ok: true,
      json: async () => ({ token: 'exchanged.jwt.token' }),
    });

    const req = new Request('https://admin.kasir.mu/settings?code=shortlived&theme=dark');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    // The code param must be stripped from the final URL; other params kept.
    expect(res.headers.get('Location')).toBe('/settings?theme=dark');
    // The httpOnly cookie carries the exchanged token.
    const setCookie = res.headers.get('Set-Cookie');
    expect(setCookie).toContain('kasirmu_session=exchanged.jwt.token');
    expect(setCookie).toContain('HttpOnly');
    expect(setCookie).toContain('Secure');
  });

  it('redirects to the marketing login when the one-time code is invalid', async () => {
    // The exchange fails (invalid/expired code) → redirect to login so the
    // user re-authenticates — never left on a broken state.
    global.fetch = vi.fn().mockResolvedValue({
      status: 401,
      ok: false,
      json: async () => ({ error: 'invalid code' }),
    });

    const req = new Request('https://admin.kasir.mu/settings?code=stale');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    const location = res.headers.get('Location') ?? '';
    // B24 correction: the old assertion pinned the redirect to the
    // MARKETING host — but its login form is broken there (see next test).
    // The failure must stay on the admin host: the no-session gate serves
    // the login page on admin.kasir.mu where the /api/v1/ proxy lives.
    expect(location).not.toContain('https://kasir.mu');
    expect(location).toBe('/settings');
  });

  it('B24: exchange failure must not bounce to the proxy-less marketing host', async () => {
    // https://kasir.mu/admin/login loads, but login.js computes
    // API='' for any *.kasir.mu host and POSTs relative /api/v1/... —
    // the proxy is gated to DASHBOARD_HOSTS, so on the marketing host
    // those calls 404 and the form cannot submit. A user whose code
    // expired was stranded on a dead login page.
    global.fetch = vi.fn().mockResolvedValue({
      status: 401,
      ok: false,
      json: async () => ({ error: 'invalid code' }),
    });

    const req = new Request('https://admin.kasir.mu/reports?code=expired');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    const location = res.headers.get('Location') ?? '';
    // Relative → same admin host; the gate then serves login locally.
    expect(location.startsWith('/')).toBe(true);
    expect(location).toBe('/reports');
    // And after re-login the destination is reachable: the clean URL is
    // what the gate's login flow will return to.
  });

  it('B24b: protocol-relative exchange paths are pinned to the admin host', async () => {
    // The success 302 used url.pathname raw: /?code=x at '//evil.com'
    // made Location '//evil.com/' — a protocol-relative OPEN REDIRECT on
    // the admin host (and the failure path inherited it). The path is
    // now forced single-slash.
    global.fetch = vi.fn().mockResolvedValue({
      status: 200,
      ok: true,
      json: async () => ({ token: 't.jwt' }),
    });

    const req = new Request('https://admin.kasir.mu//evil.com/?code=valid');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('/evil.com/'); // same-origin
  });

  it('B24c: /admin/* on the marketing host redirects to the host that owns the proxy', async () => {
    // The admin SPA's assets live under /admin/* on the marketing host (the
    // admin gate rewrites admin.kasir.mu → MARKETING_HOST/admin/*), which left
    // https://kasir.mu/admin/login publicly reachable — and dead there: login.js
    // takes the relative branch on any *.kasir.mu host, but the /api/v1/ proxy
    // is gated to DASHBOARD_HOSTS, so every submit 404s. B24 fixed only the
    // redirect; the page itself must go to the host that owns the proxy.
    const req = new Request('https://kasir.mu/admin/login?next=%2Freports');
    mockEnv.ASSETS.fetch.mockClear();
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://admin.kasir.mu/admin/login?next=%2Freports');
    // The leaked page must not be served from the proxy-less host.
    expect(mockEnv.ASSETS.fetch).not.toHaveBeenCalled();
  });

  it('B24c: the admin host still serves /admin/login locally (proxy intact)', async () => {
    mockEnv.ASSETS.fetch.mockImplementation(async () => new Response('static asset'));
    mockEnv.ASSETS.fetch.mockClear();
    const req = new Request('https://admin.kasir.mu/admin/login');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const rewritten = mockEnv.ASSETS.fetch.mock.calls[0][0] as Request;
    // Assets are read from the marketing host's bundle — a binding call, so
    // the public /admin/* redirect above does not interfere with it.
    expect(new URL(rewritten.url).hostname).toBe('kasir.mu');
    expect(new URL(rewritten.url).pathname).toBe('/admin/login');
  });

  // ── R3: subdomain robots.txt — each host must serve its own ─────────

  it('R3: admin.kasir.mu serves its own robots.txt, not the login page', async () => {
    // Measured before the fix: 200 text/html, the login page — which a
    // crawler reads as "no robots.txt", i.e. the host is fully crawlable.
    mockEnv.ASSETS.fetch.mockClear();
    const res = await worker.fetch(new Request('https://admin.kasir.mu/robots.txt'), mockEnv);

    expect(res.status).toBe(200);
    expect(res.headers.get('Content-Type')).toContain('text/plain');
    expect(await res.text()).toBe('User-agent: *\nDisallow: /\n');
    // Neither the login rewrite nor an asset may satisfy this path.
    expect(mockEnv.ASSETS.fetch).not.toHaveBeenCalled();
  });

  it('R3: dashboard.kasir.mu serves its own robots.txt instead of redirecting it', async () => {
    // Measured before the fix: 302 → an HTML page, same conclusion.
    const res = await worker.fetch(new Request('https://dashboard.kasir.mu/robots.txt'), mockEnv);

    expect(res.status).toBe(200);
    expect(res.headers.get('Content-Type')).toContain('text/plain');
    expect(await res.text()).toContain('Disallow: /');
    expect(res.headers.get('Location')).toBeNull();
  });

  it('R3: the marketing host still serves its static robots.txt', async () => {
    // The interception is scoped to the auth subdomains; kasir.mu/robots.txt
    // is a real file in public/ and must keep coming from the asset layer.
    mockEnv.ASSETS.fetch.mockClear();
    const req = new Request('https://kasir.mu/robots.txt');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    expect(await res.text()).toBe('static asset');
    expect(mockEnv.ASSETS.fetch).toHaveBeenCalledWith(req);
  });

  // ── R4: the admin host is no longer a soft-404 ─────────────────────

  it('R4: an unauthenticated non-login path redirects instead of returning 200', async () => {
    mockEnv.ASSETS.fetch.mockClear();
    const res = await worker.fetch(
      new Request('https://admin.kasir.mu/definitely-not-a-real-page-xyz'),
      mockEnv,
    );

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('/admin/login');
    // Nothing is rendered, so there is no unbounded 200 URL space.
    expect(mockEnv.ASSETS.fetch).not.toHaveBeenCalled();
  });

  it('R4: every unauthenticated admin path outside the login entries redirects', async () => {
    for (const path of ['/settings', '/reports', '/admin/reports', '/admin/index.html', '/nope']) {
      const res = await worker.fetch(new Request(`https://admin.kasir.mu${path}`), mockEnv);
      expect(res.status, path).toBe(302);
      expect(res.headers.get('Location'), path).toBe('/admin/login');
    }
  });

  it('R4: the login entry points still serve the login page with a 200', async () => {
    for (const path of ['/', '/admin', '/admin/', '/admin/login', '/admin/login.html']) {
      mockEnv.ASSETS.fetch.mockClear();
      const res = await worker.fetch(new Request(`https://admin.kasir.mu${path}`), mockEnv);

      expect(res.status, path).toBe(200);
      const rewritten = mockEnv.ASSETS.fetch.mock.calls[0][0] as Request;
      // Served from the marketing host's bundle, so the /api/v1/ proxy
      // (gated to DASHBOARD_HOSTS) stays on the host the browser is on.
      expect(new URL(rewritten.url).hostname, path).toBe('kasir.mu');
      expect(new URL(rewritten.url).pathname, path).toBe('/admin/login');
    }
  });

  it('R4: the gate response carries noindex', async () => {
    const res = await worker.fetch(new Request('https://admin.kasir.mu/'), mockEnv);
    expect(res.headers.get('X-Robots-Tag')).toBe('noindex');
  });

  // ── R1: account-portal httpOnly cookie on the marketing host ────────

  it('R1: serves /__oz/session on the marketing host from the cookie', async () => {
    const req = new Request('https://kasir.mu/__oz/session', {
      headers: { Cookie: 'oz_session=cookie.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const body = await res.json() as { token: string };
    expect(body.token).toBe('cookie.jwt.token');
    expect(res.headers.get('Cache-Control')).toBe('no-store');
  });

  it('R1: returns 200 {token:null} from /__oz/session on the marketing host without a cookie', async () => {
    const req = new Request('https://kasir.mu/__oz/session');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const body = await res.json() as { token: string | null };
    expect(body.token).toBeNull();
  });

  it('R1: /__oz/logout clears the cookie and redirects to marketing login', async () => {
    const req = new Request('https://kasir.mu/__oz/logout', {
      headers: { Cookie: 'oz_session=stale.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
    const setCookie = res.headers.get('Set-Cookie');
    expect(setCookie).toContain('kasirmu_session=;');
    expect(setCookie).toContain('Max-Age=0');
    expect(setCookie).toContain('HttpOnly');
  });

  it('R1: exchanges a 48-hex code for a cookie on the marketing host', async () => {
    global.fetch = vi.fn().mockResolvedValue({
      status: 200,
      ok: true,
      json: async () => ({ token: 'exchanged.cookie.token' }),
    });

    // A 48-hex one-time code (exchange codes are 48 hex chars).
    const code = 'a'.repeat(48);
    const req = new Request(`https://kasir.mu/en/account?code=${code}&theme=dark`);
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    // Code stripped, other params kept, same-origin account path.
    expect(res.headers.get('Location')).toBe('/en/account?theme=dark');
    const setCookie = res.headers.get('Set-Cookie');
    expect(setCookie).toContain('kasirmu_session=exchanged.cookie.token');
    expect(setCookie).toContain('HttpOnly');
    expect(setCookie).toContain('Secure');
    // The exchange must hit the license server, not the static assets.
    expect(global.fetch).toHaveBeenCalledWith(
      'https://license.test.kasir.mu/api/v1/web/exchange-consume',
      expect.objectContaining({ method: 'POST' })
    );
  });

  // ── WEB-COOKIESCOPE-01: a customer session must not cross into the admin host ──
  //
  // The admin host's Step 2 gate reads whatever cookie arrives under
  // `kasirmu_session` and hands out the admin SPA shell on presence alone
  // (worker.ts:864); /__oz/session echoes that same token to the SPA
  // (worker.ts:542-546). Only the marketing mint can put a CUSTOMER's token
  // into the admin host's cookie jar — and it did: `setCookieHeader` stamped
  // `Domain=kasir.mu`, and an apex Domain cookie is sent to every subdomain,
  // admin.kasir.mu included. The H4 comment on `setCookieHeader`
  // (worker.ts:267-275) claims the opposite ("never sent to the marketing
  // site or other subdomains"). The license server's own 403 is the only
  // thing that turns the crossed token into a refusal, so the isolation the
  // comment promises does not exist. Bug-hunt round 7 (area 9 follow-up d).

  it('mints the marketing-host session cookie host-only, never Domain=kasir.mu', async () => {
    global.fetch = vi.fn().mockResolvedValue({
      status: 200,
      ok: true,
      json: async () => ({ token: 'exchanged.cookie.token' }),
    });

    const code = 'a'.repeat(48);
    const req = new Request(`https://kasir.mu/en/account?code=${code}`);
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    // The reply also sets the signed-in hint; keep only the session cookie.
    const session = (res.headers.get('Set-Cookie') ?? '')
      .split(', ')
      .filter((c) => c.startsWith('kasirmu_session='));
    expect(session.length).toBe(1);
    // No Domain attribute = host-only: the browser sends it to kasir.mu and
    // to nothing else, so it can never arrive as the admin host's cookie.
    for (const c of session) {
      expect(c).not.toContain('Domain=');
      expect(c).toContain('HttpOnly');
    }
  });

  it('still scopes the admin-host session cookie to its own subdomain', async () => {
    // The companion assertion, so a careless "drop Domain everywhere" fix
    // cannot pass: admin.kasir.mu and kasir.mu are different origins and the
    // admin mint must stay subdomain-scoped, never host-only on the apex.
    global.fetch = vi.fn().mockResolvedValue({
      status: 200,
      ok: true,
      json: async () => ({ token: 'admin.exchanged.token' }),
    });

    const code = 'c'.repeat(48);
    const req = new Request(`https://admin.kasir.mu/?code=${code}`);
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    const session = (res.headers.get('Set-Cookie') ?? '')
      .split(', ')
      .filter((c) => c.startsWith('kasirmu_session='));
    expect(session.length).toBe(1);
    expect(session[0]).toContain('Domain=admin.kasir.mu');
  });
  it('R1: ignores a short non-exchange code param on the marketing host', async () => {
    // A coincidental `code` query param (e.g. campaign tracking) must not
    // be treated as an exchange code — the page loads normally.
    global.fetch = vi.fn();

    const req = new Request('https://kasir.mu/en/support?code=abc123');
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    expect(global.fetch).not.toHaveBeenCalled();
    expect(mockEnv.ASSETS.fetch).toHaveBeenCalled();
  });

  it('R1: redirects to marketing login when the exchange code is invalid', async () => {
    global.fetch = vi.fn().mockResolvedValue({
      status: 401,
      ok: false,
      json: async () => ({ error: 'invalid code' }),
    });

    const code = 'b'.repeat(48);
    const req = new Request(`https://kasir.mu/en/account?code=${code}`);
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(302);
    expect(res.headers.get('Location')).toBe('https://kasir.mu/en/login');
  });

  // ── R3: strict CSP without script-src 'unsafe-inline' ───────────────

  it('R3: auth-gated admin pages carry a strict CSP with no inline scripts', async () => {
    // The admin SPA loads every script from an external file, so the CSP
    // must block inline script injection (no 'unsafe-inline' in script-src).
    const req = new Request('https://admin.kasir.mu/', {
      headers: { Cookie: 'oz_session=valid.jwt.token' },
    });
    const res = await worker.fetch(req, mockEnv);

    expect(res.status).toBe(200);
    const csp = res.headers.get('Content-Security-Policy') ?? '';
    // script-src must NOT permit inline script injection.
    const scriptDirective = csp.split(';').find((d) => d.trim().startsWith('script-src')) ?? '';
    expect(scriptDirective).not.toContain('unsafe-inline');
    expect(scriptDirective).toContain("'self'");
    // style-src keeps 'unsafe-inline' (admin pages style attributes).
    const styleDirective = csp.split(';').find((d) => d.trim().startsWith('style-src')) ?? '';
    expect(styleDirective).toContain("'unsafe-inline'");
    // The rest of the hardening headers stay in place.
    expect(res.headers.get('X-Frame-Options')).toBe('DENY');
    expect(res.headers.get('Referrer-Policy')).toBe('no-referrer');
    expect(res.headers.get('X-Content-Type-Options')).toBe('nosniff');
  });

  // ── WEB-COOKIEAUTH-01: a cookie that merely EXISTS is not a session ──
  //
  // These routes relay a Worker secret (NF_API_KEY / CF_API_KEY) or probe the
  // internet from the edge. The measured defect (live, 2026-12-10) was that
  // each one guarded on `if (!sessionCookie)` alone, so any request carrying
  // `Cookie: kasirmu_session=<anything>` reached Northflank/Cloudflare with
  // the Worker's own key. Presence is not authentication: the token must be
  // validated against the license server that minted it.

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
      const req = new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'kasirmu_session=abc123' },
      });
      const res = await worker.fetch(req, mockEnv);

      expect(res.status).toBe(200);
      expect(JSON.parse(await res.text())).toEqual({ token: 'abc123' });
      const cookies = res.headers.get('Set-Cookie') ?? '';
      expect(cookies).toContain(`${hintName}=1`);
      expect(cookies).not.toContain('HttpOnly');
    });

    it('is expired by /__oz/session when there is no session', async () => {
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/session'), mockEnv);

      expect(JSON.parse(await res.text())).toEqual({ token: null });
      const cookies = res.headers.get('Set-Cookie') ?? '';
      expect(cookies).toContain(`${hintName}=;`);
      expect(cookies).toContain('Max-Age=0');
    });

    it('is refreshed on every session probe, so existing sessions pick it up', async () => {
      // The point of setting it here rather than only at login: a visitor who
      // signed in before this shipped gets the flag on their next page view
      // instead of at their next login.
      const legacy = new Request('https://kasir.mu/__oz/session', {
        headers: { Cookie: 'oz_session=legacy-token' },
      });
      const res = await worker.fetch(legacy, mockEnv);
      expect((res.headers.get('Set-Cookie') ?? '')).toContain(`${hintName}=1`);
    });

    it('is cleared by /__oz/logout alongside the session cookie', async () => {
      const res = await worker.fetch(new Request('https://kasir.mu/__oz/logout'), mockEnv);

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
        new Request('https://kasir.mu/__oz/logout'),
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

      await worker.fetch(new Request('https://admin.kasir.mu/api/v1/web/me'), mockEnv);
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
      const adminSession = await worker.fetch(
        new Request('https://admin.kasir.mu/__oz/session', {
          headers: { Cookie: 'kasirmu_session=t.jwt' },
        }),
        mockEnv,
      );
      // Admin never mints the JS-readable hint (marketing header only).
      expect(adminSession.headers.get('Set-Cookie')).toBeNull();

      const adminLogout = await worker.fetch(
        new Request('https://admin.kasir.mu/__oz/logout'),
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
      await worker.fetch(new Request('https://admin.kasir.mu/api/v1/web/login', { method: 'POST', headers: { 'X-Forwarded-For': '1.2.3.4', 'X-Real-IP': '1.2.3.4', Forwarded: 'for=1.2.3.4', 'CF-Connecting-IP': '5.6.7.8' }, body: '{}' }), mockEnv);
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

describe('CSP report-only collection', () => {
  const mockEnv = {
    ASSETS: { fetch: vi.fn(async (_req: Request) => new Response('static asset')) },
    LICENSE_API_URL: 'https://license.test.kasir.mu',
  };
  it('accepts a report, logs directive + origins only, 204', async () => {
    const log = vi.spyOn(console, 'log').mockImplementation(() => {});
    const res = await worker.fetch(new Request('https://kasir.mu/__oz/csp-report', {
      method: 'POST', headers: { 'Content-Type': 'application/csp-report' },
      body: JSON.stringify({ 'csp-report': {
        'document-uri': 'https://kasir.mu/en/pricing/?email=a@b.c',
        'violated-directive': 'script-src-elem',
        'blocked-uri': 'inline',
        'script-sample': 'secret()',
      }}),
    }), mockEnv);
    expect(res.status).toBe(204);
    const line = String(log.mock.calls[0]?.[0] ?? '');
    expect(line).toContain('script-src-elem');
    expect(line).toContain('/en/pricing/');
    expect(line).not.toContain('a@b.c');
    expect(line).not.toContain('secret');
  });
  it('rejects non-POST and survives garbage bodies', async () => {
    expect((await worker.fetch(new Request('https://kasir.mu/__oz/csp-report'), mockEnv)).status).toBe(405);
    const res = await worker.fetch(new Request('https://kasir.mu/__oz/csp-report', { method: 'POST', body: 'x'.repeat(9000) }), mockEnv);
    expect(res.status).toBe(204);
  });
  it('_headers: report-only drops unsafe-inline script, enforcing unchanged', () => {
    const h = readFileSync(new URL('../../public/_headers', import.meta.url), 'utf-8');
    const ro = h.split('\n').find((l) => l.includes('Content-Security-Policy-Report-Only')) ?? '';
    expect(ro).toContain("script-src 'self'");
    expect(ro).not.toContain("'unsafe-inline' https://cdn.paddle.com");
    expect(ro).toContain('report-to csp-endpoint');
    expect(h).toContain('Reporting-Endpoints: csp-endpoint="https://kasir.mu/__oz/csp-report"');
    const enforcing = h.split('\n').find((l) => /^\s+Content-Security-Policy:/.test(l)) ?? '';
    expect(enforcing).toContain("'unsafe-inline'");
  });
});

/**
 * Cloudflare Worker for kasir.mu — marketing, admin, edge proxies.
 * Import-free by design; shared constants mirrored in src/, pinned.
 * Hosts (https/www canonicalised first): kasir.mu marketing + /__oz/*
 * (runtime-config, session/logout, BFF auth/api, enterprise-trial),
 * ?code= exchange (host-only cookie), /api/contact webhook;
 * admin.kasir.mu auth-gated panel + licence proxy + secret-relay
 * /__oz Health routes (verified session); dashboard 302 to account;
 * admin/dashboard own robots.txt. Exchange/session/logout shared,
 * cookie scope/hint/failure target parameterised per host.
 * Runtime config + contactEndpoint only for allowlisted env URLs
 * (licenseBase/contactWebhook below), else null (support: mailto).
 */

interface Env {
  /** Static-assets binding (wrangler.toml `assets.binding`). */
  ASSETS: { fetch(request: Request): Promise<Response> };
  /** Licence origin override; only the canonical origin is honoured. */
  LICENSE_API_URL?: string;
  /** Discord webhook for the support form (secret, never exposed). */
  CONTACT_WEBHOOK_URL?: string;
  /** Northflank read-only API key for the Health-tab log proxy (secret — never exposed to the browser). */
  NF_API_KEY?: string;
  /** Cloudflare API token for the Health-tab deployments proxy (secret — never exposed to the browser). */
  CF_API_KEY?: string;
  /** Cloudflare account ID (non-secret) for the deployments proxy — set in wrangler.toml [vars]. */
  CLOUDFLARE_ACCOUNT_ID?: string;
}

/**
 * Env base-URL allowlists. Both vars steer fetches carrying secrets
 * (session Bearer / support-form PII), so a set value must name
 * exactly the one legitimate destination: licence = the canonical
 * origin (trailing slash ok; no userinfo/port/path/query/fragment,
 * no http, no other host), contact = a discord.com webhook path
 * (one id segment, optional token segment; nothing else). Anything
 * else resolves null and every caller fails closed WITHOUT fetching;
 * runtime-config likewise states null, so page JS never advertises
 * a dead or untrusted endpoint. Unset licence = canonical default
 * for fetches (runtime-config still states null: no override set).
 */
function licenseBase(env: Env): string | null {
  const v = env.LICENSE_API_URL ?? 'https://license.kasir.mu';
  return v === 'https://license.kasir.mu' || v === 'https://license.kasir.mu/'
    ? 'https://license.kasir.mu' : null;
}
function contactWebhook(env: Env): string | null {
  const v = env.CONTACT_WEBHOOK_URL;
  return v && /^https:\/\/discord\.com\/api\/webhooks\/[\w.~-]+(?:\/[\w.~-]+)?$/.test(v) ? v : null;
}

const RUNTIME_CONFIG_PATH = '/__oz/runtime-config.js';
/**
 * The event the config script dispatches once `window.__OZ_CONFIG__` is set.
 *
 * This is the contract that lets an island hear about a URL that arrived AFTER
 * it rendered: the script is deferred, but the island's own module is fetched
 * in parallel and can hydrate first, and a plain read of the global never
 * learns better. Mirrors RUNTIME_CONFIG_EVENT in src/lib/runtime-config.ts —
 * the Worker stays import-free, and worker.test.ts imports the shared constant
 * and fails if these two ever disagree.
 */
const RUNTIME_CONFIG_EVENT = 'oz:runtime-config';
const SESSION_PATH = '/__oz/session';
const LOGOUT_PATH = '/__oz/logout';
const ENTERPRISE_TRIAL_PATH = '/__oz/enterprise-trial';
/** Health-tab platform logs — proxied to Northflank with the NF_API_KEY secret. */
const NF_LOGS_PATH = '/__oz/nf-logs';
/** The license server's Northflank coordinates (fixed deployment). */
const NF_PROJECT = 'oz-pos';
const NF_SERVICE = 'cloud';
/** Health-tab Cloudflare deployment history — proxied with the CF_API_KEY secret. */
const CF_DEPLOYS_PATH = '/__oz/cf-deploys';
/** This Worker's own script name on Cloudflare. */
const CF_SCRIPT_NAME = 'oz-pos';
/** Health: Northflank service metadata (deployment state, running sha). */
const NF_STATUS_PATH = '/__oz/nf-status';
/** Health: public-surface uptime self-check (probed from the edge). */
const UPTIME_PATH = '/__oz/uptime';
/** Health: this Worker's own runtime logs (Cloudflare observability query). */
const WORKER_LOGS_PATH = '/__oz/worker-logs';
/** Health: request/error counts per minute (Cloudflare GraphQL analytics). */
const TRAFFIC_PATH = '/__oz/traffic';

/**
 * The /__oz routes that relay a Worker secret (NF_API_KEY / CF_API_KEY) or
 * act as an edge probe. Every one of them needs a REAL session, not merely a
 * cookie whose value exists — see `sessionIsAccepted`.
 *
 * WEB-COOKIEAUTH-01 (measured live 2026-12-10 on the deployed Worker): each
 * of these used to guard only on `if (!sessionCookie)`, so
 * `curl -H 'Cookie: kasirmu_session=probe-not-a-real-token'` reached the
 * secret-bearing upstream. `/__oz/nf-status` answered 502 'Northflank
 * responded 401' — the relay DID run with the Worker's key and the upstream
 * rejected it — and `/__oz/uptime` answered 200 with a real probe. Presence
 * is attacker-controlled and is not authentication.
 */
const PRIVILEGED_OZ_PATHS = new Set([
  NF_LOGS_PATH,
  CF_DEPLOYS_PATH,
  NF_STATUS_PATH,
  UPTIME_PATH,
  WORKER_LOGS_PATH,
  TRAFFIC_PATH,
]);
const HSTS = 'max-age=31536000; includeSubDomains';
const JSON_HEADERS = { 'Content-Type': 'application/json', 'Cache-Control': 'no-store', 'Strict-Transport-Security': HSTS } as const;

/** JSON response carrying JSON_HEADERS; `status` defaults to 200. */
function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), { status, headers: JSON_HEADERS });
}

/** The Health-tab failure shape: `{ ok: false, error }`, always 502. */
function healthError(error: string): Response {
  return jsonResponse({ ok: false, error }, 502);
}

/** Upstream 3xx = failure: never follow (credential/body replay) nor relay it. */
const isRedirect = (res: Response): boolean => res.status >= 300 && res.status < 400;

/** 302 that must not be cached and must not leak the referring URL. */
function redirectNoStore(location: string): Response {
  return new Response(null, {
    status: 302,
    headers: { Location: location, 'Cache-Control': 'no-store', 'Referrer-Policy': 'no-referrer' },
  });
}
const COOKIE_NAME = 'kasirmu_session';
const LEGACY_COOKIE_NAME = 'oz_session';

/**
 * JS-readable counterpart of the session cookie: a bare "is signed in" flag.
 *
 * The session cookie is httpOnly, so nothing on the page can read it — which
 * is why the header ships the signed-out label and corrects itself a round
 * trip later (measured 2026-10-11: ~150-200ms of "Masuk" on the first view of
 * a session). This cookie carries no token, only the boolean, so an inline
 * script can put the right label on screen before the first paint.
 *
 * It is a HINT, never an authority: anything that needs to be correct reads
 * /__oz/session. If this flag and the real session ever disagree, the async
 * revalidate in src/lib/header-nav.ts wins, so the worst case is the old
 * behaviour. Spelled in worker.ts and in Header.astro's inline script;
 * worker.test.ts pins the two together.
 */
const SIGNED_IN_COOKIE = 'oz_signed_in';

/** Set-Cookie for the hint: `1` when signed in, an expiry when not. */
function signedInHintHeader(domain: string, signedIn: boolean): string {
  const value = signedIn ? '1' : '';
  // Max-Age 0 expires it. Deliberately NOT HttpOnly — that is the whole point;
  // SameSite=Lax and Secure still apply.
  return `${SIGNED_IN_COOKIE}=${value}; Domain=${domain}; Path=/; Secure; SameSite=Lax; Max-Age=${signedIn ? 30 * 24 * 3600 : 0}`;
}

/** Subdomains that require authentication (admin-only). */
const DASHBOARD_HOSTS = new Set(['admin.kasir.mu']);

/** Customer dashboard subdomain — redirects to the marketing account portal. */
const CUSTOMER_DASHBOARD_HOST = 'dashboard.kasir.mu';

/** Marketing site domain — no auth required. */
const MARKETING_HOST = 'kasir.mu';

/**
 * The `www.` alias of the marketing host. It is NOT a host of its own: the zone
 * carries it as a proxied CNAME to the apex, whose DNS points at a dummy origin
 * (192.0.2.1), so the only thing serving that name is this Worker's route. With
 * the route missing — as it was until 2026-09-23 — every www request fell
 * through to that non-existent origin and answered 522, while the site's own
 * canonicals, hreflang and sitemap all name the apex. Hence: permanent redirect
 * to the canonical host, path and query preserved, and nothing else that "www"
 * could stand for (no subdomain gate, no separate robots.txt — robots.txt is
 * per-authority, so a 301 to the apex hands the crawler the apex's own file).
 */
const WWW_HOST = 'www.kasir.mu';

/**
 * Every host that is NOT the marketing host. Each needs its own robots.txt:
 * robots.txt is per-authority, so `kasir.mu/robots.txt` governs nothing on
 * admin.kasir.mu or dashboard.kasir.mu. Both subdomains are entirely
 * auth-gated with nothing to index, but the file must be SERVED — a crawler
 * that receives HTML, or a 302 to HTML, concludes there is no robots.txt and
 * treats the whole host as crawlable.
 * See docs/records/seo-robots-llms-review-19-09-26.md §1.3 R3.
 */
const SUBDOMAIN_HOSTS = new Set([...DASHBOARD_HOSTS, CUSTOMER_DASHBOARD_HOST]);

/** Body served for /robots.txt on the auth subdomains (see SUBDOMAIN_HOSTS). */
const SUBDOMAIN_ROBOTS = 'User-agent: *\nDisallow: /\n';

/**
 * Paths on admin.kasir.mu that serve the login page directly. `/` is the
 * logout destination and the natural entry; `/admin` and `/admin/login` are
 * the form used by the marketing-host redirect and by the login page's own
 * asset paths. Any OTHER unauthenticated path redirects to the login page
 * rather than being answered with a 200, so the host stops exposing an
 * unbounded URL space of byte-identical HTML (a soft-404). It redirects
 * rather than 404s because the one-time-code exchange (Step 1) sends a failed
 * login back to a clean path like /settings, and a user with a stale bookmark
 * should land on the login form, not a 404.
 * See docs/records/seo-robots-llms-review-19-09-26.md §1.3 R4.
 */
const ADMIN_LOGIN_ENTRY_PATHS = new Set([
  '/',
  '/admin',
  '/admin/',
  '/admin/login',
  '/admin/login/',
  '/admin/login.html',
]);

/** Extensions served as static assets on the admin host (login gate + SPA). */
const STATIC_ASSET_RE = /\.(css|js|svg|png|jpg|jpeg|webp|gif|ico|woff2?|ttf|map)$/i;

/** Where an unauthenticated admin path is sent (see ADMIN_LOGIN_ENTRY_PATHS). */
const ADMIN_LOGIN_PATH = '/admin/login';

/** Origins the /api/v1/ proxy will echo as Access-Control-Allow-Origin
 * (WEB-2): the marketing host and the two auth-gated subdomains. Any
 * other Origin falls back to the marketing host. */
const ALLOWED_CORS_ORIGINS = new Set([
  'https://kasir.mu',
  'https://dashboard.kasir.mu',
  'https://admin.kasir.mu',
]);

/** URL the customer dashboard subdomain redirects to for account management. */
const CUSTOMER_ACCOUNT_URL = 'https://kasir.mu/en/account/';
/** URL the customer dashboard subdomain redirects to for login. */
const CUSTOMER_LOGIN_URL = 'https://kasir.mu/en/login';

/** Parse a named cookie value from the Cookie header. */
function getCookie(headers: Headers, name: string): string | null {
  const raw = headers.get('Cookie');
  if (!raw) return null;
  for (const pair of raw.split(';')) {
    const [k, ...v] = pair.trim().split('=');
    if (k === name) return v.join('=');
  }
  return null;
}

/**
 * Parse a named cookie value from the Cookie header, falling back to the
 * legacy cookie name during the brand migration. Returns the new cookie
 * value if present, otherwise the legacy value, or null if neither exists.
 */
function getCookieWithLegacy(headers: Headers, name: string, legacyName: string): string | null {
  return getCookie(headers, name) ?? getCookie(headers, legacyName);
}

/** The 401 every /__oz route that needs a verified session answers. */
function notSignedIn(): Response {
  return jsonResponse({ error: 'not signed in' }, 401);
}

/**
 * True only when the license server still accepts `token` as a live web
 * session (`GET /api/v1/web/me` answers 200). Any other status, a network
 * error or a timeout is 'no'.
 *
 * The session token is opaque and its store lives in the license server, so
 * the Worker cannot validate it on its own — it asks the server that issued
 * it. This is the missing half of the gate WEB-COOKIEAUTH-01: an httpOnly
 * cookie is not unforgeable, and the six paths in `PRIVILEGED_OZ_PATHS` spend
 * a Worker secret on behalf of whoever sends one.
 *
 * Fail closed. The admin SPA already depends on this API for every panel it
 * renders, so an unreachable license server does not strand a page that could
 * otherwise have loaded; it only refuses to spend secrets on an unverifiable
 * claim.
 */
async function sessionIsAccepted(token: string, env: Env): Promise<boolean> {
  // Authorization, not just authentication: /web/me answers 200 for any
  // customer tenant, so probe an admin-only route (adminAuth on the
  // licence server checks the admin tenant). perPage=1 keeps it cheap.
  const base = licenseBase(env);
  if (!base) return false;
  const url = base + '/api/v1/admin/tenants?perPage=1';
  try {
    const res = await fetch(url, {
      headers: { Authorization: `Bearer ${token}` },
      redirect: 'manual', signal: AbortSignal.timeout(5000),
    });
    return res.status === 200;
  } catch {
    return false;
  }
}
/**
 * Session Set-Cookie. With `domain`: scoped to that dashboard subdomain.
 * Without: HOST-ONLY (marketing) — an apex Domain=kasir.mu cookie would
 * also reach admin.kasir.mu (WEB-COOKIESCOPE-01).
 */
function setCookieHeader(token: string, maxAge: number, domain?: string): string {
  const scope = domain ? `Domain=${domain}; ` : '';
  return `${COOKIE_NAME}=${token}; ${scope}Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=${maxAge}`;
}

/** Set-Cookie expiring the session cookie in one scope (see setCookieHeader). */
function clearCookieHeader(domain?: string, name: string = COOKIE_NAME): string {
  const scope = domain ? `Domain=${domain}; ` : '';
  return `${name}=; ${scope}Path=/; HttpOnly; Secure; SameSite=Lax; Max-Age=0`;
}

/**
 * Redirect target for the exchange flow: the current path+query with `code`
 * removed, forced single-slash (B24) — '//evil.com' or '/\\evil.com' would
 * otherwise resolve as a protocol-relative OPEN REDIRECT. Shared by both
 * hosts; the marketing copy of this flow previously used the raw pathname.
 */
function exchangeCleanUrl(url: URL): string {
  url.searchParams.delete('code');
  const safePath = '/' + url.pathname.replace(/^[/\\]+/, '');
  const query = url.searchParams.toString();
  return safePath + (query ? '?' + query : '');
}

/**
 * One-time-code exchange (F1), shared by admin and marketing: POST the
 * code to /exchange-consume, set the httpOnly cookie, 302 clean.
 * cookieDomain: admin subdomain; marketing omits it (host-only).
 * hintDomain: marketing signed-in hint. failureLocation: host-specific.
 */
function csrfBlocked(request: Request, allowSameSite = false): boolean {
  const site = request.headers.get('sec-fetch-site');
  if (site === 'cross-site' || (!allowSameSite && site === 'same-site')) return true;
  const origin = request.headers.get('Origin');
  return !allowSameSite && !!origin && origin !== new URL(request.url).origin;
}

async function exchangeCodeForSession(opts: {
  request: Request;
  code: string;
  env: Env;
  cleanUrl: string;
  failureLocation: string;
  cookieDomain?: string;
  hintDomain?: string;
}): Promise<Response> {
  const fail = () => new Response(null, { status: 302, headers: { Location: opts.failureLocation, 'Cache-Control': 'no-store' } });
  // Login CSRF: cross-site navigation must not consume an attacker code.
  // Same-site stays allowed (marketing login -> admin ?redirect=).
  if (opts.request.method !== 'GET' || csrfBlocked(opts.request, true)) return fail();
  const base = licenseBase(opts.env);
  if (!base) return fail();
  const apiUrl = base + '/api/v1/web/exchange-consume';
  try {
    const res = await fetch(apiUrl, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ code: opts.code }),
      redirect: 'manual', signal: AbortSignal.timeout(6000),
    });
    if (res.status === 200) {
      const body = await res.json() as { token?: string };
      if (body.token) {
        const headers = new Headers({
          Location: opts.cleanUrl,
          'Cache-Control': 'no-store, no-cache, must-revalidate, max-age=0',
          'Referrer-Policy': 'no-referrer',
          'Pragma': 'no-cache',
        });
        headers.append('Set-Cookie', setCookieHeader(body.token, 30 * 24 * 3600, opts.cookieDomain));
        if (opts.hintDomain) {
          headers.append('Set-Cookie', signedInHintHeader(opts.hintDomain, true));
        }
        return new Response(null, { status: 302, headers });
      }
    }
  } catch {
    // Exchange failed — fall through to the failure redirect.
  }
  return fail();
}

/**
 * /__oz/session, both hosts. Cookie present: licence GET
 * /api/v1/web/session (non-touching probe) -> {signedIn,email,token}
 * (token legacy deploy A); 401 = dead, expire cookie all scopes + hint;
 * any other upstream outcome fails OPEN on presence, email null (a
 * licence blip must not sign everyone out). No cookie: no upstream call.
 */
async function sessionResponse(request: Request, env: Env, hintDomain?: string, cookieScopes: Array<string | undefined> = []): Promise<Response> {
  // Same-origin page JS only (absent/none = navigation/non-browser).
  const site = request.headers.get('sec-fetch-site');
  if (request.method !== 'GET' || (site && site !== 'same-origin' && site !== 'none')) {
    return new Response(JSON.stringify({ signedIn: false, email: null, token: null }), { status: 403, headers: JSON_HEADERS });
  }
  const token = getCookieWithLegacy(request.headers, COOKIE_NAME, LEGACY_COOKIE_NAME);
  const headers = new Headers(JSON_HEADERS);
  let signedIn = Boolean(token);
  let email: string | null = null;
  const base = licenseBase(env);
  // A refused base URL is misconfiguration, not a licence blip:
  // fail closed (signed-out, token withheld) but keep the cookie,
  // so repairing the env value restores the session.
  if (token && !base) signedIn = false;
  if (token && base) {
    try {
      const res = await fetch(base + '/api/v1/web/session', {
        headers: { Authorization: `Bearer ${token}` },
        redirect: 'manual', signal: AbortSignal.timeout(3000),
      });
      if (res.status === 401) {
        signedIn = false;
        for (const scope of cookieScopes) {
          headers.append('Set-Cookie', clearCookieHeader(scope));
          headers.append('Set-Cookie', clearCookieHeader(scope, LEGACY_COOKIE_NAME));
        }
      } else if (res.status === 200) {
        const body = await res.json() as Record<string, unknown>;
        if (body && typeof body === 'object' && typeof body.email === 'string' && body.email.trim()
          && typeof body.expires_at === 'string' && typeof body.absolute_expires_at === 'string') {
          email = body.email;
        }
      }
    } catch { /* fail open on presence */ }
  }
  if (hintDomain) headers.append('Set-Cookie', signedInHintHeader(hintDomain, signedIn));
  return new Response(JSON.stringify({ signedIn, email, token: signedIn ? token : null }), { headers });
}

/**
 * /__oz/logout, shared by both hosts: revoke the licence session with
 * the cookie Bearer (bounded), expire the httpOnly cookie in every
 * scope in `cookieScopes`, then 302 to `location`. Admin is strict:
 * revocation failure is 502 with the cookie KEPT for retry (a live
 * admin token must not be stranded by a cookie-only clear); marketing
 * always clears (local sign-out guaranteed).
 */
async function logoutResponse(opts: {
  request: Request; env: Env; strictRevoke?: boolean;
  location: string;
  cookieScopes: Array<string | undefined>;
  hintDomain?: string;
}): Promise<Response> {
  // Logout CSRF: POST + same-origin only.
  if (opts.request.method !== 'POST' || csrfBlocked(opts.request)) {
    const status = opts.request.method !== 'POST' ? 405 : 403;
    return new Response(null, { status, headers: { Allow: 'POST', 'Cache-Control': 'no-store' } });
  }
  const token = getCookieWithLegacy(opts.request.headers, COOKIE_NAME, LEGACY_COOKIE_NAME);
  const base = licenseBase(opts.env);
  if (token) {
    let revoked = false;
    if (base) try {
      const res = await fetch(base + '/api/v1/web/logout', {
        method: 'POST', headers: { Authorization: `Bearer ${token}`, Origin: 'https://kasir.mu' },
        redirect: 'manual', signal: AbortSignal.timeout(3000),
      });
      revoked = res.ok;
    } catch { /* handled by host policy below */ }
    if (!revoked && opts.strictRevoke) return jsonResponse({ error: 'logout failed' }, 502);
  }
  const headers = new Headers({
    Location: opts.location,
    'Cache-Control': 'no-store, no-cache, must-revalidate, max-age=0',
    'Referrer-Policy': 'no-referrer',
    'Pragma': 'no-cache',
  });
  for (const scope of opts.cookieScopes) {
    headers.append('Set-Cookie', clearCookieHeader(scope));
    // Legacy cookie is still read on every gate; logout must expire it in
    // the same scopes or a legacy browser stays signed in after logout.
    headers.append('Set-Cookie', clearCookieHeader(scope, LEGACY_COOKIE_NAME));
  }
  if (opts.hintDomain) {
    headers.append('Set-Cookie', signedInHintHeader(opts.hintDomain, false));
  }
  return new Response(null, { status: 302, headers });
}


// BFF deploy-A (additive): /__oz/auth/* + /__oz/api/* proxy; new clients
// never hold the token. Legacy residue inventory (deploy B removes, in
// one deliberate commit): sessionResponse token field, LEGACY_COOKIE_NAME
// read (retire only if logs show no legacy traffic), session.ts storage
// scrub stays. No browser fetch reaches the licence origin (enterprise
// trial proxies below), so neither CSP carries it.
// Allowlist method+pattern on raw pathname, default deny; upstream URL from
// the allowlist entry; inbound Authorization/Cookie never forwarded.
const BFF_MINT = new Set(['login', 'verify-otp', 'reset-password']);
const BFF_ANON = new Set(['request-otp', 'register', 'request-password-reset']);
const BFF_API: Array<[string, RegExp]> = [
  ['GET', /^web\/(me|devices|identities)$/],
  ['POST', /^web\/(set-password|subscription\/(pause|resume))$/],
  ['POST', /^web\/devices\/[^/.]+\/revoke$/],
  ['DELETE', /^web\/identities\/[^/.]+$/],
  ['POST', /^(pairing\/claim|midtrans\/snap)$/],
];
function bffCsrfOk(request: Request): boolean {
  // Exact Origin + same-origin metadata + custom header (CSRF layers).
  const site = request.headers.get('sec-fetch-site');
  return request.headers.get('Origin') === new URL(request.url).origin
    && (!site || site === 'same-origin')
    && request.headers.get('X-Oz-Bff') === '1';
}
async function bffProxy(opts: {
  request: Request; env: Env; upstreamPath: string; token?: string | null;
  mint?: boolean; trial?: boolean; cookieDomain?: string; hintDomain?: string;
}): Promise<Response> {
  const { request } = opts;
  const mutating = request.method !== 'GET';
  if (mutating && !bffCsrfOk(request)) return jsonResponse({ error: 'forbidden' }, 403);
  if (!mutating) {
    const site = request.headers.get('sec-fetch-site');
    if (site && site !== 'same-origin') return jsonResponse({ error: 'forbidden' }, 403);
  }
  let body: string | undefined;
  if (mutating) {
    const ct = (request.headers.get('Content-Type') ?? '').split(';')[0].trim().toLowerCase();
    body = await request.text();
    if (body && ct !== 'application/json') return jsonResponse({ error: 'Expected application/json' }, 415);
    if (body.length > (opts.trial ? 4096 : 256 * 1024)) return jsonResponse({ error: 'Payload too large' }, 413);
    if (opts.trial) {
      // Shape-validate + rebuild: extra fields dropped, generic errors.
      let v: { approval_code?: unknown; email?: unknown };
      try { v = JSON.parse(body) as typeof v; } catch { return jsonResponse({ error: 'Invalid request' }, 400); }
      const code = typeof v?.approval_code === 'string' ? v.approval_code.trim() : '';
      const email = typeof v?.email === 'string' ? v.email.trim().toLowerCase() : '';
      if (code.length < 8 || code.length > 128 || email.length > 254 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
        return jsonResponse({ error: 'Invalid request' }, 400);
      }
      body = JSON.stringify({ approval_code: code, email });
    }
  }
  const headers = new Headers({ Origin: 'https://kasir.mu' });
  if (body) headers.set('Content-Type', 'application/json');
  if (opts.token) headers.set('Authorization', `Bearer ${opts.token}`);
  const cfIp = request.headers.get('CF-Connecting-IP');
  if (cfIp) headers.set('X-Forwarded-For', cfIp);
  const base = licenseBase(opts.env);
  if (!base) {
    return jsonResponse({ error: opts.trial ? 'enterprise trial unavailable' : 'license api unreachable' }, 502);
  }
  let res: Response;
  try {
    res = await fetch(base + opts.upstreamPath, {
      method: request.method, headers, body: body || undefined,
      redirect: 'manual', signal: AbortSignal.timeout(15000),
    });
  } catch {
    return jsonResponse({ error: 'license api unreachable' }, 502);
  }
  if (isRedirect(res)) {
    return jsonResponse({ error: opts.trial ? 'enterprise trial unavailable' : 'license api unreachable' }, 502);
  }
  const respHeaders = new Headers(JSON_HEADERS);
  const retry = res.headers.get('Retry-After');
  if (retry) respHeaders.set('Retry-After', retry);
  const text = await res.text();
  if (opts.trial) {
    // Key only on validated success; raw upstream errors never reach JS.
    if (res.status === 200 && text.length <= 16384) {
      let v: { license_key?: unknown };
      try { v = JSON.parse(text) as typeof v; } catch { v = {}; }
      if (typeof v.license_key === 'string' && v.license_key && v.license_key.length <= 256) {
        return jsonResponse({ license_key: v.license_key });
      }
    }
    if ([400, 403, 409, 429].includes(res.status)) {
      return new Response(JSON.stringify({ error: 'enterprise trial request failed' }), { status: res.status, headers: respHeaders });
    }
    return jsonResponse({ error: 'enterprise trial unavailable' }, 502);
  }
  if (opts.mint && res.status === 200) {
    let parsed: Record<string, unknown>;
    try { parsed = JSON.parse(text) as Record<string, unknown>; } catch { parsed = {}; }
    const token = parsed.token;
    if (typeof token !== 'string' || !token) return jsonResponse({ error: 'license api unreachable' }, 502);
    delete parsed.token;
    respHeaders.append('Set-Cookie', setCookieHeader(token, 30 * 24 * 3600, opts.cookieDomain));
    if (opts.hintDomain) respHeaders.append('Set-Cookie', signedInHintHeader(opts.hintDomain, true));
    return new Response(JSON.stringify(parsed), { status: 200, headers: respHeaders });
  }
  return new Response(text, { status: res.status, headers: respHeaders });
}
/** Route /__oz/auth/* and /__oz/api/*; null = not a BFF path. */
async function bffRoute(request: Request, env: Env, url: URL, cookieDomain?: string, hintDomain?: string): Promise<Response | null> {
  const auth = /^\/__oz\/auth\/([a-z-]+)$/.exec(url.pathname);
  const api = /^\/__oz\/api\/(.+)$/.exec(url.pathname);
  if (!auth && !api) return null;
  if (/%(?:2f|5c|2e)/i.test(url.pathname)) return jsonResponse({ error: 'not found' }, 404);
  const token = getCookieWithLegacy(request.headers, COOKIE_NAME, LEGACY_COOKIE_NAME);
  if (auth) {
    const name = auth[1];
    if (request.method !== 'POST') return jsonResponse({ error: 'not found' }, 404);
    if (BFF_MINT.has(name) || BFF_ANON.has(name)) {
      return bffProxy({ request, env, upstreamPath: `/api/v1/web/${name}`, mint: BFF_MINT.has(name), cookieDomain, hintDomain });
    }
    if (name === 'exchange-issue') {
      if (!bffCsrfOk(request)) return jsonResponse({ error: 'forbidden' }, 403);
      if (!token) return notSignedIn();
      return bffProxy({ request, env, upstreamPath: '/api/v1/web/exchange-issue', token });
    }
    return jsonResponse({ error: 'not found' }, 404);
  }
  const rest = api![1];
  if (!BFF_API.some(([m, re]) => m === request.method && re.test(rest))) {
    return jsonResponse({ error: 'not found' }, 404);
  }
  if (request.method !== 'GET' && !bffCsrfOk(request)) return jsonResponse({ error: 'forbidden' }, 403);
  if (!token) return notSignedIn();
  return bffProxy({ request, env, upstreamPath: `/api/v1/${rest}${url.search}`, token });
}


/** Controlled answer when the ASSETS binding itself throws. */
function assetsUnavailable(): Response {
  return new Response('Bad Gateway', {
    status: 502,
    headers: {
      'Content-Type': 'text/plain; charset=utf-8',
      'Cache-Control': 'no-store',
      'X-Content-Type-Options': 'nosniff',
    },
  });
}

/**
 * ASSETS.fetch that never throws into the handler: a binding failure is a
 * controlled 502, not an unhandled-exception page. Callers that wrap the
 * result (withStrictCSP) wrap the 502 too, keeping admin headers intact.
 */
async function assetsFetch(env: Env, request: Request): Promise<Response> {
  try {
    return await env.ASSETS.fetch(request);
  } catch {
    return assetsUnavailable();
  }
}

/**
 * Wrap a response with the strict CSP for admin/dashboard subdomains
 * (hardening F2): no framing, no referrer leak. Applied to the SPA pages
 * and the admin login page — never the marketing site (which needs
 * 'unsafe-inline' for its Astro inline scripts).
 *
 * R3: `script-src` no longer carries 'unsafe-inline'. The retired
 * dashboard SPA bootstrapped through inline islands, but the remaining
 * auth-gated pages (website/public/admin/*) load every script from an
 * external file (theme.js, admin-utils.js, admin.js, login.js), so inline
 * script injection is blocked outright.
 */
function withStrictCSP(resp: Response): Response {
  const strictCSP = [
    "default-src 'none'",
    "script-src 'self' https://static.cloudflareinsights.com",
    "style-src 'self' 'unsafe-inline' https://fonts.googleapis.com",
    "img-src 'self' data:",
    "font-src 'self' data: https://fonts.gstatic.com",
    "connect-src 'self' https://kasir.mu https://dashboard.kasir.mu https://open.er-api.com",
    "object-src 'none'",
    "base-uri 'self'",
    "form-action 'self'",
    "frame-ancestors 'none'",
  ].join('; ');
  // Copy the asset response headers into a fresh Headers object and use
  // .set() so the strict CSP REPLACES the marketing one instead of being
  // appended as a second header (two CSPs would be enforced as an
  // intersection, breaking connect-src for the FX rate API).
  const headers = new Headers(resp.headers);
  headers.set('Content-Security-Policy', strictCSP);
  headers.set('X-Frame-Options', 'DENY');
  headers.set('Referrer-Policy', 'no-referrer');
  headers.set('X-Content-Type-Options', 'nosniff');
  headers.set('Strict-Transport-Security', HSTS);
  // SEO: every response on this path is an auth-gated surface. Without this,
  // admin.kasir.mu is a soft-404 — the gate below rewrites ANY unauthenticated
  // path to /admin/login with a 200, so an unbounded URL space serves
  // byte-identical HTML (no `robots` meta, no canonical). noindex is the
  // correct tool; a robots.txt Disallow would hide the tag instead of acting
  // on it. See docs/records/seo-robots-llms-review-19-09-26.md §1.3 R4.
  headers.set('X-Robots-Tag', 'noindex');
  // SPA HTML is auth-gated — never cache it at the edge so a deploy (or a
  // session state change) is reflected immediately (M6).
  headers.set('Cache-Control', 'no-store, no-cache, must-revalidate, max-age=0');
  return new Response(resp.body, { status: resp.status, headers });
}

/**
 * Static assets: /_astro/* content-hashed -> immutable 1y; rest
 * must-revalidate so HTML/unfingerprinted assets reflect deploys.
 * No media=print stylesheet deferral (mobile FOUC, removed 3b505842).
 */
async function serveStatic(request: Request, env: Env): Promise<Response> {
  const url = new URL(request.url);
  const resp = await assetsFetch(env, request);

  // Copy original headers into a plain object we can pass to the Response
  // constructor. Using resp.headers directly sometimes fails in Workers
  // because the Headers object is tied to the original body stream.
  const headers: Record<string, string> = {};
  resp.headers.forEach((v, k) => { headers[k] = v; });

  headers['strict-transport-security'] = HSTS;
  if (resp.ok && url.pathname.startsWith('/_astro/')) {
    headers['cache-control'] = 'public, max-age=31536000, immutable';
  }

  return new Response(resp.body, { status: resp.status, headers });
}

/**
 * CSP report-only collection (H3 trial). The stricter Report-Only policy in
 * public/_headers posts violations here. Logging is deliberately minimal:
 * directive + blocked-uri token/origin + document PATH only — never query
 * strings, script samples, or referrers (PII surface). Per-isolate cap so a
 * report flood cannot spam logs; excess reports still 204.
 */
let cspReportWindowStart = 0;
let cspReportCount = 0;
async function handleCspReport(request: Request): Promise<Response> {
  if (request.method !== 'POST') return new Response(null, { status: 405 });
  try {
    // Stream-cap the body: never buffer an unbounded attacker payload.
    const reader = request.body?.getReader();
    let text = '';
    if (reader) {
      const decoder = new TextDecoder();
      while (text.length < 4096) {
        const { done, value } = await reader.read();
        if (done) break;
        text += decoder.decode(value, { stream: true });
      }
      await reader.cancel().catch(() => {});
      text = text.slice(0, 4096);
    }
    const parsed = JSON.parse(text) as Record<string, unknown>;
    // report-uri shape: {"csp-report": {...}}; report-to shape: [{body:{...}}]
    const raw = Array.isArray(parsed)
      ? (parsed[0] as Record<string, unknown>)?.body
      : (parsed['csp-report'] ?? parsed);
    const r = (raw ?? {}) as Record<string, unknown>;
    const directive = String(r['violated-directive'] ?? r['effectiveDirective'] ?? 'unknown').slice(0, 64);
    const blockedRaw = String(r['blocked-uri'] ?? r['blockedURL'] ?? '').slice(0, 256);
    let blocked = blockedRaw;
    try { blocked = new URL(blockedRaw).origin; } catch { /* token like "inline"/"eval" */ }
    let docPath = '';
    try { docPath = new URL(String(r['document-uri'] ?? r['documentURL'] ?? '')).pathname; } catch { /* keep empty */ }
    const now = Date.now();
    if (now - cspReportWindowStart > 60_000) { cspReportWindowStart = now; cspReportCount = 0; }
    if (cspReportCount++ < 60) {
      const clean = (v: string) => v.replace(/[^\w.:/-]/g, '_');
      console.log(`csp-report-only directive=${clean(directive)} blocked=${clean(blocked)} doc=${clean(docPath)}`);
    }
  } catch { /* garbage body: still 204, browsers must not retry */ }
  return new Response(null, { status: 204 });
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url);
    const hostname = url.hostname;

    // ── Canonical origin: https on the apex ──────────────────────────
    // Two things a request must be to reach content, both answered in ONE hop
    // rather than as a chain:
    //   http://<host>/…        → https://<same host>/…   (the scheme is not a
    //                            content decision, and the same page over http
    //                            is duplicate content on an insecure scheme)
    //   https://www.kasir.mu/… → https://kasir.mu/…      (the alias owns no
    //                            content of its own — see WWW_HOST)
    // The host is preserved for everything that is not www, so
    // http://admin.kasir.mu/settings lands back on the admin host, not on the
    // marketing site.
    //
    // Must come first: every later branch (robots.txt, the dashboard redirect,
    // the admin gate) assumes a host and scheme that own their own content.
    // MEASURED 2026-09-23 before this: http://kasir.mu/en/ answered 200
    // (CF-Cache-Status HIT, no Strict-Transport-Security), and the zone's
    // `always_use_https` setting reads "off", so the redirect cannot be assumed
    // from the edge. www answered 522 on every path.
    const canonicalHost = hostname === WWW_HOST ? MARKETING_HOST : hostname;
    if (url.protocol !== 'https:' || hostname !== canonicalHost) {
      // B24: single-slash, same rule as the exchange redirect below. A path like
      // '//evil.com' would otherwise make the Location header protocol-relative
      // and turn the canonical redirect into an OPEN REDIRECT.
      const path = '/' + url.pathname.replace(/^[/\\]+/, '');
      // 301 for the methods a crawler uses; 308 for the rest so an API POST is
      // not silently replayed as a GET by the redirect itself (a 301 on POST is
      // allowed to become a GET, which would turn /api/contact into a 405).
      const method = request.method.toUpperCase();
      const status = method === 'GET' || method === 'HEAD' ? 301 : 308;
      return new Response(null, {
        status,
        headers: {
          Location: `https://${canonicalHost}${path}${url.search}`,
          // A permanent canonical redirect is meant to be cached; nothing here
          // varies per visitor.
          'Cache-Control': 'public, max-age=3600',
        },
      });
    }

    if (url.pathname === '/__oz/csp-report') return handleCspReport(request);

    // ── Crawler policy on the auth subdomains (R3) ────────────────────
    // robots.txt is per-authority: kasir.mu/robots.txt governs nothing on
    // admin.kasir.mu or dashboard.kasir.mu, and neither can inherit it.
    // Measured before this: admin.kasir.mu/robots.txt returned 200 text/html
    // (the login page) and dashboard.kasir.mu/robots.txt 302'd to an HTML
    // page — in both cases a crawler sees "no robots.txt" and treats the host
    // as fully crawlable. This must come BEFORE the dashboard redirect and
    // the admin gate below, both of which would otherwise swallow the path.
    // The marketing host's own robots.txt is a static file in public/ and is
    // deliberately left to the asset layer.
    if (url.pathname === '/robots.txt' && SUBDOMAIN_HOSTS.has(hostname)) {
      return new Response(SUBDOMAIN_ROBOTS, {
        headers: {
          'Content-Type': 'text/plain; charset=utf-8',
          'Cache-Control': 'public, max-age=3600',
        },
      });
    }

    // ── Customer dashboard subdomain redirect ─────────────────────────
    // dashboard.kasir.mu is no longer a separate SPA; it redirects
    // transparently to the fully-featured account portal on the marketing
    // host (kasir.mu/en/account/). This eliminates the cookie isolation
    // problem (separate Domain=dashboard.kasir.mu) and removes the
    // fragile vanilla-JS duplicate of AccountView.tsx.
    if (hostname === CUSTOMER_DASHBOARD_HOST) {
      const isLoginPath = url.pathname.includes('login');
      const target = isLoginPath ? CUSTOMER_LOGIN_URL : CUSTOMER_ACCOUNT_URL;
      return redirectNoStore(target);
    }

    // ── Hostname-based auth gate ──────────────────────────────────
    if (DASHBOARD_HOSTS.has(hostname)) {
      // ── API Proxy to license server (resolves CORS and in-handler Origin checks) ──
      if (url.pathname.startsWith('/api/v1/')) {
        // BFF admin proxy: only admin/*, explicit methods. Worker injects
        // Bearer from the httpOnly cookie; inbound Authorization/Cookie
        // never forwarded. Login paths left for /__oz/auth/* mint (the
        // token must never reach JS). Mutations need the CSRF layers.
        const adminPath = url.pathname.startsWith('/api/v1/admin/');
        if (!adminPath || /%(?:2f|5c|2e)/i.test(url.pathname)
          || !['GET', 'POST', 'PATCH', 'DELETE'].includes(request.method)) {
          return jsonResponse({ error: 'not found' }, 404);
        }
        const token = getCookieWithLegacy(request.headers, COOKIE_NAME, LEGACY_COOKIE_NAME);
        if (!token) return notSignedIn();
        if (request.method !== 'GET' && !bffCsrfOk(request)) {
          return jsonResponse({ error: 'forbidden' }, 403);
        }
        if (request.method === 'GET') {
          const site = request.headers.get('sec-fetch-site');
          if (site && site !== 'same-origin') return jsonResponse({ error: 'forbidden' }, 403);
        }
        const reqHeaders = new Headers({ Origin: 'https://kasir.mu', Authorization: `Bearer ${token}` });
        const ct = request.headers.get('Content-Type');
        if (ct) reqHeaders.set('Content-Type', ct);
        const cfIp = request.headers.get('CF-Connecting-IP');
        if (cfIp) reqHeaders.set('X-Forwarded-For', cfIp);
        const base = licenseBase(env);
        if (!base) return jsonResponse({ error: 'license api unreachable' }, 502);
        let res: Response;
        try {
          res = await fetch(base + url.pathname + url.search, {
            method: request.method, headers: reqHeaders,
            body: request.method === 'GET' ? undefined : request.body,
            redirect: 'manual', signal: AbortSignal.timeout(30000),
          });
        } catch {
          return jsonResponse({ error: 'license api unreachable' }, 502);
        }
        if (isRedirect(res)) return jsonResponse({ error: 'license api unreachable' }, 502);
        const respHeaders = new Headers(res.headers);
        respHeaders.delete('Set-Cookie');
        respHeaders.set('Cache-Control', 'no-store');
        return new Response(res.body, { status: res.status, headers: respHeaders });
      }

      const bffAdmin = await bffRoute(request, env, url, hostname);
      if (bffAdmin) return bffAdmin;

      // ── Redirect marketing auth pages to the marketing host (fixes 404s) ──
      if (url.pathname.startsWith('/en/login') || url.pathname.startsWith('/id/login')) {
        const target = `https://${MARKETING_HOST}${url.pathname}${url.search}`;
        return new Response(null, { status: 302, headers: { Location: target } });
      }


      const sessionCookie = getCookieWithLegacy(request.headers, COOKIE_NAME, LEGACY_COOKIE_NAME);

      // Step 1: One-time exchange code (hardening F1). The login page
      // authenticates at the license server, gets a short-lived single-use
      // code via /exchange-issue, and redirects here with ?code=<code>.
      // The Worker POSTs the code to /exchange-consume to receive the real
      // session token, sets the httpOnly cookie, and redirects to clean URL.
      // The real session token never appears in a URL.
      const codeParam = url.searchParams.get('code');
      if (codeParam) {
        const cleanUrl = exchangeCleanUrl(url);
        // Failure stays on THIS host (B24): the no-session gate below serves
        // the login page locally, where the /api/v1/ proxy lives, and the
        // original destination survives the re-login round-trip.
        return exchangeCodeForSession({
          request,
          code: codeParam,
          env,
          cleanUrl,
          failureLocation: cleanUrl,
          cookieDomain: hostname,
        });
      }

      // Step 1b: session identity query (see sessionResponse).
      if (url.pathname === SESSION_PATH) {
        return sessionResponse(request, env, undefined, [hostname]);
      }
      // Step 1b-2: the shared session gate for every route below that spends
      // a Worker secret or probes the internet on the admin's behalf.
      // WEB-COOKIEAUTH-01 (live-measured 2026-12-10): these handlers used to
      // test only that the cookie EXISTED, so a fabricated value reached the
      // upstream with NF_API_KEY / CF_API_KEY. The token is validated against
      // the license server that minted it; a rejected, unreadable or
      // unreachable one closes the door before any upstream call.
      if (PRIVILEGED_OZ_PATHS.has(url.pathname)) {
        if (!sessionCookie || !(await sessionIsAccepted(sessionCookie, env))) {
          return notSignedIn();
        }
      }

      // Step 1b-2: NF_LOGS_PATH — platform logs for the Health tab. The
      // Northflank key lives in a Worker secret (NF_API_KEY); the browser
      // only ever talks to this same-origin endpoint, which requires the
      // admin session cookie like every other /__oz route on this host.
      // queryType=range + direction=backward + lineLimit returns the most
      // recent lines from the running pod(s); the worker sorts ascending
      // so the panel reads chronologically (oldest at top).
      if (url.pathname === NF_LOGS_PATH) {
        if (!env.NF_API_KEY) {
          return jsonResponse({ error: 'log proxy not configured (missing NF_API_KEY)' }, 503);
        }
        const requested = parseInt(url.searchParams.get('lines') ?? '100', 10);
        const lineLimit = Math.min(Math.max(Number.isFinite(requested) ? requested : 100, 1), 500);
        const target = `https://api.northflank.com/v1/projects/${NF_PROJECT}/services/${NF_SERVICE}/logs` +
          `?queryType=range&duration=86400&lineLimit=${lineLimit}&direction=backward`;
        try {
          const nfRes = await fetch(target, {
            headers: { Authorization: `Bearer ${env.NF_API_KEY}` },
            redirect: 'manual', signal: AbortSignal.timeout(8000),
          });
          if (!nfRes.ok) {
            const detail = nfRes.status === 401
              ? 'Northflank denied the log read — the logging API role needs Project > Services > Deployment > View Observability'
              : `Northflank responded ${nfRes.status}`;
            return healthError(detail);
          }
          const nfBody = await nfRes.json() as { data?: Array<{ ts?: string; log?: string; containerId?: string }> };
          const raw = Array.isArray(nfBody.data) ? nfBody.data : [];
          const out = raw
            .map(l => ({ ts: String(l.ts ?? ''), log: String(l.log ?? ''), containerId: String(l.containerId ?? '') }))
            .sort((a, b) => a.ts.localeCompare(b.ts))
            .slice(-lineLimit);
          return jsonResponse({ ok: true, lines: out });
        } catch {
          return healthError('could not reach Northflank');
        }
      }

      // Step 1b-3: CF_DEPLOYS_PATH — Cloudflare deployment history for the
      // Health tab (same trust shape as NF_LOGS_PATH: the API token is a
      // Worker secret, the browser only talks to this session-gated route).
      // Returns the latest deployments (message, author, trigger, version)
      // newest-first; capped at 10 entries.
      if (url.pathname === CF_DEPLOYS_PATH) {
        if (!env.CF_API_KEY) {
          return jsonResponse({ error: 'deployments proxy not configured (missing CF_API_KEY)' }, 503);
        }
        const cfUrl = `https://api.cloudflare.com/client/v4/accounts/${env.CLOUDFLARE_ACCOUNT_ID}/workers/scripts/${CF_SCRIPT_NAME}/deployments`;
        try {
          const cfRes = await fetch(cfUrl, {
            headers: { Authorization: `Bearer ${env.CF_API_KEY}` },
            redirect: 'manual', signal: AbortSignal.timeout(8000),
          });
          if (!cfRes.ok) {
            return healthError(`Cloudflare responded ${cfRes.status}`);
          }
          const cfBody = await cfRes.json() as {
            success?: boolean;
            errors?: Array<{ message?: string }>;
            result?: { deployments?: Array<{
              id?: string; created_on?: string; author_email?: string; source?: string;
              annotations?: Record<string, string>;
              versions?: Array<{ version_id?: string; percentage?: number }>;
            }> };
          };
          if (!cfBody.success) {
            const msg = cfBody.errors && cfBody.errors[0] && cfBody.errors[0].message ? `: ${cfBody.errors[0].message}` : '';
            return healthError(`Cloudflare API error${msg}`);
          }
          const deploys = (cfBody.result?.deployments ?? []).slice(0, 10).map(d => ({
            id: String(d.id ?? ''),
            time: String(d.created_on ?? ''),
            author: String(d.author_email ?? ''),
            trigger: String(d.annotations?.['workers/triggered_by'] ?? 'deployment'),
            message: String(d.annotations?.['workers/message'] ?? ''),
            versionId: String(d.versions?.[0]?.version_id ?? ''),
          }));
          return jsonResponse({ ok: true, deploys });
        } catch {
          return healthError('could not reach Cloudflare');
        }
      }

      // Step 1b-4: NF_STATUS_PATH — service metadata for the Health tab.
      // Returns only status fields the panel needs (deployment state,
      // running git sha, branch, region, instances) — the full service
      // payload is deliberately NOT relayed.
      if (url.pathname === NF_STATUS_PATH) {
        if (!env.NF_API_KEY) return jsonResponse({ error: 'status proxy not configured (missing NF_API_KEY)' }, 503);
        try {
          const res = await fetch(`https://api.northflank.com/v1/projects/${NF_PROJECT}/services/${NF_SERVICE}`, {
            headers: { Authorization: `Bearer ${env.NF_API_KEY}` },
            redirect: 'manual', signal: AbortSignal.timeout(8000),
          });
          if (!res.ok) {
            return healthError(`Northflank responded ${res.status}`);
          }
          const b = await res.json() as {
            data?: {
              serviceType?: string;
              deployment?: { instances?: number; internal?: { deployedSHA?: string; branch?: string; updatedAt?: string }; lastTransitionTime?: string };
              status?: { build?: { status?: string; lastTransitionTime?: string }; deployment?: { status?: string; reason?: string; lastTransitionTime?: string } };
              cluster?: { id?: string };
            };
          };
          const s = b.data ?? {};
          return jsonResponse({
            ok: true,
            status: {
              serviceType: String(s.serviceType ?? ''),
              deploymentStatus: String(s.status?.deployment?.status ?? ''),
              deploymentReason: String(s.status?.deployment?.reason ?? ''),
              deploymentAt: String(s.status?.deployment?.lastTransitionTime ?? ''),
              buildStatus: String(s.status?.build?.status ?? ''),
              buildAt: String(s.status?.build?.lastTransitionTime ?? ''),
              deployedSha: String(s.deployment?.internal?.deployedSHA ?? ''),
              branch: String(s.deployment?.internal?.branch ?? ''),
              updatedAt: String(s.deployment?.internal?.updatedAt ?? ''),
              region: String(s.cluster?.id ?? ''),
              instances: Number(s.deployment?.instances ?? 0),
            },
          });
        } catch {
          return healthError('could not reach Northflank');
        }
      }

      // Step 1b-5: UPTIME_PATH — the ONLY surface probeable from inside
      // the Worker (edge vantage): the Northflank license API, which lives
      // on a different zone. Everything on the kasir.mu zone is
      // unprobeable from here: same-zone subrequests bypass Workers
      // routes and fall through to a nonexistent origin (dashboard/admin
      // are Worker routes) or an orange-to-orange apex — both bogus 522s
      // (a workers.dev self-fetch loops the same way). Those three are
      // probed from the BROWSER instead (admin.js no-cors fetch, allowed
      // by the CSP's first-party connect-src entries).
      if (url.pathname === UPTIME_PATH) {
        const checks = await Promise.all([['license api', 'https://license.kasir.mu/api/health']].map(async ([name, target]) => {
          const t0 = Date.now();
          try {
            const res = await fetch(target, { method: 'GET', redirect: 'manual', signal: AbortSignal.timeout(6000) });
            const ms = Date.now() - t0;
            const up = res.status < 500 && !isRedirect(res);
            return { name, up, ms, status: res.status, error: up ? '' : `HTTP ${res.status}`, vantage: 'edge' };
          } catch (e) {
            return { name, up: false, ms: Date.now() - t0, status: 0, error: e instanceof Error ? e.message : 'network error', vantage: 'edge' as const };
          }
        }));
        return jsonResponse({ ok: true, checks });
      }

      // Step 1b-6: WORKER_LOGS_PATH — this Worker's own runtime logs via
      // the Cloudflare observability query API (wrangler.toml has
      // [observability.logs] enabled). Returns the last hour of events,
      // newest first, trimmed to the fields the panel renders.
      if (url.pathname === WORKER_LOGS_PATH) {
        if (!env.CF_API_KEY) return jsonResponse({ error: 'worker logs proxy not configured (missing CF_API_KEY)' }, 503);
        try {
          const to = Date.now();
          const from = to - 3600000;
          const qBody = JSON.stringify({
            queryId: 'oz-admin-health-' + to,
            view: 'events',
            limit: 100,
            timeframe: { from, to },
            parameters: { datasets: ['cloudflare-workers'], limit: 100 },
          });
          const res = await fetch(`https://api.cloudflare.com/client/v4/accounts/${env.CLOUDFLARE_ACCOUNT_ID}/workers/observability/telemetry/query`, {
            method: 'POST',
            headers: { Authorization: `Bearer ${env.CF_API_KEY}`, 'Content-Type': 'application/json' },
            body: qBody,
            redirect: 'manual', signal: AbortSignal.timeout(10000),
          });
          if (!res.ok) {
            return healthError(`Cloudflare responded ${res.status}`);
          }
          const b = await res.json() as {
            success?: boolean;
            result?: { events?: { events?: Array<{
              timestamp?: number;
              source?: { level?: string; message?: string };
              $workers?: { event?: { outcome?: string; request?: { url?: string; method?: string }; response?: { status?: number } } };
            }> } };
          };
          if (!b.success) {
            return healthError('Cloudflare telemetry query failed');
          }
          const evs = b.result?.events?.events ?? [];
          const events = evs
            .map(e => ({
              ts: new Date(Number(e.timestamp) || 0).toISOString(),
              level: String(e.source?.level ?? 'info'),
              message: String(e.source?.message ?? ''),
              outcome: String(e.$workers?.event?.outcome ?? ''),
              status: Number(e.$workers?.event?.response?.status ?? 0) || 0,
            }))
            .filter(e => e.ts !== '1970-01-01T00:00:00.000Z')
            .sort((a, c) => c.ts.localeCompare(a.ts))
            .slice(0, 100);
          return jsonResponse({ ok: true, events });
        } catch {
          return healthError('could not reach Cloudflare');
        }
      }

      // Step 1b-7: TRAFFIC_PATH — requests + errors per minute for the
      // last 24h from the Workers GraphQL analytics dataset. The worker
      // aggregates into the buckets the sparkline needs.
      if (url.pathname === TRAFFIC_PATH) {
        if (!env.CF_API_KEY) return jsonResponse({ error: 'traffic proxy not configured (missing CF_API_KEY)' }, 503);
        try {
          const nowIso = new Date().toISOString().slice(0, 19) + 'Z';
          const fromIso = new Date(Date.now() - 86400000).toISOString().slice(0, 19) + 'Z';
          const gql = {
            query: 'query($acct:String!,$script:String!,$from:Time!,$to:Time!){viewer{accounts(filter:{accountTag:$acct}){workersInvocationsAdaptive(limit:10000,filter:{scriptName:$script,datetime_geq:$from,datetime_leq:$to},orderBy:[datetimeMinute_ASC]){sum{requests errors}dimensions{datetimeMinute}}}}}',
            variables: { acct: env.CLOUDFLARE_ACCOUNT_ID ?? '', script: CF_SCRIPT_NAME, from: fromIso, to: nowIso },
          };
          const res = await fetch('https://api.cloudflare.com/client/v4/graphql', {
            method: 'POST',
            headers: { Authorization: `Bearer ${env.CF_API_KEY}`, 'Content-Type': 'application/json' },
            body: JSON.stringify(gql),
            redirect: 'manual', signal: AbortSignal.timeout(10000),
          });
          if (!res.ok) {
            return healthError(`Cloudflare responded ${res.status}`);
          }
          const g = await res.json() as {
            errors?: Array<{ message?: string }>;
            data?: { viewer?: { accounts?: Array<{ workersInvocationsAdaptive?: Array<{ sum?: { requests?: number; errors?: number }; dimensions?: { datetimeMinute?: string } }> }> } };
          };
          if (g.errors && g.errors.length > 0) {
            const msg = g.errors[0].message ? `: ${g.errors[0].message}` : '';
            return healthError(`Cloudflare analytics error${msg}`);
          }
          const rows = g.data?.viewer?.accounts?.[0]?.workersInvocationsAdaptive ?? [];
          const buckets = rows.map(r => ({
            t: String(r.dimensions?.datetimeMinute ?? ''),
            req: Number(r.sum?.requests ?? 0),
            err: Number(r.sum?.errors ?? 0),
          })).filter(b => b.t);
          return jsonResponse({ ok: true, buckets });
        } catch {
          return healthError('could not reach Cloudflare');
        }
      }

      // Step 1c: Logout — clear the httpOnly cookie and redirect to the
      // login page. The cookie is HttpOnly so page JS cannot delete it;
      // the Worker must expire it here (Max-Age=0). The SPA's Log out
      // button navigates to this endpoint.
      if (url.pathname === LOGOUT_PATH) {
        // Redirect to the same subdomain (admin), so the login page is
        // served through the Worker with the /api/v1/ proxy — login.js uses
        // relative API (API='') which requires the proxy on the same host.
        // Only DASHBOARD_HOSTS reach here, i.e. admin.kasir.mu today.
        return logoutResponse({
          request, env, strictRevoke: true,
          location: hostname === 'admin.kasir.mu'
            ? 'https://admin.kasir.mu/'
            : `https://${MARKETING_HOST}/en/login`,
          cookieScopes: [hostname],
        });
      }

      // Step 2: No session cookie — serve dedicated login page on the same
      // subdomain (admin.kasir.mu → /admin/login, dashboard.kasir.mu
      // → /dashboard/login), so the login.js relative API calls go through
      // the Worker's /api/v1/ proxy. The marketing host has no proxy.
      if (!sessionCookie) {
        if (hostname === 'admin.kasir.mu') {
          const isStatic = STATIC_ASSET_RE.test(url.pathname);
          if (isStatic) {
            const asset = new URL(request.url);
            asset.hostname = MARKETING_HOST;
            return assetsFetch(env, new Request(asset.toString(), request));
          }
          // R4: the login page is served only for the login entry points.
          // Anything else used to be answered with the login page at a 200,
          // which made admin.kasir.mu a soft-404 — an unbounded URL space of
          // byte-identical HTML. Redirect to the login URL instead, so the
          // host has exactly one 200 URL. See ADMIN_LOGIN_ENTRY_PATHS.
          if (!ADMIN_LOGIN_ENTRY_PATHS.has(url.pathname)) {
            return redirectNoStore(ADMIN_LOGIN_PATH);
          }
          const rewritten = new URL(request.url);
          rewritten.hostname = MARKETING_HOST;
          rewritten.pathname = ADMIN_LOGIN_PATH;
          rewritten.search = '';
          return withStrictCSP(await assetsFetch(env, new Request(rewritten.toString(), request)));
        }
        const redirectTo = `${url.pathname}${url.search}`;
        const loginUrl = `https://${MARKETING_HOST}/en/login?redirect=${encodeURIComponent(redirectTo)}`;
        return new Response(null, {
          status: 302,
          headers: { Location: loginUrl },
        });
      }

      // Step 3: Cookie present — only admin.kasir.mu reaches here now.
      // Rewrite the request path to /admin/* so ASSETS returns the admin SPA.
      const rewritten = new URL(request.url);
      rewritten.hostname = MARKETING_HOST;
      const p = url.pathname;
      const isAsset = STATIC_ASSET_RE.test(p);
      // Static assets carry their correct /admin/* path already. Only prepend /admin for HTML paths.
      rewritten.pathname = isAsset ? p : (p === '/' || !p.startsWith('/admin') ? '/admin' + p : p);
      rewritten.search = isAsset ? url.search : '';
      const spaResp = await assetsFetch(env, new Request(rewritten.toString(), request));
      return withStrictCSP(spaResp);
    }

    // ── Marketing site (kasir.mu) — no auth required ───────────
    // Serve the runtime config, contact form API, static assets, plus the
    // account-portal session endpoints (R1): the account dashboard reads
    // its session from the httpOnly cookie instead of XSS-readable
    // sessionStorage, so the Worker must expose /__oz/session and
    // /__oz/logout on the marketing host too (the account portal lives at
    // kasir.mu/en/account).

    // The admin SPA's assets live under /admin/* ON THE MARKETING HOST (the
    // admin gate rewrites admin.kasir.mu → MARKETING_HOST/admin/*), which
    // leaves https://kasir.mu/admin/login publicly reachable — and it is a
    // dead form there. login.js sees a *.kasir.mu host, sets API='' and POSTs
    // relative /api/v1/..., but the /api/v1/ proxy is gated to DASHBOARD_HOSTS,
    // so every submit 404s. B24 fixed only the *redirect* onto this host; this
    // closes the remaining hole by sending the page itself to the host that
    // owns the proxy. The admin host's own asset loads call env.ASSETS.fetch
    // directly (a binding call, not this handler), so they are unaffected.
    if (url.pathname === '/admin' || url.pathname.startsWith('/admin/')) {
      return redirectNoStore(`https://admin.kasir.mu${url.pathname}${url.search}`);
    }

    // One-time exchange code (hardening F1, R1): the login page
    // authenticates, gets a short-lived single-use code via
    // /exchange-issue, and redirects to the account portal with ?code=<code>.
    // The Worker POSTs the code to /exchange-consume to receive the real
    // session token, sets the httpOnly cookie on the marketing host, and
    // redirects to a clean URL. The real session token never appears in a
    // URL. Guarded to 48-hex exchange codes so a coincidental `code` query
    // param on other marketing pages (search, docs) is never misread.
    const codeParam = url.searchParams.get('code');
    if (codeParam && /^[0-9a-f]{48}$/.test(codeParam)) {
      // Host-only cookie (no cookieDomain) + signed-in hint; failure goes
      // to the marketing login so the user re-authenticates.
      return exchangeCodeForSession({
        request,
        code: codeParam,
        env,
        cleanUrl: exchangeCleanUrl(url),
        failureLocation: `https://${MARKETING_HOST}/en/login`,
        hintDomain: hostname,
      });
    }

    if (url.pathname === ENTERPRISE_TRIAL_PATH) {
      return request.method === 'POST'
        ? bffProxy({ request, env, upstreamPath: '/api/v1/license/enterprise-trial', trial: true })
        : jsonResponse({ error: 'not found' }, 404);
    }

    // /__oz/session identity query (see sessionResponse).
    const bff = await bffRoute(request, env, url, undefined, hostname);
    if (bff) return bff;

    if (url.pathname === SESSION_PATH) {
      // Hint refreshed on every probe, so a pre-existing session picks the
      // flag up without a re-login (see sessionResponse).
      return sessionResponse(request, env, hostname, [undefined, hostname]);
    }

    // /__oz/logout — clear the httpOnly cookie and redirect to login. The
    // cookie is HttpOnly so page JS cannot delete it; the Worker must
    // expire it here (Max-Age=0).
    if (url.pathname === LOGOUT_PATH) {
      // Two clears (WEB-COOKIESCOPE-01): host-only scope minted now plus
      // the legacy apex scope; the hint goes with them.
      return logoutResponse({
        request, env,
        location: `https://${MARKETING_HOST}/en/login`,
        cookieScopes: [undefined, hostname],
        hintDomain: hostname,
      });
    }

    // Serve the runtime config. no-store: the value can change (a var edit)
    // without a new bundle, so a cached stale config would defeat the point.
    if (url.pathname === RUNTIME_CONFIG_PATH) {
      // contactEndpoint is stated as null when the webhook is missing/refused,
      // because this route can then only answer 503 (`Webhook not configured`
      // below). The support page reads it and leads with its mailto path
      // instead of offering a form that cannot send — see src/lib/runtime-config.ts.
      // Announcing '/api/contact' unconditionally, as this did, made every
      // visitor on an unconfigured deployment fill in a form guaranteed to fail.
      const body = `window.__OZ_CONFIG__=${JSON.stringify({
        licenseApiUrl: env.LICENSE_API_URL === undefined ? null : licenseBase(env),
        contactEndpoint: contactWebhook(env) ? '/api/contact' : null,
      })};window.dispatchEvent(new Event(${JSON.stringify(RUNTIME_CONFIG_EVENT)}));`;
      return new Response(body, {
        headers: {
          'Content-Type': 'application/javascript; charset=utf-8',
          'Cache-Control': 'no-store',
        },
      });
    }

    // Contact form → Discord webhook. The webhook URL is a Worker secret
    // so it never reaches the browser. The form sends { name, email, message }
    // same-origin as JSON (ContactForm.tsx caps: name 100, email 200,
    // message 2000 + a short platform suffix); the limits below mirror that
    // contract server-side so a scripted caller gets no larger surface.
    if (url.pathname === '/api/contact') {
      // Origin enforcement: the form is same-origin, so POST/OPTIONS must
      // carry exactly this origin (browsers always send Origin on POST
      // fetch) and same-origin fetch metadata. Absent/foreign Origin used
      // to still reach the webhook — any site could script submissions
      // through a visitor's browser, WAF or not. No ACAO echo either:
      // same-origin needs no CORS.
      const requestOrigin = request.headers.get('Origin') ?? '';
      const originOk = requestOrigin === url.origin && !csrfBlocked(request);
      const corsHeaders: Record<string, string> = {
        'Access-Control-Allow-Methods': 'POST, OPTIONS',
        'Access-Control-Allow-Headers': 'Content-Type',
        'Vary': 'Origin',
        'Strict-Transport-Security': HSTS,
      };
      if (originOk) corsHeaders['Access-Control-Allow-Origin'] = requestOrigin;
      const reply = (status: number, body: Record<string, unknown>, extra: Record<string, string> = {}) =>
        new Response(JSON.stringify(body), {
          status,
          headers: { 'Content-Type': 'application/json', ...corsHeaders, ...extra },
        });

      if ((request.method === 'OPTIONS' || request.method === 'POST') && !originOk) {
        return reply(403, { error: 'Origin not allowed' });
      }
      if (request.method === 'OPTIONS') {
        return new Response(null, { headers: corsHeaders });
      }
      if (request.method !== 'POST') {
        return reply(405, { error: 'Method Not Allowed' }, { Allow: 'POST, OPTIONS' });
      }
      const contentType = (request.headers.get('Content-Type') ?? '').split(';')[0].trim().toLowerCase();
      if (contentType !== 'application/json') {
        return reply(415, { error: 'Expected application/json' });
      }
      // Size limit before parsing: 16 KiB is far above the form's caps and
      // far below anything that could pressure the Worker or Discord.
      const MAX_CONTACT_BYTES = 16 * 1024;
      const declaredLength = Number(request.headers.get('Content-Length') ?? '');
      if (Number.isFinite(declaredLength) && declaredLength > MAX_CONTACT_BYTES) {
        return reply(413, { error: 'Payload too large' });
      }
      // Stream with a hard cap: a chunked body carries no Content-Length,
      // and request.text() would buffer it whole before the size check.
      const chunks: Uint8Array[] = [];
      let total = 0;
      if (request.body) {
        const reader = request.body.getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          total += value.byteLength;
          if (total > MAX_CONTACT_BYTES) {
            await reader.cancel();
            return reply(413, { error: 'Payload too large' });
          }
          chunks.push(value);
        }
      }
      const joined = new Uint8Array(total);
      let offset = 0;
      for (const c of chunks) { joined.set(c, offset); offset += c.byteLength; }
      const rawBody = new TextDecoder().decode(joined);
      let body: { name?: unknown; email?: unknown; message?: unknown };
      try {
        body = JSON.parse(rawBody) as typeof body;
      } catch {
        return reply(400, { error: 'Invalid request' });
      }
      const name = typeof body?.name === 'string' ? body.name.trim() : '';
      const email = typeof body?.email === 'string' ? body.email.trim() : '';
      const message = typeof body?.message === 'string' ? body.message.trim() : '';
      if (!name || !email || !message) {
        return reply(400, { error: 'Missing fields' });
      }
      if (name.length > 100 || email.length > 200 || message.length > 2100) {
        return reply(400, { error: 'Field too long' });
      }
      // No CR/LF in name (embed-field injection) and a plain addr shape for
      // email; deliverability is the mail system's problem, not the Worker's.
      if (/[\r\n]/.test(name) || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
        return reply(400, { error: 'Invalid fields' });
      }
      const webhook = contactWebhook(env);
      if (!webhook) {
        return reply(503, { error: 'Webhook not configured' });
      }
      // Discord embed: message rides in `description` (4096 cap) so a
      // full-length 2000-char form message arrives intact — as a field it
      // was silently truncated at Discord's 1024 field cap. Name/email stay
      // inline fields, already within their caps. (Abuse/rate-limiting is
      // handled at the edge: a Cloudflare WAF rate-limit rule on
      // /api/contact — see the runbook; the Worker itself stays stateless.)
      const embed = {
        title: '📩 New Support Message',
        description: message.slice(0, 4096),
        fields: [
          { name: 'Name', value: name, inline: true },
          { name: 'Email', value: email, inline: true },
        ],
        color: 0x147efb, // kasir.mu blue
        timestamp: new Date().toISOString(),
      };
      let discordRes: Response;
      try {
        discordRes = await fetch(webhook, {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ embeds: [embed], allowed_mentions: { parse: [] } }),
          redirect: 'manual', signal: AbortSignal.timeout(6000),
        });
      } catch {
        // Webhook unreachable is a gateway failure, not a bad request.
        return reply(502, { error: 'Discord send failed' });
      }
      if (!discordRes.ok) {
        return reply(502, { error: 'Discord send failed' });
      }
      return reply(200, { ok: true });
    }

    // Everything else: serve the static site (the assets binding honors
    // public/_headers and public/_redirects).
    return serveStatic(request, env);
  },
};
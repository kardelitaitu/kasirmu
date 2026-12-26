/**
 * Security-header half of the post-deploy guard: the problems on one
 * answer, named by header. Split out of verify-deploy.mjs — which keeps
 * route parsing, probing, the retry, the report, main() and the
 * self-test — when the CSP report-only hash assertions pushed that file
 * past its file-size ratchet baseline (scripts/file-size-baseline.json).
 * Pure: status plus a lower-cased header map in, problem names out.
 * Graded through `node scripts/verify-deploy.mjs --self-test`, whose
 * wiring cases drive this via main() and verdict(); verify-deploy.mjs
 * re-exports headerProblems so its module surface is unchanged.
 */

/**
 * The security-header problems on one answer, named by header. Only a 200
 * HTML answer is held to the /* rule in public/_headers: a 3xx is the
 * dashboard working as designed, and a non-HTML 200 (an asset, a JSON probe)
 * is not the surface the rule exists for. `headers` is a plain object with
 * lower-cased names, as fetch's Headers entries produce.
 */
function scriptSrcOf(policy) {
  return String(policy ?? '')
    .split(';')
    .map((seg) => seg.trim())
    .find((seg) => seg.startsWith('script-src')) ?? '';
}

export function headerProblems(status, headers, { promote = false, kind = 'generic' } = {}) {
  if (status !== 200) return [];
  if (!String(headers?.['content-type'] ?? '').includes('text/html')) return [];
  const problems = [];
  const enforcing = String(headers['content-security-policy'] ?? '');
  if (!enforcing.trim()) {
    problems.push('content-security-policy missing');
  } else {
    // Mode-aware (CSP_PROMOTE, see _headers runbook): the live policy
    // must match the mode the operator says was deployed, so a
    // promotion that silently did not take — or a rollback that did
    // not — reddens instead of passing as the other mode.
    const scriptSrc = scriptSrcOf(enforcing);
    const hashed = /'sha256-[A-Za-z0-9+/=]+'/.test(scriptSrc);
    const unsafe = scriptSrc.includes("'unsafe-inline'");
    // Admin's worker policy needs no hash allowlist in either mode
    // (kindHeaderProblems grades its stricter shape instead).
    if (kind !== 'admin') {
      if (promote && !hashed) problems.push('content-security-policy script-src has no sha256 hash sources (promoted mode expected)');
      if (promote && unsafe) problems.push("content-security-policy script-src still has 'unsafe-inline' (promoted mode expected)");
      if (!promote && hashed && !unsafe) problems.push('content-security-policy is promoted but scripts/csp-mode.json is report-only');
    }
  }
  if (String(headers['x-content-type-options'] ?? '').trim().toLowerCase() !== 'nosniff') {
    problems.push('x-content-type-options is not nosniff');
  }
  if (!String(headers['referrer-policy'] ?? '').trim()) {
    problems.push('referrer-policy missing');
  }
  const reportOnly = String(headers['content-security-policy-report-only'] ?? '');
  if (!reportOnly.trim()) {
    problems.push('content-security-policy-report-only missing');
  } else if (!/'sha256-[A-Za-z0-9+/=]+'/.test(reportOnly)) {
    // Postbuild (scripts/csp-hashes.mjs) injects build-generated hash
    // sources for the inline survivors; their absence means the deploy
    // shipped a dist that skipped postbuild, and the trial would report
    // violations the hashes were meant to silence.
    problems.push('content-security-policy-report-only has no sha256 hash sources');
  }
  if (!String(headers['reporting-endpoints'] ?? '').trim()) {
    problems.push('reporting-endpoints missing');
  }
  return problems;
}

/**
 * The CSP_PROMOTE wiring case for verify-deploy's self-test, housed
 * here with the header logic it grades (verify-deploy.mjs is at its
 * file-size ratchet baseline). Fixtures injected by the caller.
 */
export function cspPromoteWiringCase(runMain, tomlWith, assert) {
  return {
    name: 'WIRING: promoted mode passes only a promoted enforcing policy',
    run: async () => {
      const h = "'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='";
      const base = { 'content-type': 'text/html', 'x-content-type-options': 'nosniff', 'referrer-policy': 'strict-origin-when-cross-origin', 'content-security-policy-report-only': `script-src 'self' ${h}`, 'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"' };
      const run = (csp, promote) => runMain({ toml: tomlWith('routes = ["a.example/*"]'), promote, fetchStatus: async () => ({ status: 200, headers: { ...base, 'content-security-policy': csp } }) });
      assert((await run(`script-src 'self' ${h}; style-src 'self' 'unsafe-inline'`, true)).exit === 0, 'promoted+flag');
      const bad = await run("script-src 'self' 'unsafe-inline'", true);
      assert(bad.exit === 1 && /promoted mode expected/.test(bad.stderr), bad.stderr);
      const mis = await run(`script-src 'self' ${h}`, false);
      assert(mis.exit === 1 && /csp-mode\.json is report-only/.test(mis.stderr), mis.stderr);
    },
  };
}

/**
 * Route matrix per known host. Root-only probing was vacuous (404
 * passed; stricter admin CSP failed marketing rules). Kinds: marketing,
 * admin, redirect, generic (root 2xx/3xx), dev-absent, runtime, bff-*.
 */
export function probePlanFor(origin) {
  let host;
  try { host = new URL(origin).hostname; } catch { return [{ url: origin, kind: 'generic' }]; }
  if (host === 'kasir.mu') {
    return [
      ...['/', '/en/pricing/', '/en/download/', '/en/docs/'].map((p) => ({ url: `https://${host}${p}`, kind: 'marketing' })),
      // Prototypes are local-only: a shipped /dev/ is a strip bypass.
      { url: `https://${host}/dev/`, kind: 'dev-absent' },
      // Support form lives only if runtime-config advertises the endpoint:
      // contactEndpoint null (CONTACT_WEBHOOK_URL unset) shipped a dead form
      // behind a green deploy (2026-12-26) because nothing read the body.
      { url: `https://${host}/__oz/runtime-config.js`, kind: 'runtime-config' },
      // BFF deploy-A probes (anon, no upstream): session shape/no anon
      // token, api cookie gate, mint CSRF. Pre-BFF Worker 404s api/auth.
      { url: `https://${host}/__oz/session`, kind: 'bff-session' },
      { url: `https://${host}/__oz/api/web/me`, kind: 'bff-api' },
      { url: `https://${host}/__oz/auth/login`, kind: 'bff-auth-csrf', method: 'POST' },
      { url: `https://${host}/__oz/enterprise-trial`, kind: 'bff-auth-csrf', method: 'POST' },
    ];
  }
  if (host === 'admin.kasir.mu') return [
    { url: origin, kind: 'admin' },
    { url: `https://${host}/__oz/session`, kind: 'bff-session' },
    { url: `https://${host}/__oz/auth/login`, kind: 'bff-auth-csrf', method: 'POST' },
    { url: `https://${host}/api/v1/admin/tenants`, kind: 'bff-admin-api' },
  ];
  if (host === 'www.kasir.mu' || host === 'dashboard.kasir.mu') return [{ url: origin, kind: 'redirect' }];
  return [{ url: origin, kind: 'generic' }];
}

// Exact-status kinds: [status, expectation wording before ", got N"].
const EXACT_STATUS = {
  'dev-absent': [404, 'expected 404 for /dev/ (prototypes must not ship)'],
  'runtime-config': [200, 'expected 200 for runtime-config'],
  'bff-session': [200, 'expected 200 for bff-session'],
  'bff-api': [401, 'expected 401 anon for bff-api (BFF cookie gate)'],
  'bff-admin-api': [401, 'expected 401 anon for bff-admin-api (BFF cookie gate)'],
  'bff-auth-csrf': [403, 'expected 403 for bff-auth-csrf (mint CSRF layers)'],
};

/** Status expectation per kind; null when the status is the expected shape. Pure. */
export function statusProblem(kind, status, headers) {
  const exact = EXACT_STATUS[kind];
  if (exact) return status === exact[0] ? null : `${exact[1]}, got ${status}`;
  if (kind === 'marketing' || kind === 'admin') {
    if (status !== 200) return `expected 200, got ${status}`;
    return String(headers?.['content-type'] ?? '').includes('text/html') ? null : 'expected text/html content-type';
  }
  if (kind === 'redirect') {
    if (!(status >= 300 && status < 400)) return `expected 3xx redirect to apex, got ${status}`;
    const loc = String(headers?.location ?? '');
    return /^https:\/\/kasir\.mu(\/|$)/.test(loc) ? null : `redirect location is not the apex: ${loc || '(missing)'}`;
  }
  // Future/extra routes have no matrix yet, but their root is still a
  // declared surface: 404/401/403 is not a working route merely because
  // the host answered. 2xx/3xx remain the generic pass shape, and any
  // unknown kind fails closed on the same rule.
  return status >= 200 && status < 400 ? null : `expected 2xx/3xx for generic route, got ${status}`;
}

/**
 * Body problems, runtime-config + BFF. Pure. Config must advertise the
 * contact route AND exact licence origin (auth islands hide without
 * licenseApiUrl; Google href names it — CSP no longer does). BFF shapes
 * (token absent = null; non-null anon token reddens).
 */
function parseJsonBody(body) {
  try {
    const text = String(body ?? '');
    return JSON.parse(text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1));
  } catch { return undefined; }
}

function runtimeConfigValueProblems(value) {
  const problems = [];
  if (value?.contactEndpoint !== '/api/contact') problems.push(`runtime-config contactEndpoint is ${JSON.stringify(value?.contactEndpoint ?? null)}, expected "/api/contact" (support form dead; CONTACT_WEBHOOK_URL unset?)`);
  if (value?.licenseApiUrl !== 'https://license.kasir.mu') problems.push(`runtime-config licenseApiUrl is ${JSON.stringify(value?.licenseApiUrl ?? null)}, expected "https://license.kasir.mu" (auth islands hide / Google href dead; LICENSE_API_URL drifted?)`);
  return problems;
}

function bffBodyProblems(kind, value, headers) {
  const problems = [];
  if (!String(headers['content-type'] ?? '').includes('application/json')) problems.push(`${kind} content-type is not application/json`);
  if (!String(headers['cache-control'] ?? '').includes('no-store')) problems.push(`${kind} cache-control lacks no-store`);
  if (kind === 'bff-session') {
    if (value?.signedIn !== false || value?.email !== null || (value?.token !== null && value?.token !== undefined)) {
      problems.push(`bff-session anon shape is ${JSON.stringify(value ?? null)}, expected signedIn:false email:null token:null/absent`);
    }
  } else if (value?.error !== (kind === 'bff-auth-csrf' ? 'forbidden' : 'not signed in')) {
    problems.push(`${kind} error is ${JSON.stringify(value?.error ?? null)}, expected ${kind === 'bff-auth-csrf' ? '"forbidden"' : '"not signed in"'}`);
  }
  return problems;
}

export function runtimeConfigProblems(kind, status, body, headers = {}) {
  const want = { 'runtime-config': 200, 'bff-session': 200, 'bff-api': 401, 'bff-admin-api': 401, 'bff-auth-csrf': 403 }[kind];
  if (want === undefined || status !== want) return [];
  const value = parseJsonBody(body);
  return kind === 'runtime-config' ? runtimeConfigValueProblems(value) : bffBodyProblems(kind, value, headers);
}

const HSTS = 'max-age=31536000; includeSubDomains';
const MARKETING_VALUES = [
  ['strict-transport-security', HSTS],
  ['referrer-policy', 'strict-origin-when-cross-origin'],
  ['x-frame-options', 'SAMEORIGIN'],
  ['reporting-endpoints', 'csp-endpoint="https://kasir.mu/__oz/csp-report"'],
];
const MARKETING_CSP_DIRECTIVES = [
  "default-src 'self'", "frame-ancestors 'self'", "object-src 'none'",
  "base-uri 'self'", "form-action 'self'", 'https://cdn.paddle.com',
  'https://app.midtrans.com', 'https://static.cloudflareinsights.com',
];

function directivesOf(policy) {
  const map = new Map();
  for (const seg of String(policy ?? '').split(';')) {
    const [name, ...tokens] = seg.trim().split(/\s+/).filter(Boolean);
    if (name) map.set(name, tokens);
  }
  return map;
}
const SCRIPT_HOSTS = ['https://cdn.paddle.com','https://sandbox-cdn.paddle.com','https://app.midtrans.com','https://app.sandbox.midtrans.com','https://static.cloudflareinsights.com'];
function scriptTokensOk(tokens, extra = []) {
  return (tokens ?? []).every((t) => t === "'self'" || t === "'unsafe-inline'" || /^'sha256-[A-Za-z0-9+/=]+'$/.test(t) || SCRIPT_HOSTS.includes(t) || extra.includes(t));
}

/**
 * Value-level problems for a known kind (presence alone passed a
 * stripped/weakened header). Admin is graded on its stricter worker
 * policy, NOT the marketing hash rule. Pure.
 */
function exactValueProblems(get, table) {
  const problems = [];
  for (const [name, want] of table) {
    if (get(name) !== want) problems.push(`${name} is ${JSON.stringify(get(name))}, expected ${JSON.stringify(want)}`);
  }
  return problems;
}

function marketingHeaderProblems(get) {
  const problems = exactValueProblems(get, MARKETING_VALUES);
  const pp = get('permissions-policy');
  if (!pp.includes('payment=(self)') || !pp.includes('camera=()')) {
    problems.push(`permissions-policy lacks payment=(self)/camera=(): ${JSON.stringify(pp)}`);
  }
  const csp = get('content-security-policy');
  for (const d of MARKETING_CSP_DIRECTIVES) {
    if (!csp.includes(d)) problems.push(`content-security-policy lacks ${d}`);
  }
  const dirs = directivesOf(csp);
  if (!scriptTokensOk(dirs.get('script-src'))) problems.push(`content-security-policy script-src has widened tokens: ${(dirs.get('script-src') ?? []).join(' ')}`);
  const connect = dirs.get('connect-src') ?? [];
  // No licence origin: every first-party fetch is same-origin (BFF +
  // enterprise-trial proxy); its presence is a widened token.
  const connectOk = connect.every((t) => ["'self'",'https://checkout.paddle.com','https://sandbox-checkout.paddle.com','https://buy.paddle.com','https://sandbox-buy.paddle.com','https://log.paddle.com','https://app.midtrans.com','https://app.sandbox.midtrans.com'].includes(t))
    && connect.includes('https://checkout.paddle.com');
  if (!connectOk) problems.push(`content-security-policy connect-src has widened tokens: ${connect.join(' ')}`);
  if (pp !== 'camera=(), microphone=(), geolocation=(), payment=(self)') problems.push(`permissions-policy is ${JSON.stringify(pp)}, expected exact marketing value`);
  if (!get('content-security-policy-report-only').includes('report-uri /__oz/csp-report')) {
    problems.push('content-security-policy-report-only lacks report-uri /__oz/csp-report');
  }
  return problems;
}

function adminHeaderProblems(get) {
  const problems = exactValueProblems(get, [
    ['strict-transport-security', HSTS],
    ['x-frame-options', 'DENY'],
    ['referrer-policy', 'no-referrer'],
  ]);
  const dirs = directivesOf(get('content-security-policy'));
  if ((dirs.get('default-src') ?? []).join(' ') !== "'none'") problems.push("admin content-security-policy default-src is not 'none'");
  if ((dirs.get('frame-ancestors') ?? []).join(' ') !== "'none'") problems.push("admin content-security-policy frame-ancestors is not 'none'");
  const scriptSrc = scriptSrcOf(get('content-security-policy'));
  const connect = dirs.get('connect-src') ?? [];
  // No licence: admin calls relative (Worker Bearer) + probes + FX.
  const connectOk = connect.every((t) => ["'self'",'https://kasir.mu','https://dashboard.kasir.mu','https://open.er-api.com'].includes(t))
    && connect.includes('https://open.er-api.com');
  if (!connectOk) problems.push(`admin content-security-policy connect-src has widened tokens: ${connect.join(' ')}`);
  if (!scriptSrc) problems.push('content-security-policy script-src missing');
  else if (!scriptTokensOk(dirs.get('script-src')) || scriptSrc.includes("'unsafe-inline'")) problems.push('admin content-security-policy script-src has widened tokens (worker policy is stricter)');
  // No hash/promote requirement: admin has no inline surface.
  return problems;
}

export function kindHeaderProblems(kind, status, headers, { promote = false } = {}) {
  void promote;
  if (status !== 200 || !String(headers?.['content-type'] ?? '').includes('text/html')) return [];
  const get = (n) => String(headers[n] ?? '').trim();
  if (kind === 'marketing') return marketingHeaderProblems(get);
  if (kind === 'admin') return adminHeaderProblems(get);
  return [];
}

/** Self-test cases for the matrix + values, housed with the logic. */
export function routeMatrixCases(runMain, tomlWith, assert) {
  const h = "'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='";
  const marketing = {
    'content-type': 'text/html', 'x-content-type-options': 'nosniff',
    'strict-transport-security': HSTS,
    'referrer-policy': 'strict-origin-when-cross-origin', 'x-frame-options': 'SAMEORIGIN',
    'permissions-policy': 'camera=(), microphone=(), geolocation=(), payment=(self)',
    'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"',
    'content-security-policy': `default-src 'self'; script-src 'self' ${h} https://cdn.paddle.com https://app.midtrans.com https://static.cloudflareinsights.com; connect-src 'self' https://checkout.paddle.com https://app.midtrans.com; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'`,
    'content-security-policy-report-only': `script-src 'self' ${h}; report-uri /__oz/csp-report`,
  };
  const admin = {
    'content-type': 'text/html', 'x-content-type-options': 'nosniff',
    'strict-transport-security': HSTS,
    'referrer-policy': 'no-referrer', 'x-frame-options': 'DENY',
    'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"',
    'content-security-policy': "default-src 'none'; script-src 'self' https://static.cloudflareinsights.com; connect-src 'self' https://kasir.mu https://dashboard.kasir.mu https://open.er-api.com; frame-ancestors 'none'",
    'content-security-policy-report-only': `script-src 'self' ${h}; report-uri /__oz/csp-report`,
  };
  const byUrl = (url) => {
    if (url.endsWith('/__oz/runtime-config.js')) return { status: 200, headers: { 'content-type': 'application/javascript' }, body: 'window.__OZ_CONFIG__={"licenseApiUrl":"https://license.kasir.mu","contactEndpoint":"/api/contact"};' };
    if (url.endsWith('/dev/')) return { status: 404, headers: marketing };
    if (url.endsWith('/__oz/session')) return { status: 200, headers: { 'content-type': 'application/json', 'cache-control': 'no-store' }, body: '{"signedIn":false,"email":null,"token":null}' };
    if (url.endsWith('/__oz/api/web/me') || url.endsWith('/api/v1/admin/tenants')) return { status: 401, headers: { 'content-type': 'application/json', 'cache-control': 'no-store' }, body: '{"error":"not signed in"}' };
    if (url.endsWith('/__oz/auth/login') || url.endsWith('/__oz/enterprise-trial')) return { status: 403, headers: { 'content-type': 'application/json', 'cache-control': 'no-store' }, body: '{"error":"forbidden"}' };
    if (url.startsWith('https://admin.')) return { status: 200, headers: admin };
    if (url.startsWith('https://www.') || url.startsWith('https://dashboard.')) {
      return { status: 302, headers: { location: 'https://kasir.mu/en/account/' } };
    }
    return { status: 200, headers: marketing };
  };
  const real = 'routes = ["kasir.mu/*", "www.kasir.mu/*", "dashboard.kasir.mu/*", "admin.kasir.mu/*"]';
  return [
    {
      name: 'WIRING: route matrix passes promoted mode incl. stricter admin host',
      run: async () => {
        const seen = [];
        const r = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => { seen.push(u); return byUrl(u); } });
        assert(r.exit === 0, `exit ${r.exit}: ${r.stderr}`);
        assert(seen.length === 16, `probed ${seen.length}: ${seen.join(' ')}`);
        assert(seen.includes('https://kasir.mu/__oz/api/web/me') && seen.includes('https://admin.kasir.mu/api/v1/admin/tenants') && seen.filter((u) => u.endsWith('/__oz/session')).length === 2, seen.join(' '));
      },
    },
    {
      name: 'WIRING: marketing 404 and weakened header values fail the matrix',
      run: async () => {
        const nf = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.endsWith('/en/docs/') ? { status: 404, headers: marketing } : byUrl(u) });
        assert(nf.exit === 1 && /expected 200, got 404/.test(nf.stderr), nf.stderr);
        const dev = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.endsWith('/dev/') ? { status: 200, headers: marketing } : byUrl(u) });
        assert(dev.exit === 1 && /\/dev\//.test(dev.stderr), dev.stderr);
        const noHsts = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.startsWith('https://admin.') ? { status: 200, headers: { ...admin, 'strict-transport-security': '' } } : byUrl(u) });
        assert(noHsts.exit === 1 && /strict-transport-security/.test(noHsts.stderr), noHsts.stderr);
        const weak = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u === 'https://kasir.mu/' ? { status: 200, headers: { ...marketing, 'x-frame-options': 'ALLOWALL' } } : byUrl(u) });
        assert(weak.exit === 1 && /x-frame-options/.test(weak.stderr), weak.stderr);
        // BFF cutover shapes: old Worker (api 404), anon token leak,
        // mint without CSRF, admin proxy absent, licence config drift.
        const bffBad = [
          [(u) => u.endsWith('/__oz/api/web/me') ? { status: 404, headers: marketing } : byUrl(u), /bff-api/],
          [(u) => u === 'https://kasir.mu/__oz/session' ? { status: 200, headers: { 'content-type': 'application/json', 'cache-control': 'no-store' }, body: '{"signedIn":true,"email":"a@b.c","token":"x"}' } : byUrl(u), /bff-session/],
          [(u) => u.endsWith('/__oz/auth/login') ? { status: 200, headers: marketing } : byUrl(u), /bff-auth-csrf/],
          [(u) => u.endsWith('/__oz/enterprise-trial') ? { status: 404, headers: marketing } : byUrl(u), /bff-auth-csrf/],
          [(u) => u.endsWith('/api/v1/admin/tenants') ? { status: 404, headers: admin } : byUrl(u), /bff-admin-api/],
          [(u) => u.endsWith('/__oz/runtime-config.js') ? { status: 200, headers: {}, body: 'window.__OZ_CONFIG__={"licenseApiUrl":null,"contactEndpoint":"/api/contact"};' } : byUrl(u), /licenseApiUrl/],
        ];
        for (const [fetchStatus, re] of bffBad) {
          const bad = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => fetchStatus(u) });
          assert(bad.exit === 1 && re.test(bad.stderr), `${re}: ${bad.stderr}`);
        }
        // Null contactEndpoint = support form dead behind a green deploy.
        for (const body of ['window.__OZ_CONFIG__={"contactEndpoint":null};', 'window.__OZ_CONFIG__={"contactEndpoint":"https://evil.example/x"};', 'not config', undefined]) {
          const dead = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.endsWith('/__oz/runtime-config.js') ? { status: 200, headers: { 'content-type': 'application/javascript' }, body } : byUrl(u) });
          assert(dead.exit === 1 && /contactEndpoint/.test(dead.stderr), `body ${body}: ${dead.stderr}`);
        }
      },
    },
    {
      name: 'WIRING: non-HTML 200 and widened CSP fail known kinds',
      run: async () => {
        const json = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u === 'https://kasir.mu/' ? { status: 200, headers: { 'content-type': 'application/json' } } : byUrl(u) });
        assert(json.exit === 1 && /text\/html/.test(json.stderr), json.stderr);
        const wide = { ...marketing, 'content-security-policy': marketing['content-security-policy'].replace("script-src 'self'", "script-src 'self' * 'unsafe-eval'") };
        const w = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u === 'https://kasir.mu/' ? { status: 200, headers: wide } : byUrl(u) });
        assert(w.exit === 1 && /script-src/.test(w.stderr), w.stderr);
        const adm = { ...admin, 'content-security-policy': "default-src *; script-src 'self' https://evil.example; frame-ancestors *" };
        const a = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.startsWith('https://admin.') ? { status: 200, headers: adm } : byUrl(u) });
        assert(a.exit === 1 && /content-security-policy/.test(a.stderr), a.stderr);
      },
    },
    {
      name: 'WIRING: future generic route 404 fails, redirect shape passes',
      run: async () => {
        const nf = await runMain({ toml: tomlWith('routes = ["future.kasir.mu/*"]'), fetchStatus: async () => 404 });
        assert(nf.exit === 1 && /generic route, got 404/.test(nf.stderr), nf.stderr);
        const redir = await runMain({ toml: tomlWith('routes = ["future.kasir.mu/*"]'), fetchStatus: async () => 302 });
        assert(redir.exit === 0, redir.stderr);
      },
    },
    {
      name: 'WIRING: redirect host answering 200 or off-apex location fails',
      run: async () => {
        const r = await runMain({ toml: tomlWith(real), promote: true, fetchStatus: async (u) => u.startsWith('https://dashboard.') ? { status: 200, headers: marketing } : byUrl(u) });
        assert(r.exit === 1 && /expected 3xx/.test(r.stderr), r.stderr);
      },
    },
  ];
}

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
 * Route matrix: which paths each known host is graded on, and how.
 * Root-only probing was vacuous in both directions — a 404 (reachable
 * under the old <500 rule) passed, and the admin host, whose worker-set
 * CSP is stricter than marketing (default-src 'none', no hash sources,
 * X-Frame-Options DENY, no-referrer), failed promoted-mode verify for
 * lacking hashes it must never need. Kinds: marketing (full _headers
 * values), admin (stricter worker values), redirect (3xx to apex),
 * generic (extra origins/fixtures and any future declared host: root must answer 2xx/3xx — a generic 404 used to pass as merely reachable).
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
    ];
  }
  if (host === 'admin.kasir.mu') return [{ url: origin, kind: 'admin' }];
  if (host === 'www.kasir.mu' || host === 'dashboard.kasir.mu') return [{ url: origin, kind: 'redirect' }];
  return [{ url: origin, kind: 'generic' }];
}

/** Status expectation per kind; null when the status is the expected shape. Pure. */
export function statusProblem(kind, status, headers) {
  if (kind === 'dev-absent') return status === 404 ? null : `expected 404 for /dev/ (prototypes must not ship), got ${status}`;
  if (kind === 'runtime-config') return status === 200 ? null : `expected 200 for runtime-config, got ${status}`;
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
  // the host answered. 2xx/3xx remain the generic pass shape.
  if (!(status >= 200 && status < 400)) { // generic, and any unknown kind fails closed
    return `expected 2xx/3xx for generic route, got ${status}`;
  }
  return null;
}

/** Body problems for runtime-config: contactEndpoint must be /api/contact. Pure. */
export function runtimeConfigProblems(kind, status, body) {
  if (kind !== 'runtime-config' || status !== 200) return [];
  let value;
  try {
    const text = String(body ?? '');
    value = JSON.parse(text.slice(text.indexOf('{'), text.lastIndexOf('}') + 1)).contactEndpoint;
  } catch { value = undefined; }
  return value === '/api/contact' ? []
    : [`runtime-config contactEndpoint is ${JSON.stringify(value ?? null)}, expected "/api/contact" (support form dead; CONTACT_WEBHOOK_URL unset?)`];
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
export function kindHeaderProblems(kind, status, headers, { promote = false } = {}) {
  if (status !== 200 || !String(headers?.['content-type'] ?? '').includes('text/html')) return [];
  const problems = [];
  const get = (n) => String(headers[n] ?? '').trim();
  if (kind === 'marketing') {
    for (const [name, want] of MARKETING_VALUES) {
      if (get(name) !== want) problems.push(`${name} is ${JSON.stringify(get(name))}, expected ${JSON.stringify(want)}`);
    }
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
    const connectOk = connect.every((t) => ["'self'",'https://license.kasir.mu','https://checkout.paddle.com','https://sandbox-checkout.paddle.com','https://buy.paddle.com','https://sandbox-buy.paddle.com','https://log.paddle.com','https://app.midtrans.com','https://app.sandbox.midtrans.com'].includes(t))
      && connect.includes('https://license.kasir.mu');
    if (!connectOk) problems.push(`content-security-policy connect-src has widened tokens: ${connect.join(' ')}`);
    if (pp !== 'camera=(), microphone=(), geolocation=(), payment=(self)') problems.push(`permissions-policy is ${JSON.stringify(pp)}, expected exact marketing value`);
    if (!get('content-security-policy-report-only').includes('report-uri /__oz/csp-report')) {
      problems.push('content-security-policy-report-only lacks report-uri /__oz/csp-report');
    }
  } else if (kind === 'admin') {
    if (get('strict-transport-security') !== HSTS) problems.push(`strict-transport-security is ${JSON.stringify(get('strict-transport-security'))}, expected ${JSON.stringify(HSTS)}`);
    if (get('x-frame-options') !== 'DENY') problems.push(`x-frame-options is ${JSON.stringify(get('x-frame-options'))}, expected "DENY"`);
    if (get('referrer-policy') !== 'no-referrer') problems.push(`referrer-policy is ${JSON.stringify(get('referrer-policy'))}, expected "no-referrer"`);
    const dirs = directivesOf(get('content-security-policy'));
    if ((dirs.get('default-src') ?? []).join(' ') !== "'none'") problems.push("admin content-security-policy default-src is not 'none'");
    if ((dirs.get('frame-ancestors') ?? []).join(' ') !== "'none'") problems.push("admin content-security-policy frame-ancestors is not 'none'");
    const scriptSrc = scriptSrcOf(get('content-security-policy'));
    const connect = dirs.get('connect-src') ?? [];
    const connectOk = connect.every((t) => ["'self'",'https://kasir.mu','https://dashboard.kasir.mu','https://license.kasir.mu','https://open.er-api.com'].includes(t))
      && connect.includes('https://license.kasir.mu');
    if (!connectOk) problems.push(`admin content-security-policy connect-src has widened tokens: ${connect.join(' ')}`);
    if (!scriptSrc) problems.push('content-security-policy script-src missing');
    else if (!scriptTokensOk(dirs.get('script-src')) || scriptSrc.includes("'unsafe-inline'")) problems.push('admin content-security-policy script-src has widened tokens (worker policy is stricter)');
    // Deliberately no hash/promote requirement: admin inline surface is
    // none, its policy needs no allowlist in either mode.
    void promote;
  }
  return problems;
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
    'content-security-policy': `default-src 'self'; script-src 'self' ${h} https://cdn.paddle.com https://app.midtrans.com https://static.cloudflareinsights.com; connect-src 'self' https://license.kasir.mu https://checkout.paddle.com https://app.midtrans.com; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'self'`,
    'content-security-policy-report-only': `script-src 'self' ${h}; report-uri /__oz/csp-report`,
  };
  const admin = {
    'content-type': 'text/html', 'x-content-type-options': 'nosniff',
    'strict-transport-security': HSTS,
    'referrer-policy': 'no-referrer', 'x-frame-options': 'DENY',
    'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"',
    'content-security-policy': "default-src 'none'; script-src 'self' https://static.cloudflareinsights.com; connect-src 'self' https://kasir.mu https://dashboard.kasir.mu https://license.kasir.mu https://open.er-api.com; frame-ancestors 'none'",
    'content-security-policy-report-only': `script-src 'self' ${h}; report-uri /__oz/csp-report`,
  };
  const byUrl = (url) => {
    if (url.endsWith('/__oz/runtime-config.js')) return { status: 200, headers: { 'content-type': 'application/javascript' }, body: 'window.__OZ_CONFIG__={"licenseApiUrl":"https://license.kasir.mu","contactEndpoint":"/api/contact"};' };
    if (url.endsWith('/dev/')) return { status: 404, headers: marketing };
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
        assert(seen.length === 9, `probed ${seen.length}: ${seen.join(' ')}`);
        assert(seen.includes('https://kasir.mu/en/pricing/') && seen.includes('https://kasir.mu/dev/') && seen.includes('https://kasir.mu/__oz/runtime-config.js') && seen.includes('https://admin.kasir.mu/'), seen.join(' '));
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

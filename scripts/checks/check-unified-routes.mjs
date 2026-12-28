#!/usr/bin/env node
/**
 * scripts/checks/check-unified-routes.mjs — every licence-server route has a Caddy carve-out.
 *
 * Why this exists: the unified image path-routes one public port to two services, and the
 * default branch sends `/api/v1/*` to the RUST one. The licence server is a PocketBase app, so
 * every route it registers needs a carve-out naming it — and a route added without one answers
 * 404 in production while passing every test, because tests talk to the router and never to
 * caddy. That happened: the whole device-link flow (ADR #54 \2.5) sat under an unrouted prefix.
 *
 * The rule is mechanical: for each route the licence server registers in apps/license-server/main.go,
 * its four-segment prefix must appear as a `handle` in apps/unified/Caddyfile that proxies to the
 * PocketBase port. Routes are read from the `se.Router.<METHOD>(...)` registrations, not from
 * main.go's string literals alone: several are registered by constant (midtransSnapPath,
 * paddleWebhookPath, midtransWebhookPath, trialPath, …) declared in sibling files, and a
 * literal-only scan silently missed the whole Midtrans namespace. Nothing here reads caddy
 * semantics beyond that; first-match-wins ordering is not verified, only coverage.
 */
// skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');
// C31: the path is overridable so the negative control can point the gate at a
// deliberately corrupted copy. Default is unchanged, and this is the ONLY way
// to exercise the syntax validator's failure branch without editing a tracked
// file in place. `argv[2]` wins so a report can paste a self-contained command.
// `--self-test` is a flag, not a path: argv[2] is read positionally below, so a bare
// `process.argv[2]` made `--self-test` resolve as a filename and the whole gate died
// with ENOENT before the self-test ever ran. Flags are filtered out first.
const args = process.argv.slice(2).filter((a) => !a.startsWith('--'));
const caddyPath = args[0] ?? join(root, 'apps/unified/Caddyfile');
const caddy = readFileSync(caddyPath, 'utf8');

// ── Caddyfile syntax validation (C31) ────────────────────────────────────────
//
// WHY A PARSER AND NOT `caddy validate`. The real validator is the only thing
// that understands caddy's full grammar, and it is NOT reachable from this
// gate: no `caddy` binary is on PATH here, `ops/docker/Dockerfile.unified`
// copies the binary into the RUNTIME stage of the deployed image (stage 3,
// `COPY --from=caddy /usr/bin/caddy`) where the gate never runs, and this gate
// is invoked by `scripts/check.sh` as a plain node step with no daemon. Pulling
// an image or downloading a binary inside a static gate would add a network
// dependency the brief forbids inventing, so this is the strongest check that
// IS available offline.
//
// WHAT IT CATCHES, and why it is not the old text scan. The previous check
// split the file on the literal `handle ` and read routing off that, so it
// could not see structure at all: a missing closing brace, a stray token or a
// mis-nested block all still yielded the same 7 prefixes and exited 0, while
// caddy would refuse to adapt the file and the container would fail to start.
// This lexer understands comments, quoted strings and escapes (so the `{…}`
// inside the header comment is not a brace), and the parser then checks brace
// balance, statement nesting, top-level shape, and the depth-1 directive
// vocabulary (plus that every `import` resolves).
//
// LIMITS, stated so nobody reads more into a green run than is there: this is
// a STRUCTURAL check, not caddy's grammar. It cannot know a directive's full
// argument grammar, matcher semantics, or whether a block is legal in its
// context. It deliberately does NOT flag an unterminated quoted string, which
// real caddy accepts (verified: `encode "gzip` validates clean) - being
// stricter than caddy here would fail a file that deploys fine. The real
// validator remains the deployed image's own `caddy validate` at start-up.

// Caddy HTTP handler directives legal at DEPTH 1 (directly inside a site
// block or a snippet body).
//
// SCOPE IS DELIBERATE AND NARROW. Sub-directives at depth >= 2 are open-ended
// (a `reverse_proxy` block has health_* and lb_* keys, a `log` block has
// `output`, a `basic_auth` block has user entries), so checking them requires
// caddy's full grammar and a whitelist there produces FALSE POSITIVES - this
// was measured, not assumed: `output`, `user` and `@api` are all legal and were
// all rejected by a depth-agnostic version of this list. A false positive that
// fails a legitimate deploy is worse than the stray token it would catch, so
// the check stops at depth 1 where the set is finite and documented.
//
// A named matcher (`@name`) and a path matcher (`*`, `/foo/*`) are also legal
// at statement position and are accepted by shape, not by list.
const DEPTH1_DIRECTIVES = new Set([
  'abort', 'acme_server', 'basic_auth', 'basicauth', 'bind', 'debug', 'encode',
  'error', 'file_server', 'forward_auth', 'handle', 'handle_errors',
  'handle_path', 'header', 'import', 'invoke', 'log', 'map', 'method',
  // reverse_proxy subdirectives, legal at depth 1 inside a snippet body
  // (the proxy_headers snippet is imported into reverse_proxy blocks).
  'header_down', 'header_up',
  'metrics', 'php_fastcgi', 'push', 'redir', 'request_body', 'request_header',
  'respond', 'reverse_proxy', 'rewrite', 'root', 'route', 'skip_log',
  'templates', 'tls', 'tracing', 'try_files', 'uri', 'vars',
]);

// Directives legal at depth 1 inside the GLOBAL options block (the bare
// `{ ... }` at the very top of the file). Without this the edge-limits
// global block (`servers { timeouts ... }`) reads as an unknown site
// directive and the gate fails a Caddyfile caddy accepts.
const GLOBAL_DIRECTIVES = new Set([
  'acme_ca', 'acme_ca_root', 'acme_dns', 'acme_eab', 'admin', 'auto_https',
  'cert_issuer', 'debug', 'default_bind', 'default_sni', 'email',
  'grace_period', 'http_port', 'https_port', 'key_type', 'local_certs',
  'log', 'ocsp_interval', 'ocsp_stapling', 'on_demand_tls', 'order',
  'persist_config', 'pki', 'preferred_chains', 'renew_interval', 'servers',
  'skip_install_trust', 'storage', 'storage_clean_interval',
]);

/** True for a statement head that is a matcher rather than a directive. */
function isMatcher(head) {
  return head.startsWith('@') || head === '*' || head.startsWith('/');
}

/**
 * Tokenize a Caddyfile: comments, quoted strings, escapes and braces.
 *
 * Line numbers are 1-based. `firstOnLine` marks a token that starts a
 * statement, which is what makes this a parse rather than a scan: a directive
 * is only recognised at statement position, so an argument that happens to
 * spell a directive name is not mistaken for one.
 */
function lexCaddyfile(src) {
  const tokens = [];
  const lines = src.split(/\r?\n/);
  for (let n = 0; n < lines.length; n++) {
    const line = lines[n];
    let first = true;
    let i = 0;
    while (i < line.length) {
      const ch = line[i];
      if (ch === ' ' || ch === '\t') { i++; continue; }
      if (ch === '#') break; // comment runs to end of line
      if (ch === '{') {
        // A placeholder ({client_ip}, {http.request.header.X}) is one token,
        // not a block open: its braces must not move the block stack, or the
        // closing brace of {client_ip} pops the enclosing handle.
        const ph = /^\{[A-Za-z0-9_.\-]+\}/.exec(line.slice(i));
        if (ph) {
          tokens.push({ value: ph[0], line: n + 1, firstOnLine: first });
          first = false; i += ph[0].length; continue;
        }
        tokens.push({ value: ch, line: n + 1, firstOnLine: first });
        first = false; i++; continue;
      }
      if (ch === '}') {
        tokens.push({ value: ch, line: n + 1, firstOnLine: first });
        first = false; i++; continue;
      }
      if (ch === '"') {
        // A quoted token may contain braces and '#'. An unterminated quote
        // runs to end of line rather than erroring - caddy accepts it.
        let j = i + 1; let buf = '';
        while (j < line.length) {
          if (line[j] === '\\' && j + 1 < line.length) { buf += line[j + 1]; j += 2; continue; }
          if (line[j] === '"') { j++; break; }
          buf += line[j]; j++;
        }
        tokens.push({ value: buf, line: n + 1, firstOnLine: first, quoted: true });
        first = false; i = j; continue;
      }
      let j = i;
      while (j < line.length && line[j] !== ' ' && line[j] !== '\t' && line[j] !== '{' && line[j] !== '}') j++;
      tokens.push({ value: line.slice(i, j), line: n + 1, firstOnLine: first });
      first = false; i = j;
    }
  }
  return tokens;
}

/**
 * Structural validation. Returns a list of human-readable problems (empty =
 * the file is structurally sound). Never throws.
 */
function validateCaddyfile(src) {
  const errors = [];
  const tokens = lexCaddyfile(src);
  const snippets = new Set();
  const stack = [];
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i];
    // A closing brace is its own statement wherever it appears -- but a QUOTED "}"
    // is data, not structure. The lexer already marks it (quoted: true) and this
    // check ignored the mark, so `respond "}" 200` reported "unmatched '}'" and
    // failed a Caddyfile that caddy accepts. Found by mutation-testing the parser.
    if (t.value === '}' && !t.quoted) {
      if (stack.length === 0) {
        errors.push(`line ${t.line}: unmatched '}' - a block is closed that was never opened`);
      } else {
        stack.pop();
      }
      i++; continue;
    }
    if (!t.firstOnLine) { i++; continue; }

    // The statement runs to the next line-starting token (or a closing brace).
    const stmt = [];
    let j = i;
    while (
      j < tokens.length &&
      !(tokens[j].value === '}' && !tokens[j].quoted) &&
      (j === i || !tokens[j].firstOnLine)
    ) {
      stmt.push(tokens[j]); j++;
    }
    const head = stmt[0].value;
    // Same rule for the opening side: a quoted "{" is an argument, not a block.
    const last = stmt[stmt.length - 1];
    const opensBlock = last.value === '{' && !last.quoted;

    if (stack.length === 0) {
      if (head === '{') {
        // The global options block: a bare brace with no site address.
        if (!opensBlock) {
          errors.push(`line ${stmt[0].line}: global options block does not open with '{'`);
        }
      } else if (/^\(.+\)$/.test(head)) {
        snippets.add(head.slice(1, -1));
        if (!opensBlock) {
          errors.push(`line ${stmt[0].line}: snippet '${head}' does not open a block with '{'`);
        }
      } else if (!opensBlock) {
        errors.push(`line ${stmt[0].line}: top-level statement '${head}' does not open a block with '{'`);
      }
    } else {
      // Depth 1 only: see DEPTH1_DIRECTIVES for why deeper checks are unsound.
      // Inside the global options block the vocabulary is GLOBAL_DIRECTIVES.
      const vocab = stack[0].head === '{' ? GLOBAL_DIRECTIVES : DEPTH1_DIRECTIVES;
      if (stack.length === 1 && !isMatcher(head) && !vocab.has(head)) {
        errors.push(
          `line ${stmt[0].line}: unrecognized directive '${head}' - caddy would refuse to start` +
            ' (if this is a real caddy directive, add it to DEPTH1_DIRECTIVES)',
        );
      }
      if (head === 'import') {
        const target = stmt[1]?.value;
        if (!target) {
          errors.push(`line ${stmt[0].line}: 'import' names no snippet or file`);
        } else if (!snippets.has(target) && !existsSync(join(dirname(caddyPath), target))) {
          errors.push(
            `line ${stmt[0].line}: 'import ${target}' names neither a snippet defined above it nor a file beside the Caddyfile` +
              ' - caddy refuses to start on an unresolved import',
          );
        }
      }
    }
    if (opensBlock) stack.push({ line: stmt[0].line, head });
    i = j;
  }
  for (const open of stack) {
    errors.push(`line ${open.line}: '${open.head}' opens a block that is never closed with '}'`);
  }
  return errors;
}

// ── Admin-surface deny guard (M10) ───────────────────────────────────────────
//
// The public listener must not reach PocketBase's own administration routes.
// The plan's acceptance for this item is "manual route review + healthcheck";
// a review that nobody re-runs is not a gate, so the review's conclusions are
// pinned here instead:
//
//   1. every denied path is matched by a `respond 404/403` handle, not a proxy
//      — the audit's defect was a proxy that leaned on PocketBase's own auth;
//   2. that handle is listed FIRST for the path, before the `/api/*` default.
//      WHY FILE ORDER, when caddy adapts `handle` blocks in specificity order:
//      the measured adapted config (caddy 2, `caddy adapt`) does put every
//      /api denial ahead of /api/*, because each denial is the longer matcher.
//      That is caddy's sort, not a property of this file, and the plan's
//      requirement is that the FILE cannot re-expose the surface — so the
//      guard is pinned in the file order the diff shows, not left to depend
//      on an adaptation detail a future caddy could change;
//   3. the client-required prefixes still reach PocketBase, so the fix cannot
//      pass by denying the routes shipped clients actually call;
//   4. every surviving proxy block still imports the shared header snippet,
//      /metrics still reaches the sync service, and no `basic_auth` block was
//      introduced (the brief forbids a shared operator credential).
//
// Each of those has a negative control in ADMIN_SELF_TEST_CASES below. Without
// them this function would only ever see the good file, and "the rule holds"
// is indistinguishable from "the rule was never implemented".

// The matcher patterns the file must deny. Kept in sync with the enumeration in
// the Caddyfile header; each names a PocketBase administration route group
// (PocketBase 0.39.6 apis/base.go registers collections, records, auth, logs,
// backups, crons, files, batch, realtime, settings and sql under /api).
const DENIED_ADMIN_PATHS = [
  '/_',                // admin SPA (outside /api)
  '/_/*',              // admin SPA assets and client-side routes
  '/api/collections*', // generic record API, schema import, superuser auth
  '/api/backups*',     // the audit's example: list/create/upload/download/restore
  '/api/settings*',    // instance settings, including stored S3/SMTP credentials
  '/api/admins*',      // legacy (pre-0.23) superuser API
  '/api/logs*',        // request logs
  '/api/files*',       // record file downloads and file tokens
  '/api/realtime*',    // realtime SSE subscriptions
  '/api/batch*',       // superuser batch transaction API
  '/api/sql*',         // superuser raw-SQL API
  '/api/crons*',       // superuser cron control
];

// The PocketBase prefixes a shipped client calls through the public listener.
// Enumerated from the callers, not the server: crates/kasirmu-license/src/
// attestation.rs:32 and crates/kasirmu-core/src/desktop_link.rs:25-35 (desktop),
// website/worker.ts:340-546 (website BFF + account portal), plus the licence
// server's own admin dashboard and the two payment webhooks.
const CLIENT_REQUIRED_PREFIXES = [
  ['/api/v1/license', 'desktop activation/renew/status/attest/crl'],
  ['/api/v1/web', 'account portal login/register/oauth/devices'],
  ['/api/v1/desktop', 'device-link start/consume and email codes'],
  ['/api/v1/pairing', 'pairing start/poll'],
  ['/api/v1/admin', 'licence-server admin dashboard (admin-key gated)'],
  ['/api/v1/paddle', 'Paddle subscription webhook'],
  ['/api/v1/midtrans', 'Midtrans webhook'],
];

/**
 * The `handle` statements of a Caddyfile, in FILE ORDER, each with its matcher
 * pattern, source line and directive tokens. `handle {` (no matcher) is the
 * catch-all and reports pattern ''. Built on lexCaddyfile so comments, quoted
 * strings and nested braces (reverse_proxy's health block) are handled the same
 * way the syntax gate handles them. Never throws.
 */
function handleBlocks(src) {
  const tokens = lexCaddyfile(src);
  const blocks = [];
  let i = 0;
  while (i < tokens.length) {
    const t = tokens[i];
    if (!t.firstOnLine || t.quoted || t.value !== 'handle') { i++; continue; }
    const stmt = [];
    let j = i;
    while (j < tokens.length && !(tokens[j].value === '{' && !tokens[j].quoted)) { stmt.push(tokens[j]); j++; }
    if (j >= tokens.length) break;
    const body = [];
    let depth = 1;
    let k = j + 1;
    while (k < tokens.length) {
      const tk = tokens[k];
      if (tk.value === '{' && !tk.quoted) depth++;
      else if (tk.value === '}' && !tk.quoted) { depth--; if (depth === 0) break; }
      body.push(tk.value);
      k++;
    }
    blocks.push({ pattern: stmt.length > 1 ? stmt[1].value : '', line: t.line, body });
    i = k + 1;
  }
  return blocks;
}

/** Does caddy's path matcher `pattern` cover `path`? (first-match-wins order.) */
function matchesPath(pattern, path) {
  if (pattern === '') return true; // `handle {` catch-all
  if (pattern.endsWith('*')) return path.startsWith(pattern.slice(0, -1));
  return path === pattern;
}

/** The first handle caddy would try for `path`, or undefined when none matches. */
function firstMatch(blocks, path) {
  return blocks.find((b) => matchesPath(b.pattern, path));
}

/** A concrete request path a deny pattern must cover, used as the probe. */
function probePath(pattern) {
  if (pattern.endsWith('*')) return pattern.slice(0, -1) + 'probe';
  return pattern;
}

/** An explicit refusal: `respond 404|403` and no proxy in the same block. */
function isDeny(block) {
  if (block.body.includes('reverse_proxy')) return false;
  const at = block.body.indexOf('respond');
  return at !== -1 && (block.body[at + 1] === '404' || block.body[at + 1] === '403');
}

/** A proxy block: names an upstream and imports the shared header snippet. */
function proxiesTo(block, upstream) {
  return block.body.includes('reverse_proxy') && block.body.includes(upstream);
}

/**
 * Grade one Caddyfile against the deny guard. Returns human-readable problems
 * (empty = the public listener refuses every admin route and still serves the
 * client prefixes). Never throws.
 */
function deniedPathProblem(blocks, pattern) {
  const probe = probePath(pattern);
  const first = firstMatch(blocks, probe);
  if (!first) return pattern + ' is not denied: no handle matches ' + probe + ' at all';
  if (isDeny(first)) return null;
  // A refusing handle may exist but sit after the proxy in the file. Name the
  // two lines instead of reporting a flat 'not denied' - the fix differs: one
  // adds a handle, the other moves it. (Caddy's own adaptation happens to sort
  // the longer /api denial ahead of /api/* today, but the plan's requirement is
  // that the FILE order guarantees it, so a late deny is still a finding.)
  const firstIndex = blocks.indexOf(first);
  const later = blocks.find(
    (b, idx) => idx > firstIndex && isDeny(b) && matchesPath(b.pattern, probe),
  );
  const what = first.pattern === '' ? 'the catch-all `handle {`' : '`handle ' + first.pattern + '`';
  return later
    ? pattern + ' is denied too late: ' + probe + ' is first matched by ' + what + ' at line ' +
      first.line + ', and the refusing handle at line ' + later.line + ' only comes after it -' +
      ' list the deny first so the file, not caddy\'s specificity sort, guarantees the refusal'
    : pattern + ' is NOT denied: ' + probe + ' is first matched by ' + what +
      ' at line ' + first.line + ', which proxies instead of refusing';
}

function clientPrefixProblems(blocks) {
  // The client enumeration must keep working. A deny that swallowed one of
  // these would break a shipped client while looking like a security win.
  const problems = [];
  for (const [prefix, why] of CLIENT_REQUIRED_PREFIXES) {
    const block = firstMatch(blocks, prefix + '/probe');
    if (!block || !proxiesTo(block, 'localhost:8080')) {
      problems.push(
        prefix + '/* no longer reaches PocketBase (needed for ' + why + ')' +
          (block ? '; first match is `handle ' + block.pattern + '` at line ' + block.line : '; nothing matches'),
      );
    }
  }
  return problems;
}

function proxyRouteProblems(src, blocks) {
  // Every surviving proxy route keeps the shared headers; /metrics keeps its
  // upstream; no shared-credential basic auth was added.
  const problems = [];
  for (const block of blocks) {
    if (!block.body.includes('reverse_proxy')) continue;
    if (!block.body.includes('security_headers')) {
      problems.push(
        (block.pattern === '' ? 'the catch-all `handle {`' : '`handle ' + block.pattern + '`') +
          ' at line ' + block.line + ' proxies without `import security_headers`',
      );
    }
  }
  const metrics = firstMatch(blocks, '/metrics');
  if (!metrics || !proxiesTo(metrics, 'localhost:3099')) {
    problems.push('/metrics no longer proxies to the sync service (localhost:3099)');
  }
  const catchAll = blocks.find((b) => b.pattern === '');
  if (!catchAll || !proxiesTo(catchAll, 'localhost:3099')) {
    problems.push('the catch-all `handle { ... }` no longer proxies to the sync service (localhost:3099)');
  }
  if (lexCaddyfile(src).some((t) => !t.quoted && (t.value === 'basic_auth' || t.value === 'basicauth'))) {
    problems.push('the file declares basic_auth/basicauth - a shared operator credential is forbidden here');
  }
  if (!/^:80\s*\{/m.test(src)) {
    problems.push('the public listener is no longer bound as `:80 {` - this item must not change the bind');
  }
  return problems;
}

function checkAdminSurface(src) {
  const problems = [];
  const blocks = handleBlocks(src);

  // 1 + 2: denied first, denied explicitly, and before the /api/* default.
  const defaultIndex = blocks.findIndex((b) => b.pattern === '/api/*');
  if (defaultIndex === -1) {
    problems.push('no `handle /api/* { ... }` block - the routing default this guard orders against is gone');
  }
  for (const pattern of DENIED_ADMIN_PATHS) {
    const problem = deniedPathProblem(blocks, pattern);
    if (problem) problems.push(problem);
  }
  // 3: client prefixes; 4: proxy routes, metrics, bind.
  problems.push(...clientPrefixProblems(blocks));
  problems.push(...proxyRouteProblems(src, blocks));
  return problems;
}

/**
 * A minimal Caddyfile exercising the guard. Each option carves ONE defect into
 * an otherwise-clean file, so every negative control differs from the good
 * fixture by exactly the property it is supposed to catch.
 */
function adminFixture(opts = {}) {
  const denyBlock = (pattern) => [
    '\thandle ' + pattern + ' {',
    '\t\timport security_headers',
    opts.proxyPath === pattern ? '\t\treverse_proxy localhost:8080' : '\t\trespond 404',
    '\t}',
  ];
  const denies = DENIED_ADMIN_PATHS
    .filter((pattern) => pattern !== opts.dropPath)
    .flatMap(denyBlock);
  const clients = CLIENT_REQUIRED_PREFIXES
    .flatMap(([prefix]) => [
      '\thandle ' + prefix + '/* {',
      '\t\timport security_headers',
      '\t\treverse_proxy localhost:8080',
      '\t}',
    ]);
  const defaultBlock = [
    '\thandle /api/* {',
    '\t\timport security_headers',
    '\t\treverse_proxy localhost:8080',
    '\t}',
  ];
  const rest = [
    '\thandle /metrics {',
    '\t\timport security_headers',
    '\t\treverse_proxy localhost:3099',
    '\t}',
    '\thandle {',
    opts.bareCatchAll ? '' : '\t\timport security_headers',
    '\t\treverse_proxy localhost:3099',
    '\t}',
  ].filter((line) => line !== '');
  const blocks = opts.denyAfter
    ? [...clients, ...defaultBlock, ...denies, ...rest]
    : [...denies, ...clients, ...defaultBlock, ...rest];
  // A deny that swallows a client prefix: the failure mode this guard exists
  // to catch in reverse -- a fix that closes the admin surface by closing a
  // route a shipped client calls.
  if (opts.denyClient) {
    blocks.unshift(
      '\thandle ' + opts.denyClient + '* {',
      '\t\timport security_headers',
      '\t\trespond 404',
      '\t}',
    );
  }
  if (opts.basicAuth) blocks.unshift('\tbasic_auth {\n\t\tops $2a$14$notarealhash\n\t}');
  return ':80 {\n' + blocks.join('\n') + '\n}\n';
}

const ADMIN_SELF_TEST_CASES = [
  ['clean fixture: every admin path refused before /api/*', {}, 0],
  ['deny blocks after the /api/* default', { denyAfter: true }, 1, 'denied too late'],
  ['an admin path proxied instead of refused', { proxyPath: '/api/backups*' }, 1],
  ['one admin path not denied at all', { dropPath: '/api/backups*' }, 1],
  ['a shipped-client prefix denied', { denyClient: '/api/v1/web' }, 1],
  ['a proxy block without the shared headers', { bareCatchAll: true }, 1],
  ['a shared-credential basic_auth block', { basicAuth: true }, 1],
];

function adminSelfTest() {
  const failures = [];
  for (const [name, opts, wantMin, wantText] of ADMIN_SELF_TEST_CASES) {
    let problems;
    try {
      problems = checkAdminSurface(adminFixture(opts));
    } catch (err) {
      failures.push('  ' + name + ': checkAdminSurface THREW (' + err.message + ') - it must never throw');
      continue;
    }
    const got = problems.length;
    const ok = wantMin === 0 ? got === 0 : got >= wantMin;
    if (!ok) {
      const want = wantMin === 0 ? 'no problems' : 'at least ' + wantMin + ' problem';
      failures.push('  ' + name + ': expected ' + want + ', reported ' + got);
    } else if (wantText && !problems.some((problem) => problem.includes(wantText))) {
      // The count alone cannot tell a correct diagnosis from a lucky one; the
      // late-deny case must say SO, because 'add a handle' would be the wrong fix.
      failures.push(
        '  ' + name + ': expected a problem naming "' + wantText + '", got: ' +
          (problems.join(' | ') || 'none'),
      );
    }
  }
  if (failures.length === 0) {
    console.log('ADMIN-SURFACE SELF-TEST OK (' + ADMIN_SELF_TEST_CASES.length + ' cases, no file read)');
    return 0;
  }
  console.error('ADMIN-SURFACE SELF-TEST WRONG:');
  for (const line of failures) console.error(line);
  return 2;
}


// ── Edge-limits guard (NETWORK-DOORS-01 residue) ─────────────────────────────
//
// The apps bound every door behind the edge (cloud 2 MiB body / 30s request /
// 10s header / 64 KiB headers; licence 256 KiB body / 10s header / 64 KiB
// headers), but Caddy itself accepted unbounded bodies and headers and held
// slowloris connections at Go defaults, so the edge was the softest door in
// the stack. Both shipped Caddyfiles must therefore carry, mechanically:
//
//   1. a global `servers` block: read_header 10s, read_body 30s, write 2m,
//      idle 1m, max_header_size 65536 (exact bytes — Caddy size units are
//      decimal, so `64KB` would be 64000, not the apps' 64 KiB);
//   2. trusted-proxy client-IP parsing: `trusted_proxies static
//      private_ranges` + `trusted_proxies_strict` (right-to-left, so a
//      client-prepended X-Forwarded-For entry cannot become the key) +
//      `client_ip_headers X-Forwarded-For`;
//   3. `request_body` caps aligned to the apps: 2097152 (cloud 2 MiB) and
//      262144 (licence 256 KiB) somewhere in the file;
//   4. every reverse_proxy overwrites X-Forwarded-For / X-Real-IP with the
//      single parsed {client_ip}, so downstream first-hop keying (cloud
//      token-mint limiter) and hop-count keying (licence limiters, which
//      clamp a short chain to its oldest entry) both key on the real
//      client and never on a client-written value;
//   5. NO live `rate_limit` directive: stock Caddy has no such handler
//      (mholt/caddy-ratelimit is an xcaddy plugin; the unified image copies
//      the stock binary), so a live directive would refuse to adapt and
//      the container would not boot. The conservative plugin zones ship
//      COMMENTED, with the build requirement stated, and the app-level
//      limiters (mint 30/min/IP, licence admin failures 10/15min, OTP and
//      login lanes) remain the enforced layer until the image is rebuilt
//      with the plugin.
const EDGE_REQUIRED = [
  [/read_header\s+10s\b/, 'servers timeouts read_header 10s'],
  [/read_body\s+30s\b/, 'servers timeouts read_body 30s'],
  [/write\s+2m\b/, 'servers timeouts write 2m'],
  [/idle\s+1m\b/, 'servers timeouts idle 1m'],
  [/max_header_size\s+65536\b/, 'max_header_size 65536'],
  [/trusted_proxies\s+static\s+private_ranges\b/, 'trusted_proxies static private_ranges'],
  [/trusted_proxies_strict\b/, 'trusted_proxies_strict'],
  [/client_ip_headers\s+X-Forwarded-For\b/, 'client_ip_headers X-Forwarded-For'],
  [/max_size\s+2097152\b/, 'request_body max_size 2097152 (cloud 2 MiB)'],
  [/max_size\s+262144\b/, 'request_body max_size 262144 (licence 256 KiB)'],
  [/header_up\s+X-Forwarded-For\s+\{client_ip\}/, 'header_up X-Forwarded-For {client_ip}'],
  [/header_up\s+X-Real-IP\s+\{client_ip\}/, 'header_up X-Real-IP {client_ip}'],
];

function checkEdgeLimits(src, label) {
  const problems = [];
  // Grade live config only: commented lines (the plugin zones) must neither
  // satisfy a requirement nor trip the live-rate_limit refusal.
  const live = src.split(/\r?\n/).filter((l) => !l.trimStart().startsWith('#')).join('\n');
  for (const [re, what] of EDGE_REQUIRED) {
    if (!re.test(live)) problems.push(label + ': missing edge limit `' + what + '`');
  }
  if (/^\s*rate_limit\s*\{/m.test(live)) {
    problems.push(
      label + ': live `rate_limit` directive - stock Caddy has no such handler ' +
        '(xcaddy plugin required); keep the zones commented until the image ships it',
    );
  }
  if (!/caddy-ratelimit/.test(src)) {
    problems.push(label + ': the commented caddy-ratelimit plugin zones are gone - ' +
      'the rate-limit build requirement must stay documented in the file');
  }
  return problems;
}

const EDGE_FIXTURE = [
  '{',
  '\tservers {',
  '\t\ttimeouts {',
  '\t\t\tread_body 30s',
  '\t\t\tread_header 10s',
  '\t\t\twrite 2m',
  '\t\t\tidle 1m',
  '\t\t}',
  '\t\tmax_header_size 65536',
  '\t\ttrusted_proxies static private_ranges',
  '\t\ttrusted_proxies_strict',
  '\t\tclient_ip_headers X-Forwarded-For',
  '\t}',
  '}',
  '# rate_limit zones need xcaddy build --with github.com/mholt/caddy-ratelimit',
  ':80 {',
  '\trequest_body {',
  '\t\tmax_size 2097152',
  '\t}',
  '\thandle /api/v1/license/* {',
  '\t\trequest_body {',
  '\t\t\tmax_size 262144',
  '\t\t}',
  '\t\treverse_proxy localhost:8080 {',
  '\t\t\theader_up X-Forwarded-For {client_ip}',
  '\t\t\theader_up X-Real-IP {client_ip}',
  '\t\t}',
  '\t}',
  '}',
  '',
].join('\n');

const EDGE_SELF_TEST_CASES = [
  ['clean edge fixture', EDGE_FIXTURE, 0],
  ['body cap dropped', EDGE_FIXTURE.replace('max_size 2097152', 'max_size 99999999'), 1, '2097152'],
  ['header cap in decimal KB', EDGE_FIXTURE.replace('max_header_size 65536', 'max_header_size 64KB'), 1, '65536'],
  ['strict parsing dropped', EDGE_FIXTURE.replace('\t\ttrusted_proxies_strict\n', ''), 1, 'trusted_proxies_strict'],
  ['xff overwrite dropped', EDGE_FIXTURE.replace('header_up X-Forwarded-For {client_ip}', 'header_up X-Forwarded-For {remote_host}'), 1, 'X-Forwarded-For'],
  ['live rate_limit on stock binary', EDGE_FIXTURE.replace(':80 {', ':80 {\n\trate_limit {\n\t}'), 1, 'rate_limit'],
  ['plugin zones undocumented', EDGE_FIXTURE.replace('mholt/caddy-ratelimit', 'the plugin'), 1, 'caddy-ratelimit'],
];

function edgeSelfTest() {
  const failures = [];
  for (const [name, src, wantMin, wantText] of EDGE_SELF_TEST_CASES) {
    let problems;
    try {
      problems = checkEdgeLimits(src, 'fixture');
    } catch (err) {
      failures.push('  ' + name + ': checkEdgeLimits THREW (' + err.message + ') - it must never throw');
      continue;
    }
    const ok = wantMin === 0 ? problems.length === 0 : problems.length >= wantMin;
    if (!ok) {
      failures.push('  ' + name + ': expected ' + (wantMin === 0 ? 'no problems' : 'at least ' + wantMin + ' problem') +
        ', reported ' + problems.length);
    } else if (wantText && !problems.some((p) => p.includes(wantText))) {
      failures.push('  ' + name + ': expected a problem naming "' + wantText + '", got: ' + (problems.join(' | ') || 'none'));
    }
  }
  // The global options block must also pass the structural validator.
  const syntax = validateCaddyfile(EDGE_FIXTURE);
  if (syntax.length > 0) {
    failures.push('  edge fixture is not structurally valid: ' + syntax.join(' | '));
  }
  if (failures.length === 0) {
    console.log('EDGE-LIMITS SELF-TEST OK (' + EDGE_SELF_TEST_CASES.length + ' cases, no file read)');
    return 0;
  }
  console.error('EDGE-LIMITS SELF-TEST WRONG:');
  for (const line of failures) console.error(line);
  return 2;
}

// ── Self-test: the Caddyfile validator's failure branch ──────────────────────
//
// The gate's whole answer over a broken file is "errors.length === 0 ? pass : fail",
// so a validator that quietly stopped reporting would print a clean run over a
// Caddyfile caddy refuses to adapt. Until now the only way to exercise the failure
// branch was to hand-craft a corrupted copy and point argv[2] at it -- which nobody
// re-runs, so a lexer edit that broke the parser stayed invisible.
//
// Each case is a shape the parser has to classify. The ones marked "must fail" are the
// defects the C31 rewrite was written for: the OLD text scan split on the literal
// "handle " and saw none of them, exiting 0 on all four.
const SELF_TEST_CASES = [
  // --- structurally sound: must report NO errors ---
  ['minimal site block', ':80 {\n  encode gzip\n}\n', 0],
  // A brace inside a QUOTED string is not a brace. The lexer must not count it.
  ['brace inside a quoted string', ':80 {\n  respond "{" 200\n}\n', 0],
  // A brace inside a COMMENT is not a brace either -- the header comment in the real
  // Caddyfile contains one, which is what the old text scan tripped over.
  ['brace inside a comment', ':80 {\n  # a comment with { in it\n  encode gzip\n}\n', 0],
  // Matchers and the "*" head are not directives and must not be graded as unknown.
  ['a matcher head is not a directive', ':80 {\n  @api path /api/*\n  reverse_proxy @api localhost:8080\n}\n', 0],
  // A placeholder's braces are not block braces (edge XFF overwrite).
  ['placeholder braces are not blocks', ':80 {\n  reverse_proxy localhost:8080 {\n    header_up X-Forwarded-For {client_ip}\n  }\n}\n', 0],
  // A brace inside a QUOTED string is data, not structure. Before the fix,
  // `respond "}" 200` reported "unmatched '}'" and failed a Caddyfile caddy accepts.
  //
  // HOW THESE CASES RELATE TO THE THREE GUARDS -- read this before "improving" them.
  // The fix is three guards: the top-of-loop brace branch, the statement-run while
  // condition, and the opensBlock test. They are JOINTLY load-bearing and SINGLY
  // redundant: reverting any ONE of them still accepts this case, because the other
  // two reject the quoted brace independently. Only reverting all three restores the
  // old behaviour and reddens it, which was measured. So a mutation test that reverts
  // one guard says "case survives" and is CORRECT to -- it is not a weak case, it is a
  // redundant fix. What these cases pin is the BEHAVIOUR (a quoted brace is not
  // structure), not the shape of the code that implements it.
  ['a quoted closing brace is data', ':80 {\n  respond "}" 200\n}\n', 0],
  ['a quoted opening brace is data', ':80 {\n  respond "{" 200\n}\n', 0],
  ['a quoted brace does not hide a real unclosed block', ':80 {\n  respond "}" 200\n', 1],
  // --- structurally broken: must report at least one error ---
  ['unclosed block', ':80 {\n  encode gzip\n', 1],
  ['unmatched closing brace', '}\n', 1],
  ['unknown depth-1 directive', ':80 {\n  totally_not_a_directive\n}\n', 1],
  ['top-level statement without a block', 'encode gzip\n', 1],
  ['import that resolves to nothing', ':80 {\n  import nowhere_theres_no_file\n}\n', 1],
  ['snippet declared without a block', '(snip)\n', 1],
];

function selfTest() {
  const failures = [];
  for (const [name, src, wantMin] of SELF_TEST_CASES) {
    let got;
    try {
      got = validateCaddyfile(src).length;
    } catch (err) {
      failures.push('  ' + name + ': validateCaddyfile THREW (' + err.message + ') - it must never throw');
      continue;
    }
    const ok = wantMin === 0 ? got === 0 : got >= wantMin;
    if (!ok) {
      const want = wantMin === 0 ? 'no errors' : 'at least ' + wantMin + ' error';
      failures.push('  ' + name + ': expected ' + want + ', validator reported ' + got);
    }
  }
  if (failures.length > 0) {
    console.error('SELF-TEST WRONG:');
    for (const line of failures) console.error(line);
    return 2;
  }
  console.log('SELF-TEST OK (' + SELF_TEST_CASES.length + ' cases, no file read)');
  return 0;
}

if (process.argv.includes('--self-test')) {
  const rc = selfTest();
  if (rc !== 0) process.exit(rc);
  const arc = adminSelfTest();
  if (arc !== 0) process.exit(arc);
  process.exit(edgeSelfTest());
}

// Grade the validator before grading the tree: a lexer or parser edit that made
// validateCaddyfile report nothing would make the syntax gate pass over any file at all.
{
  const rc = selfTest();
  if (rc !== 0) {
    console.error('VALIDATOR WENT DEAF: not trusting the Caddyfile check below.');
    process.exit(rc);
  }
  const arc = adminSelfTest();
  if (arc !== 0) {
    console.error('ADMIN-SURFACE CHECK WENT DEAF: not trusting the deny guard below.');
    process.exit(arc);
  }
  const erc = edgeSelfTest();
  if (erc !== 0) {
    console.error('EDGE-LIMITS CHECK WENT DEAF: not trusting the edge guard below.');
    process.exit(erc);
  }
}

const syntaxErrors = validateCaddyfile(caddy);
if (syntaxErrors.length > 0) {
  console.error('unified-routes: ' + caddyPath + ' is not structurally valid caddy: ');
  for (const e of syntaxErrors) console.error('  - ' + e);
  console.error('Caddy refuses to adapt a file like this at container start, so the deploy builds and then does not boot.');
  process.exit(1);
}

// The whole licence-server package: route constants live in the file that owns the handler.
const dir = join(root, 'apps/license-server');
const sources = readdirSync(dir)
  .filter((f) => f.endsWith('.go') && !f.endsWith('_test.go'))
  .sort()
  .map((f) => [f, readFileSync(join(dir, f), 'utf8')]);
const main = sources.find(([f]) => f === 'main.go')?.[1] ?? '';

// Route constants: `fooPath = "/api/…"`, with or without its own `const` keyword.
const routeConstants = new Map();
for (const [, src] of sources) {
  for (const m of src.matchAll(/^[ \t]*(?:const[ \t]+)?(\w+)[ \t]*=[ \t]*"(\/api\/[^"]*)"/gm)) {
    routeConstants.set(m[1], m[2]);
  }
}

// The routes actually registered: each argument is a literal or one of those constants.
const prefixes = new Set();
const unresolved = [];
for (const m of main.matchAll(/se\.Router\.[A-Z]+\([ \t]*([^,]+?)[ \t]*,/g)) {
  const arg = m[1];
  const route = arg.startsWith('"') ? arg.slice(1, -1) : routeConstants.get(arg);
  if (route?.startsWith('/api/')) prefixes.add(route.split('/').slice(0, 4).join('/'));
  else unresolved.push(arg);
}
if (unresolved.length > 0) {
  console.error(
    'unified-routes: could not resolve ' +
      unresolved.length +
      ' route registration(s) in main.go — the parser drifted: ' +
      unresolved.join(', '),
  );
  process.exit(2);
}
if (prefixes.size === 0) {
  console.error('unified-routes: found no /api routes in the licence server — the parser drifted');
  process.exit(2);
}

// The handle blocks in FILE ORDER, each with the service it reaches: order decides.
const handles = [];
for (const block of caddy.split('handle ').slice(1)) {
  const pattern = block.split(/\s/)[0];
  if (!pattern.startsWith('/api/')) continue;
  const target = block.match(/reverse_proxy\s+(\S+)/)?.[1] ?? '';
  handles.push({ pattern, pocketbase: target.endsWith(':8080'), headers: block.includes('import security_headers') });
}
if (handles.length === 0) {
  console.error('unified-routes: found no /api handle blocks in apps/unified/Caddyfile');
  process.exit(2);
}

/** The service the first matching handle sends this prefix to. */
function resolvesTo(prefix) {
  const first = handles.find((h) =>
    h.pattern.endsWith('*')
      ? (prefix + '/').startsWith(h.pattern.slice(0, -1))
      : prefix === h.pattern,
  );
  return first ? (first.pocketbase ? 'pocketbase' : 'rust') : 'none';
}

const missing = [...prefixes].filter((prefix) => resolvesTo(prefix) !== 'pocketbase').sort();

// Every block must import the shared header snippet: a carve-out added without it serves its
// endpoints with no nosniff, no frame-deny, no referrer policy and no HSTS, which is invisible
// in a diff that only reads the routing. Caught one such block (the device-link carve-out).
const bare = handles.filter((h) => !h.headers).map((h) => h.pattern);

// The public listener's admin-surface guard (M10). Graded on the same file the
// coverage check above reads, so the two cannot disagree about which handles exist.
const adminProblems = checkAdminSurface(caddy);

// The edge-limits guard grades BOTH shipped Caddyfiles: the unified image's
// and the standalone gateway example, which is the same edge in the
// two-container shape and drifted soft in exactly the same way.
const gatewayPath = join(root, 'ops/gateway/Caddyfile.example');
const gateway = readFileSync(gatewayPath, 'utf8');
const gatewaySyntax = validateCaddyfile(gateway);
const edgeProblems = [
  ...checkEdgeLimits(caddy, 'apps/unified/Caddyfile'),
  ...gatewaySyntax.map((e) => 'ops/gateway/Caddyfile.example: ' + e),
  ...checkEdgeLimits(gateway, 'ops/gateway/Caddyfile.example'),
];

if (missing.length === 0 && bare.length === 0 && adminProblems.length === 0 && edgeProblems.length === 0) {
  console.log(
    'unified-routes: OK — ' + prefixes.size + ' licence-server route prefix(es), each resolving to :8080',
  );
  for (const prefix of [...prefixes].sort()) console.log('  ' + prefix + '/* -> ' + resolvesTo(prefix));
  console.log(
    'unified-routes: admin surface denied — ' + DENIED_ADMIN_PATHS.length +
      ' PocketBase admin path(s) answer 404 before the /api/* default',
  );
  console.log(
    'unified-routes: edge limits pinned — timeouts, header/body caps and ' +
      'trusted-proxy client-IP overwrite in both shipped Caddyfiles',
  );
  process.exit(0);
}

for (const pattern of bare) {
  console.error('  - ' + pattern + ' does not `import security_headers`');
}
for (const problem of adminProblems) console.error('  - ' + problem);
for (const problem of edgeProblems) console.error('  - ' + problem);
console.error(
  'unified-routes: ' + adminProblems.length + ' admin-surface problem(s); the PocketBase admin routes must be',
);
console.error('refused with an explicit `respond 404` before the /api/* default, never proxied.');
console.error('unified-routes: ' + missing.length + ' route prefix(es) reach the Rust service by default');
for (const prefix of missing) console.error('  - ' + prefix + '/* is not carved out; add a matching handle block');
console.error('A route without a carve-out answers 404 in production while its tests pass.');
process.exit(1);
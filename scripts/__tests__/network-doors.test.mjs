#!/usr/bin/env node
/**
 * scripts/__tests__/network-doors.test.mjs
 *
 * Wave5 network-doors sweep: listeners that only ever serve loopback
 * consumers must bind loopback, and the website dev server must not
 * serve files outside website/dist.
 *
 * - apps/unified/supervisord.conf: PocketBase is reached only by the
 *   in-container Caddy (localhost:8080), the healthcheck (localhost)
 *   and the operator tunnel (127.0.0.1). Binding 0.0.0.0 lets anything
 *   that can reach the container network hit the PocketBase admin
 *   surface directly, bypassing the Caddyfile deny list.
 * - prototypes/kds-prototype-server.bat: the Cloudflare tunnel targets
 *   127.0.0.1:8765; binding 0.0.0.0 additionally exposes the whole
 *   prototypes/ directory (with directory listing) to the LAN.
 * - website/serve-local.mjs: a local preview server. It bound 0.0.0.0
 *   and joined the decoded URL path onto dist/ without containment,
 *   so /%2e%2e%2fserve-local.mjs (and any ../ chain) read arbitrary
 *   files off the developer machine, LAN-reachable.
 *
 * Run:  node --test scripts/__tests__/network-doors.test.mjs
 */
// skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import { describe, it } from 'node:test';
import assert from 'node:assert';
import { readFileSync } from 'node:fs';
import { spawn } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), '..', '..');

describe('loopback-only listeners bind loopback', () => {
  it('unified PocketBase binds 127.0.0.1, not 0.0.0.0', () => {
    const conf = readFileSync(join(ROOT, 'apps/unified/supervisord.conf'), 'utf8');
    assert.match(conf, /pocketbase serve --http=127\.0\.0\.1:8080/);
    assert.doesNotMatch(conf, /--http=0\.0\.0\.0:8080/);
  });

  it('KDS prototype server binds 127.0.0.1, not 0.0.0.0', () => {
    const bat = readFileSync(join(ROOT, 'prototypes/kds-prototype-server.bat'), 'utf8');
    assert.match(bat, /http\.server 8765 --bind 127\.0\.0\.1/);
    assert.doesNotMatch(bat, /--bind 0\.0\.0\.0/);
  });

  it('website serve-local binds 127.0.0.1, not 0.0.0.0', () => {
    const src = readFileSync(join(ROOT, 'website/serve-local.mjs'), 'utf8');
    assert.match(src, /server\.listen\(PORT, '127\.0\.0\.1'/);
    assert.doesNotMatch(src, /server\.listen\(PORT, '0\.0\.0\.0'/);
  });
});

describe('compose redis publishes loopback only', () => {
  it('base and e2e stacks do not expose unauthenticated redis to the LAN', () => {
    // Redis here has no AUTH configured and nothing host-side needs it
    // beyond localhost debugging; services reach it on the compose
    // network. The prod override already unpublishes it entirely, and
    // the dev-postgres compose already binds its publish to loopback.
    const base = readFileSync(join(ROOT, 'ops/docker/docker-compose.yml'), 'utf8');
    assert.match(base, /"127\.0\.0\.1:6379:6379"/);
    assert.doesNotMatch(base, /- "6379:6379"/);
    const e2e = readFileSync(join(ROOT, 'ops/docker/docker-compose.e2e.yml'), 'utf8');
    assert.match(e2e, /"127\.0\.0\.1:\$\{E2E_REDIS_PORT:-6379\}:6379"/);
  });
});

describe('compose licence/cloud publish loopback only', () => {
  it('standalone, base, prod and e2e stacks keep Caddy the sole public door', () => {
    // Publishing 8080/3099 on all interfaces bypasses the Caddy admin
    // deny list, breaks X-Forwarded-For trust (rate-limit keys become
    // spoofable) and serves plain HTTP. The proxy is same-host, so the
    // publish binds loopback; external publish must be an explicit
    // operator edit, never the shipped default.
    const standalone = readFileSync(join(ROOT, 'apps/license-server/docker-compose.yml'), 'utf8');
    assert.match(standalone, /"127\.0\.0\.1:8080:8080"/);
    assert.doesNotMatch(standalone, /- "8080:8080"/);

    const base = readFileSync(join(ROOT, 'ops/docker/docker-compose.yml'), 'utf8');
    assert.match(base, /"127\.0\.0\.1:\$\{OZ_API_PORT:-3099\}:\$\{OZ_API_PORT:-3099\}"/);
    assert.match(base, /"127\.0\.0\.1:8080:8080"/);
    assert.doesNotMatch(base, /- "8080:8080"/);
    assert.doesNotMatch(base, /- "\$\{OZ_API_PORT:-3099\}:\$\{OZ_API_PORT:-3099\}"/);

    const prod = readFileSync(join(ROOT, 'ops/docker/docker-compose.prod.yml'), 'utf8');
    assert.match(prod, /"127\.0\.0\.1:\$\{OZ_API_PORT:-3099\}:\$\{OZ_API_PORT:-3099\}"/);
    assert.match(prod, /"127\.0\.0\.1:8080:8080"/);
    assert.doesNotMatch(prod, /- "8080:8080"/);
    assert.doesNotMatch(prod, /- "\$\{OZ_API_PORT:-3099\}:\$\{OZ_API_PORT:-3099\}"/);

    const e2e = readFileSync(join(ROOT, 'ops/docker/docker-compose.e2e.yml'), 'utf8');
    assert.match(e2e, /"127\.0\.0\.1:\$\{E2E_CLOUD_PORT:-3099\}:3099"/);
    assert.match(e2e, /"127\.0\.0\.1:\$\{E2E_LICENSE_PORT:-8080\}:8080"/);
  });
});

describe('gateway example denies the PocketBase admin surface', () => {
  it('license site refuses admin paths like the unified Caddyfile', () => {
    const gw = readFileSync(join(ROOT, 'ops/gateway/Caddyfile.example'), 'utf8');
    // The unified image denies these at its edge; the copy-paste gateway
    // example proxied every path, re-exposing the admin SPA, generic
    // record API, backups, settings, logs, files, realtime, batch,
    // SQL and cron APIs to the internet.
    for (const path of [
      '/_/*', '/api/collections*', '/api/backups*', '/api/settings*',
      '/api/logs*', '/api/files*', '/api/realtime*', '/api/batch*',
      '/api/sql*', '/api/crons*', '/api/admins*',
    ]) {
      assert.ok(gw.includes(`handle ${path}`), `gateway example missing deny for ${path}`);
    }
  });
});

describe('website serve-local containment', () => {
  it('refuses encoded path traversal outside dist/', async () => {
    const port = 20000 + Math.floor(Math.random() * 20000);
    const child = spawn(process.execPath, [join(ROOT, 'website/serve-local.mjs')], {
      env: { ...process.env, PORT: String(port) },
      stdio: 'ignore',
    });
    try {
      // Wait for the listener.
      let up = false;
      for (let i = 0; i < 50 && !up; i++) {
        try {
          await fetch(`http://127.0.0.1:${port}/`);
          up = true;
        } catch {
          await new Promise((r) => setTimeout(r, 100));
        }
      }
      assert.ok(up, 'serve-local did not start');

      for (const path of [
        '/%2e%2e%2fserve-local.mjs',
        '/%2e%2e/%2e%2e/package.json',
        '/..%2fserve-local.mjs',
      ]) {
        const res = await fetch(`http://127.0.0.1:${port}${path}`);
        const body = await res.text();
        // 404.html is served (with 200) for refused paths, so assert on
        // leak markers, not status: the server source and package.json.
        assert.ok(
          !body.includes('CACHE_POLICY') && !body.includes('"dependencies"'),
          `traversal ${path} leaked a file outside dist/ (status ${res.status})`,
        );
      }
    } finally {
      child.kill();
    }
  });
});

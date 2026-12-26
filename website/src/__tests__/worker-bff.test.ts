import { describe, it, expect, vi, beforeEach } from 'vitest';
import worker from '../../worker';

const env = {
  ASSETS: { fetch: vi.fn(async (_req: Request) => new Response('static')) },
  LICENSE_API_URL: 'https://license.test.kasir.mu',
};
const H = { 'Content-Type': 'application/json', Origin: 'https://kasir.mu', 'Sec-Fetch-Site': 'same-origin', 'X-Oz-Bff': '1' };
const post = (path: string, headers: Record<string,string> = H, host = 'kasir.mu') =>
  new Request(`https://${host}${path}`, { method: 'POST', headers, body: JSON.stringify({ email: 'a@b.co', password: 'x' }) });
const upstream = (body: unknown, status = 200, headers: Record<string,string> = {}) =>
  vi.fn(async () => new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json', ...headers } }));

describe('BFF deploy-A additive worker slice', () => {
  beforeEach(() => vi.restoreAllMocks());

  it('mint login strips token, sets host-only cookie + hint, fresh upstream headers', async () => {
    global.fetch = upstream({ token: 'tok123', expires_at: 'x', tenant: { email: 'a@b.co' } }) as never;
    const req = post('/__oz/auth/login', { ...H, Authorization: 'Bearer evil', Cookie: 'kasirmu_session=old', 'X-Forwarded-For': '1.2.3.4', 'CF-Connecting-IP': '9.9.9.9' });
    const res = await worker.fetch(req, env);
    expect(res.status).toBe(200);
    const body = await res.json() as Record<string, unknown>;
    expect(body.token).toBeUndefined();
    expect(body.tenant).toEqual({ email: 'a@b.co' });
    const cookies = res.headers.getSetCookie().join('\n');
    expect(cookies).toContain('kasirmu_session=tok123');
    expect(cookies).toContain('HttpOnly');
    expect(cookies.split('\n')[0]).not.toContain('Domain='); // session host-only; hint carries Domain
    expect(cookies).toContain('oz_signed_in=1');
    const [url, init] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(url).toBe('https://license.test.kasir.mu/api/v1/web/login');
    const uh = new Headers(init.headers);
    expect(uh.get('Authorization')).toBeNull();
    expect(uh.get('Cookie')).toBeNull();
    expect(uh.get('Origin')).toBe('https://kasir.mu');
    expect(uh.get('X-Forwarded-For')).toBe('9.9.9.9');
  });

  it.each(['verify-otp', 'reset-password'])('mint %s strips token', async (name) => {
    global.fetch = upstream({ token: 't2' }) as never;
    const res = await worker.fetch(post(`/__oz/auth/${name}`), env);
    expect(res.status).toBe(200);
    expect((await res.json() as Record<string,unknown>).token).toBeUndefined();
    expect(res.headers.getSetCookie().join()).toContain('kasirmu_session=t2');
  });

  it('admin mint scopes cookie to admin host, no hint', async () => {
    global.fetch = upstream({ token: 'adm' }) as never;
    const res = await worker.fetch(post('/__oz/auth/login', { ...H, Origin: 'https://admin.kasir.mu' }, 'admin.kasir.mu'), env);
    const cookies = res.headers.getSetCookie().join('\n');
    expect(cookies).toContain('Domain=admin.kasir.mu');
    expect(cookies).not.toContain('oz_signed_in');
  });

  it('mint non-200 passes through, no cookie; 200 without token is 502', async () => {
    global.fetch = upstream({ error: 'invalid', retry_after: 7 }, 429, { 'Retry-After': '7' }) as never;
    let res = await worker.fetch(post('/__oz/auth/login'), env);
    expect(res.status).toBe(429);
    expect(res.headers.get('Retry-After')).toBe('7');
    expect(res.headers.getSetCookie()).toHaveLength(0);
    global.fetch = upstream({ ok: true }) as never;
    res = await worker.fetch(post('/__oz/auth/login'), env);
    expect(res.status).toBe(502);
  });

  it.each(['request-otp', 'register', 'request-password-reset'])('anon %s proxies without cookie mint', async (name) => {
    global.fetch = upstream({ ok: true }) as never;
    const res = await worker.fetch(post(`/__oz/auth/${name}`), env);
    expect(res.status).toBe(200);
    expect(res.headers.getSetCookie()).toHaveLength(0);
    const [url] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(url).toBe(`https://license.test.kasir.mu/api/v1/web/${name}`);
  });

  it('CSRF matrix: origin, metadata, custom header all required on mutations', async () => {
    global.fetch = upstream({ token: 't' }) as never;
    for (const h of [
      { ...H, Origin: 'https://evil.example' },
      { 'Content-Type': 'application/json', 'Sec-Fetch-Site': 'same-origin', 'X-Oz-Bff': '1' },
      { ...H, 'Sec-Fetch-Site': 'cross-site' },
      { ...H, 'Sec-Fetch-Site': 'same-site' },
      { 'Content-Type': 'application/json', Origin: 'https://kasir.mu', 'Sec-Fetch-Site': 'same-origin' },
    ]) {
      const res = await worker.fetch(post('/__oz/auth/login', h as Record<string,string>), env);
      expect(res.status).toBe(403);
    }
    expect(global.fetch).not.toHaveBeenCalled();
  });

  it('api proxy injects cookie Bearer, strips inbound auth/cookie', async () => {
    global.fetch = upstream({ email: 'a@b.co' }) as never;
    const req = new Request('https://kasir.mu/__oz/api/web/me', {
      headers: { Cookie: 'kasirmu_session=real', Authorization: 'Bearer evil', 'Sec-Fetch-Site': 'same-origin' },
    });
    const res = await worker.fetch(req, env);
    expect(res.status).toBe(200);
    const [url, init] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(url).toBe('https://license.test.kasir.mu/api/v1/web/me');
    const uh = new Headers(init.headers);
    expect(uh.get('Authorization')).toBe('Bearer real');
    expect(uh.get('Cookie')).toBeNull();
  });

  it('api allowlist default-deny: method, path, encoded separators, id segments', async () => {
    global.fetch = upstream({ ok: true }) as never;
    const cookie = { Cookie: 'kasirmu_session=real', 'Sec-Fetch-Site': 'same-origin' };
    const cases: Array<[string, RequestInit]> = [
      ['/__oz/api/web/usage', { headers: cookie }],
      ['/__oz/api/web/me', { method: 'POST', headers: { ...cookie, ...H }, body: '{}' }],
      ['/__oz/api/admin/tenants', { headers: cookie }],
      ['/__oz/api/web%2fme', { headers: cookie }],
      ['/__oz/api/web/devices/a%2fb/revoke', { method: 'POST', headers: { ...cookie, ...H }, body: '{}' }],
      ['/__oz/api/web/devices/../revoke', { method: 'POST', headers: { ...cookie, ...H }, body: '{}' }],
      ['/__oz/auth/exchange-consume', { method: 'POST', headers: H, body: '{}' }],
    ];
    for (const [path, init] of cases) {
      const res = await worker.fetch(new Request(`https://kasir.mu${path}`, init), env);
      expect(res.status, path).toBe(404);
    }
    expect(global.fetch).not.toHaveBeenCalled();
  });

  it('api mutations need cookie + CSRF; GET navigation rejected', async () => {
    global.fetch = upstream({ ok: true }) as never;
    let res = await worker.fetch(post('/__oz/api/web/set-password'), env);
    expect(res.status).toBe(401);
    res = await worker.fetch(post('/__oz/api/web/set-password', { ...H, Cookie: 'kasirmu_session=r' }), env);
    expect(res.status).toBe(200);
    const nav = new Request('https://kasir.mu/__oz/api/web/me', { headers: { Cookie: 'kasirmu_session=r', 'Sec-Fetch-Site': 'none' } });
    res = await worker.fetch(nav, env);
    expect(res.status).toBe(403);
  });

  it('exchange-issue cookie-authed returns code only', async () => {
    global.fetch = upstream({ code: 'abc' }) as never;
    const res = await worker.fetch(post('/__oz/auth/exchange-issue', { ...H, Cookie: 'kasirmu_session=r' }), env);
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ code: 'abc' });
    const [, init] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(new Headers(init.headers).get('Authorization')).toBe('Bearer r');
  });

  it('session identity + legacy token (deploy A)', async () => {
    global.fetch = upstream({ email: 'a@b.co', tenant_id: 't1', expires_at: 'x', absolute_expires_at: 'y' }) as never;
    const req = new Request('https://kasir.mu/__oz/session', { headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' } });
    const res = await worker.fetch(req, env);
    expect(await res.json()).toEqual({ signedIn: true, email: 'a@b.co', token: 'tok' });
    const [url, init] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(url).toBe('https://license.test.kasir.mu/api/v1/web/session');
    expect(new Headers(init.headers).get('Authorization')).toBe('Bearer tok');
    expect(init.signal).toBeInstanceOf(AbortSignal);
    const anon = await worker.fetch(new Request('https://kasir.mu/__oz/session', { headers: { 'Sec-Fetch-Site': 'same-origin' } }), env);
    expect(await anon.json()).toEqual({ signedIn: false, email: null, token: null });
    expect(global.fetch).toHaveBeenCalledTimes(1);
  });

  it('session dead cookie clears every scope + hint', async () => {
    global.fetch = upstream({ error: 'invalid or expired session' }, 401) as never;
    const res = await worker.fetch(new Request('https://kasir.mu/__oz/session', {
      headers: { Cookie: 'kasirmu_session=dead', 'Sec-Fetch-Site': 'same-origin' },
    }), env);
    expect(await res.json()).toEqual({ signedIn: false, email: null, token: null });
    const cookies = res.headers.getSetCookie();
    expect(cookies.filter((c) => c.startsWith('kasirmu_session=;'))).toHaveLength(2);
    expect(cookies.filter((c) => c.startsWith('oz_session=;'))).toHaveLength(2);
    expect(cookies.join('\n')).toContain('Domain=kasir.mu');
    expect(cookies.join('\n')).toContain('oz_signed_in=;');
    expect(cookies.every((c) => c.includes('Max-Age=0'))).toBe(true);
  });

  it('session upstream failure or malformed identity fails open on presence', async () => {
    const req = () => new Request('https://admin.kasir.mu/__oz/session', {
      headers: { Cookie: 'kasirmu_session=tok', 'Sec-Fetch-Site': 'same-origin' },
    });
    for (const impl of [
      upstream({ error: 'down' }, 503),
      vi.fn(async () => { throw new Error('down'); }),
      upstream({ email: 42 }),
      upstream({ email: '' }),
      vi.fn(async () => new Response('not json', { status: 200 })),
    ]) {
      global.fetch = impl as never;
      const res = await worker.fetch(req(), env);
      expect(await res.json()).toEqual({ signedIn: true, email: null, token: 'tok' });
      expect(res.headers.getSetCookie()).toHaveLength(0);
    }
  });

  it('admin logout revokes upstream then clears cookie; failure 502 keeps cookie', async () => {
    const calls: any[] = [];
    global.fetch = vi.fn(async (url: string, init: any) => { calls.push([url, init]); return new Response('{}', { status: 200 }); }) as never;
    const req = () => new Request('https://admin.kasir.mu/__oz/logout', { method: 'POST',
      headers: { Origin: 'https://admin.kasir.mu', 'Sec-Fetch-Site': 'same-origin', 'X-Oz-Bff': '1', Cookie: 'kasirmu_session=admintok' } });
    let res = await worker.fetch(req(), env);
    expect(res.status).toBe(302);
    expect(calls[0][0]).toBe('https://license.test.kasir.mu/api/v1/web/logout');
    expect(new Headers(calls[0][1].headers).get('Authorization')).toBe('Bearer admintok');
    expect(res.headers.getSetCookie().join()).toContain('Max-Age=0');
    global.fetch = vi.fn(async () => new Response('{}', { status: 502 })) as never;
    res = await worker.fetch(req(), env);
    expect(res.status).toBe(502);
    expect(res.headers.getSetCookie()).toHaveLength(0);
  });

  it('enterprise trial proxies same-origin, forwards CF IP, returns key only', async () => {
    global.fetch = upstream({ status: 'trial_key_minted', license_key: 'ENT-KEY', email: 'a@b.co', tier_key: 'enterprise' }) as never;
    const req = new Request('https://kasir.mu/__oz/enterprise-trial', { method: 'POST',
      headers: { ...H, 'CF-Connecting-IP': '9.9.9.9', Authorization: 'Bearer <redacted>', Cookie: 'kasirmu_session=old', 'X-Forwarded-For': '1.2.3.4' },
      body: JSON.stringify({ approval_code: 'ENT-VALID-01', email: ' A@B.co ', extra: 'drop' }) });
    const res = await worker.fetch(req, env);
    expect(res.status).toBe(200);
    expect(await res.json()).toEqual({ license_key: 'ENT-KEY' });
    const [url, init] = (global.fetch as never as ReturnType<typeof vi.fn>).mock.calls[0];
    expect(url).toBe('https://license.test.kasir.mu/api/v1/license/enterprise-trial');
    expect(JSON.parse(init.body)).toEqual({ approval_code: 'ENT-VALID-01', email: 'a@b.co' });
    const uh = new Headers(init.headers);
    expect(uh.get('Authorization')).toBeNull(); expect(uh.get('Cookie')).toBeNull();
    expect(uh.get('X-Forwarded-For')).toBe('9.9.9.9');
    expect(init.signal).toBeInstanceOf(AbortSignal);
  });

  it('enterprise trial CSRF + shape gates never reach upstream', async () => {
    global.fetch = upstream({ license_key: 'K' }) as never;
    const mk = (headers: Record<string,string>, body: string) => new Request('https://kasir.mu/__oz/enterprise-trial', { method: 'POST', headers, body });
    const good = JSON.stringify({ approval_code: 'ENT-VALID-01', email: 'a@b.co' });
    for (const req of [
      mk({ ...H, Origin: 'https://evil.example' }, good),
      mk({ 'Content-Type': 'application/json', Origin: 'https://kasir.mu', 'Sec-Fetch-Site': 'same-origin' }, good),
      mk({ ...H, 'Sec-Fetch-Site': 'cross-site' }, good),
      mk(H, 'not json'),
      mk(H, JSON.stringify({ approval_code: 'SHORT', email: 'a@b.co' })),
      mk(H, JSON.stringify({ approval_code: 'ENT-VALID-01', email: 'nope' })),
      mk(H, JSON.stringify({ approval_code: 'x'.repeat(5000), email: 'a@b.co' })),
      new Request('https://kasir.mu/__oz/enterprise-trial', { headers: { 'Sec-Fetch-Site': 'same-origin' } }),
      new Request('https://admin.kasir.mu/__oz/enterprise-trial', { method: 'POST', headers: { ...H, Origin: 'https://admin.kasir.mu' }, body: good }),
    ]) {
      const res = await worker.fetch(req, env);
      expect([302, 400, 403, 404, 405, 413]).toContain(res.status); // 302 = admin host login gate
      expect(await res.text()).not.toContain('ENT-VALID');
    }
    expect(global.fetch).not.toHaveBeenCalled();
  });

  it('enterprise trial upstream errors are generic, status/Retry-After kept', async () => {
    const req = () => new Request('https://kasir.mu/__oz/enterprise-trial', { method: 'POST', headers: H,
      body: JSON.stringify({ approval_code: 'ENT-VALID-01', email: 'a@b.co' }) });
    global.fetch = upstream({ error: 'approval code has already been redeemed' }, 409) as never;
    let res = await worker.fetch(req(), env);
    expect(res.status).toBe(409);
    expect(await res.text()).not.toContain('already been redeemed');
    global.fetch = upstream({ error: 'rate limit exceeded, try again later' }, 429, { 'Retry-After': '60' }) as never;
    res = await worker.fetch(req(), env);
    expect(res.status).toBe(429); expect(res.headers.get('Retry-After')).toBe('60');
    for (const impl of [upstream({ error: 'server misconfiguration: tenants' }, 500),
      upstream({ status: 'trial_key_minted' }), upstream({ license_key: 42 }),
      vi.fn(async () => new Response('not json', { status: 200 })),
      vi.fn(async () => { throw new Error('down'); })]) {
      global.fetch = impl as never;
      res = await worker.fetch(req(), env);
      expect(res.status).toBe(502);
      expect(await res.text()).not.toContain('misconfiguration');
    }
  });
});

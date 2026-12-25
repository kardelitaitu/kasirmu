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

export function headerProblems(status, headers, { promote = false } = {}) {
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
    if (promote && !hashed) problems.push('content-security-policy script-src has no sha256 hash sources (CSP_PROMOTE=1 expected)');
    if (promote && unsafe) problems.push("content-security-policy script-src still has 'unsafe-inline' (CSP_PROMOTE=1 expected)");
    if (!promote && hashed && !unsafe) problems.push('content-security-policy is promoted but CSP_PROMOTE is not set for verify-deploy');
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
    name: 'WIRING: CSP_PROMOTE=1 passes only a promoted enforcing policy',
    run: async () => {
      const h = "'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='";
      const base = { 'content-type': 'text/html', 'x-content-type-options': 'nosniff', 'referrer-policy': 'strict-origin-when-cross-origin', 'content-security-policy-report-only': `script-src 'self' ${h}`, 'reporting-endpoints': 'csp-endpoint="https://kasir.mu/__oz/csp-report"' };
      const run = (csp, promote) => runMain({ toml: tomlWith('routes = ["a.example/*"]'), promote, fetchStatus: async () => ({ status: 200, headers: { ...base, 'content-security-policy': csp } }) });
      assert((await run(`script-src 'self' ${h}; style-src 'self' 'unsafe-inline'`, true)).exit === 0, 'promoted+flag');
      const bad = await run("script-src 'self' 'unsafe-inline'", true);
      assert(bad.exit === 1 && /CSP_PROMOTE/.test(bad.stderr), bad.stderr);
      const mis = await run(`script-src 'self' ${h}`, false);
      assert(mis.exit === 1 && /promoted but CSP_PROMOTE/.test(mis.stderr), mis.stderr);
    },
  };
}

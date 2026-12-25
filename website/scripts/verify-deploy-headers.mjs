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
export function headerProblems(status, headers) {
  if (status !== 200) return [];
  if (!String(headers?.['content-type'] ?? '').includes('text/html')) return [];
  const problems = [];
  if (!String(headers['content-security-policy'] ?? '').trim()) {
    problems.push('content-security-policy missing');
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

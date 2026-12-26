/**
 * Durable CSP mode marker (scripts/csp-mode.json).
 *
 * Promotion used to live only in the CSP_PROMOTE env of one build:
 * the next CI deploy (no env) silently reverted it, a plain local
 * rebuild un-promoted, and verify-deploy graded whatever mode the
 * operator remembered to export. The committed marker is now the
 * source of truth every build and verify reads; CSP_PROMOTE, when
 * set, must AGREE with it or the run fails naming the marker —
 * an env-only promotion is exactly the revert this prevents.
 * Promotion/rollback is a one-line marker edit in a commit, so CI,
 * local deploys and verify all move together. See _headers runbook.
 */
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const CSP_MODES = ['report-only', 'promoted'];

/** Marker text -> promote boolean. Throws on anything unrecognised. Pure. */
export function parseCspMode(text) {
  let mode;
  try {
    mode = JSON.parse(text).mode;
  } catch {
    throw new Error('scripts/csp-mode.json is not valid JSON');
  }
  if (!CSP_MODES.includes(mode)) {
    throw new Error(`scripts/csp-mode.json mode must be one of ${CSP_MODES.join('/')}, got ${JSON.stringify(mode)}`);
  }
  return mode === 'promoted';
}

/**
 * Env + marker -> promote boolean. Env unset/'' defers to the marker;
 * '0'/'1' must agree with it; anything else is an error. Pure.
 */
export function resolveCspPromote(env, markerPromote) {
  const v = env?.CSP_PROMOTE;
  if (v === undefined || v === '') return markerPromote;
  if (v !== '0' && v !== '1') throw new Error(`CSP_PROMOTE must be 0 or 1, got ${JSON.stringify(v)}`);
  const envPromote = v === '1';
  if (envPromote !== markerPromote) {
    throw new Error(
      `CSP_PROMOTE=${v} disagrees with scripts/csp-mode.json (mode: ${markerPromote ? 'promoted' : 'report-only'}). ` +
        'Promotion is durable only via the marker: edit scripts/csp-mode.json in a commit, or unset CSP_PROMOTE.',
    );
  }
  return markerPromote;
}

/** The committed marker beside this module. */
export function readCspMarkerPromote() {
  return parseCspMode(readFileSync(join(dirname(fileURLToPath(import.meta.url)), 'csp-mode.json'), 'utf8'));
}

/** Marker + process env, resolved. Throws on disagreement. */
export function cspPromote() {
  return resolveCspPromote(process.env, readCspMarkerPromote());
}

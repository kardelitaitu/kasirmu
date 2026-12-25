/**
 * mermaid-host.ts — does this build host have a browser to render diagrams?
 *
 * `astro.config.mjs` includes rehype-mermaid (and the class plugin it needs) only
 * when the answer is yes. rehype-mermaid renders ```mermaid fences to SVG by
 * launching Playwright's Chromium at build time; a host without one gets the
 * highlighted source instead of a failed build.
 *
 * That distinction is not academic. `.github/workflows/dev-ci.yml:246` and
 * `website.yml:134` install the browser with `npx playwright install --with-deps
 * chromium`, so both render diagrams. The Cloudflare Workers builder has no
 * browser and no root to install one, and its build failed on
 * `browserType.launch: Executable doesn't exist … chrome-headless-shell` for
 * every head from eda0ea931 onward.
 */

import { execFileSync } from 'node:child_process';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..', '..');

/**
 * Does a `playwright` module resolve from the site's node_modules?
 *
 * @param cwd Directory whose node_modules should be searched.
 */
export function playwrightResolves(cwd: string = ROOT): boolean {
  try {
    createRequire(path.join(cwd, 'package.json')).resolve('playwright');
    return true;
  } catch {
    return false;
  }
}

/**
 * Is Playwright's Chromium on this machine?
 *
 * `playwright install --dry-run chromium` exits 0 only when the build matching
 * the installed Playwright is present — the same thing the renderer's launch
 * fails on. Any error answers "no", which is the direction that keeps a build
 * alive.
 *
 * @param cwd Directory to run the probe from.
 */
export function chromiumIsInstalled(cwd: string = ROOT): boolean {
  try {
    execFileSync('npx', ['playwright', 'install', '--dry-run', 'chromium'], {
      cwd,
      stdio: 'ignore',
      timeout: 20_000,
    });
    return true;
  } catch {
    return false;
  }
}

/**
 * Should this build render diagrams to SVG?
 *
 * `KASIRMU_MERMAID_OFFLINE=1` says no (the tests and any headless host use it),
 * `=0` says yes; otherwise the host is probed.
 */
export function shouldRenderDiagrams(): boolean {
  const forced = process.env.KASIRMU_MERMAID_OFFLINE;
  if (forced === '1') return false;
  if (forced === '0') return true;
  return playwrightResolves() && chromiumIsInstalled();
}

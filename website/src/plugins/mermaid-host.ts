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
 * Asked of Playwright itself rather than guessed: `chromium.executablePath()` is
 * the exact binary `launch()` opens, and `existsSync` on it is a yes/no without
 * starting a browser. (`playwright install --dry-run` is useless here — it exits
 * 0 whether or not the browser is installed, which is how the first version of
 * this file reported a browser on the Cloudflare builder and changed nothing.)
 *
 * Any error answers "no", the direction that keeps a build alive.
 *
 * @param cwd Directory whose node_modules holds Playwright.
 */
export function chromiumIsInstalled(cwd: string = ROOT): boolean {
  try {
    execFileSync(
      process.execPath,
      [
        '-e',
        "const {chromium}=require('playwright');const fs=require('fs');process.exit(fs.existsSync(chromium.executablePath())?0:1)",
      ],
      { cwd, stdio: 'ignore', timeout: 30_000 },
    );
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

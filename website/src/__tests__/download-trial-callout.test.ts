// @vitest-environment jsdom
import { describe, it, expect, beforeEach } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * Tests for the Download page segmented-trial callout script.
 *
 * The download page has a bundled script that reads `?v=` from the URL
 * and conditionally shows a trial callout:
 *   - Pro trial for `kafe`/`restoran`/`restaurant`/`cafe`
 *   - Enterprise trial for `enterprise_referral`
 *
 * If this logic breaks, the wrong trial offer appears — or no offer at all —
 * for users coming from vertical landing pages. This is conversion-critical.
 */

const DOWNLOAD_SRC = readFileSync(
  join(import.meta.dirname, '..', 'pages', '[locale]', 'download.astro'),
  'utf-8',
);

// Extract the inline script from the page source
function extractScript(): string {
  // Match the first bundled <script> block (the trial callout stays
  // externalised for CSP promotion; the platform detection below is the
  // page's one counted pre-paint inline body)
  const scriptMatch = DOWNLOAD_SRC.match(/<script>([\s\S]*?)<\/script>/);
  if (!scriptMatch) throw new Error('Could not extract bundled script from download.astro');
  return scriptMatch[1].trim();
}

function setupTrialCallout(): HTMLElement {
  const el = document.createElement('p');
  el.id = 'trial-callout';
  el.dataset.pro = 'Pro trial text';
  el.dataset.enterprise = 'Enterprise trial text';
  el.classList.add('hidden');
  document.body.appendChild(el);
  return el;
}

function setUrlSearch(search: string): void {
  // jsdom doesn't update window.location.search directly, so we mock it
  Object.defineProperty(window, 'location', {
    value: new URL(`https://example.com/download${search}`, 'https://example.com'),
    writable: true,
  });
}

// ─── Source structure tests ──────────────────────────────────────────

describe('Download page trial callout source', () => {
  it('has the trial-callout element with data-pro and data-enterprise', () => {
    expect(DOWNLOAD_SRC).toContain('id="trial-callout"');
    expect(DOWNLOAD_SRC).toContain('data-pro=');
    expect(DOWNLOAD_SRC).toContain('data-enterprise=');
  });

  it('has the bundled script that reads URL params', () => {
    expect(DOWNLOAD_SRC).toContain('new URLSearchParams(window.location.search)');
  });

  it('maps kafe/restoran/restaurant/cafe to Pro trial', () => {
    expect(DOWNLOAD_SRC).toContain("'kafe'");
    expect(DOWNLOAD_SRC).toContain("'restoran'");
    expect(DOWNLOAD_SRC).toContain("'restaurant'");
    expect(DOWNLOAD_SRC).toContain("'cafe'");
  });

  it('maps enterprise_referral to Enterprise trial', () => {
    expect(DOWNLOAD_SRC).toContain("'enterprise_referral'");
  });

  it('starts hidden and removes hidden class when triggered', () => {
    expect(DOWNLOAD_SRC).toContain('class="mx-auto mt-6 hidden');
    expect(DOWNLOAD_SRC).toContain("classList.remove('hidden')");
  });
});

// ─── Script behavior tests ───────────────────────────────────────────

describe('Trial callout script behavior', () => {
  const SCRIPT = extractScript();

  beforeEach(() => {
    document.body.innerHTML = '';
  });

  it('does nothing when no trial-callout element exists', () => {
    expect(() => eval(SCRIPT)).not.toThrow();
  });

  it('stays hidden when no ?v= param is present', () => {
    setUrlSearch('');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('');
    expect(el.classList.contains('hidden')).toBe(true);
  });

  it('stays hidden for unrecognized vertical', () => {
    setUrlSearch('?v=grocery');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('');
    expect(el.classList.contains('hidden')).toBe(true);
  });

  it('shows Pro trial text for ?v=kafe', () => {
    setUrlSearch('?v=kafe');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('shows Pro trial text for ?v=restoran', () => {
    setUrlSearch('?v=restoran');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('shows Pro trial text for ?v=restaurant', () => {
    setUrlSearch('?v=restaurant');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('shows Pro trial text for ?v=cafe', () => {
    setUrlSearch('?v=cafe');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('shows Enterprise trial text for ?v=enterprise_referral', () => {
    setUrlSearch('?v=enterprise_referral');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Enterprise trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('is case-insensitive for vertical param', () => {
    setUrlSearch('?v=Kafe');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('trims whitespace from vertical param', () => {
    setUrlSearch('?v=%20kafe%20');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });

  it('ignores other URL params alongside v', () => {
    setUrlSearch('?v=kafe&ref=homepage');
    const el = setupTrialCallout();
    eval(SCRIPT);
    expect(el.textContent).toBe('Pro trial text');
    expect(el.classList.contains('hidden')).toBe(false);
  });
});

// ─── i18n key tests ──────────────────────────────────────────────────

describe('Download trial i18n keys', () => {
  const enJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'en.json'), 'utf-8'),
  );
  const idJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'id.json'), 'utf-8'),
  );

  it('en has trialCallout key', () => {
    expect(enJson.download?.trialCallout).toBeTruthy();
  });

  it('en has trialCalloutEnterprise key', () => {
    expect(enJson.download?.trialCalloutEnterprise).toBeTruthy();
  });

  it('id has trialCallout key', () => {
    expect(idJson.download?.trialCallout).toBeTruthy();
  });

  it('id has trialCalloutEnterprise key', () => {
    expect(idJson.download?.trialCalloutEnterprise).toBeTruthy();
  });

  it('en and id trialCallout texts differ (translated)', () => {
    expect(enJson.download.trialCallout).not.toBe(idJson.download.trialCallout);
  });

  it('en and id trialCalloutEnterprise texts differ (translated)', () => {
    expect(enJson.download.trialCalloutEnterprise).not.toBe(idJson.download.trialCalloutEnterprise);
  });
});

describe('Download version single source', () => {
  const enJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'en.json'), 'utf-8'),
  );
  const idJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'id.json'), 'utf-8'),
  );
  const pkg = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', '..', 'package.json'), 'utf-8'),
  );

  it('download.astro imports the published version from lib/release', () => {
    // package.json tracks the in-development version; the download page
    // must name and link the latest published release instead.
    expect(DOWNLOAD_SRC).toContain("from '../../lib/release'");
    expect(DOWNLOAD_SRC).toContain('PUBLISHED_VERSION');
    expect(DOWNLOAD_SRC).not.toContain('pkg.version');
  });

  it('dictionaries carry a {version} placeholder, not the literal', () => {
    expect(enJson.download.subtitle).toContain('{version}');
    expect(idJson.download.subtitle).toContain('{version}');
    expect(JSON.stringify(enJson)).not.toContain(pkg.version);
    expect(JSON.stringify(idJson)).not.toContain(pkg.version);
    expect(enJson.download.versionValue).toBeUndefined();
    expect(idJson.download.versionValue).toBeUndefined();
  });
});

// ─── Platform detection + release links ──────────────────────────────

describe('Download platform detection', () => {
  const PLATFORM_SCRIPT = (() => {
    const scripts = [...DOWNLOAD_SRC.matchAll(/<script(?: is:inline)?>([\s\S]*?)<\/script>/g)];
    const found = scripts.map((m) => m[1]).find((b) => b.includes('data-detected-platform'));
    if (!found) throw new Error('platform detection script not found');
    // Plain JS: is:inline bodies ship unprocessed, so no TS cast may hide here.
    expect(found).not.toContain(' as ');
    return found.trim();
  })();

  function setupGrid(): void {
    document.body.innerHTML =
      '<div id="platform-grid">' +
      ['macos', 'windows', 'linux', 'android']
        .map((p) => `<div data-platform="${p}"><a href="#">x</a></div>`)
        .join('') +
      '</div>';
  }
  function setNav(props: Record<string, unknown>): void {
    for (const [k, v] of Object.entries(props)) {
      Object.defineProperty(navigator, k, { value: v, configurable: true });
    }
  }

  beforeEach(() => { setupGrid(); setNav({ userAgentData: undefined, platform: '', userAgent: '' }); });

  it('SSR source order is macos, windows, linux, android with no iOS card', () => {
    const order = [...DOWNLOAD_SRC.matchAll(/platform: '(\w+)'/g)].map((m) => m[1]);
    expect(order).toEqual(['macos', 'windows', 'linux', 'android']);
    expect(DOWNLOAD_SRC).not.toMatch(/\bios\b/i);
  });

  it('detection is pre-paint inline directly after the grid, before the unsigned note', () => {
    // CLS pin (e2e/cls.spec.ts download): a deferred/bundled detection
    // paints SSR order first, then the prepend shifts the detected card
    // (0.0408 at 1280px / 0.1077 at 390px after the macOS flip). The
    // parser-blocking inline script must stay between grid and note.
    const grid = DOWNLOAD_SRC.indexOf('id="platform-grid"');
    const script = DOWNLOAD_SRC.indexOf('<script is:inline>');
    const note = DOWNLOAD_SRC.indexOf('download.macosUnsigned');
    expect(grid).toBeGreaterThan(-1);
    expect(script).toBeGreaterThan(grid);
    expect(note).toBeGreaterThan(script);
    expect(DOWNLOAD_SRC.slice(script, note)).toContain('data-detected-platform');
  });

  it('Windows UA emphasises the Windows card first', () => {
    setNav({ userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)', platform: 'Win32' });
    eval(PLATFORM_SCRIPT);
    const card = document.querySelector('[data-platform="windows"]')!;
    expect(card.getAttribute('data-detected-platform')).toBe('true');
    expect(card.parentElement?.firstElementChild).toBe(card);
    expect(document.querySelectorAll('[data-detected-platform]')).toHaveLength(1);
  });

  it('userAgentData platform wins for macOS', () => {
    setNav({ userAgentData: { platform: 'macOS' }, userAgent: 'Mozilla/5.0 (Macintosh; Intel Mac OS X)' });
    eval(PLATFORM_SCRIPT);
    expect(document.querySelector('[data-platform="macos"]')!.getAttribute('data-detected-platform')).toBe('true');
  });

  it('Android UA (also containing Linux) detects android, not linux', () => {
    setNav({ userAgent: 'Mozilla/5.0 (Linux; Android 14; Pixel 8)', platform: 'Linux armv8l' });
    eval(PLATFORM_SCRIPT);
    expect(document.querySelector('[data-platform="android"]')!.getAttribute('data-detected-platform')).toBe('true');
    expect(document.querySelector('[data-platform="linux"]')!.getAttribute('data-detected-platform')).toBeNull();
  });

  it('desktop Linux detects linux; unknown UA emphasises nothing', () => {
    setNav({ userAgent: 'Mozilla/5.0 (X11; Linux x86_64)', platform: 'Linux x86_64' });
    eval(PLATFORM_SCRIPT);
    expect(document.querySelector('[data-platform="linux"]')!.getAttribute('data-detected-platform')).toBe('true');
    setupGrid();
    setNav({ userAgent: 'SomeBot/1.0', platform: '' });
    eval(PLATFORM_SCRIPT);
    expect(document.querySelectorAll('[data-detected-platform]')).toHaveLength(0);
  });

  it('iPhone/iPad UA emphasises nothing (no card exists for it)', () => {
    // Apple mobile UAs contain "like Mac OS X", so a bare /mac/ match
    // steers phone/tablet visitors to the arm64 dmg they cannot run.
    for (const userAgent of [
      'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15',
      'Mozilla/5.0 (iPad; CPU OS 17_5 like Mac OS X) AppleWebKit/605.1.15',
    ]) {
      setupGrid();
      setNav({ userAgent, platform: 'iPhone' });
      eval(PLATFORM_SCRIPT);
      expect(document.querySelectorAll('[data-detected-platform]')).toHaveLength(0);
    }
  });

  it('macOS card links the direct arm64 asset; checksum is its .sha256 sibling', () => {
    // The published release carries only kasir.mu_<version>_aarch64.dmg
    // plus the matching .dmg.sha256 — no Windows/Android/Linux download
    // exists. Targets come from lib/release.ts (latest published), never
    // the in-development package.json version, whose assets do not exist
    // until the release is cut.
    expect(DOWNLOAD_SRC).toContain("from '../../lib/release'");
    expect(DOWNLOAD_SRC).toContain('const macosDownloadUrl = MACOS_DOWNLOAD_URL;');
    expect(DOWNLOAD_SRC).toContain('const checksumUrl = MACOS_CHECKSUM_URL;');
    expect(DOWNLOAD_SRC).toContain('const releaseUrl = RELEASE_URL;');
    expect(DOWNLOAD_SRC).toContain('href={macosDownloadUrl}');
    expect(DOWNLOAD_SRC).toContain('href={checksumUrl}');
    expect(DOWNLOAD_SRC).not.toContain('pkg.version');
    expect(DOWNLOAD_SRC).not.toContain('SHA256SUMS');
    expect(DOWNLOAD_SRC).not.toMatch(/[0-9a-f]{64}/);
  });

  it('funnel clicks + pilot feedback path are wired', () => {
    expect(DOWNLOAD_SRC).toContain('data-funnel="download_click"');
    expect(DOWNLOAD_SRC).toContain('data-funnel="notify_click"');
    expect(DOWNLOAD_SRC).toContain('recordPricingEvent');
    expect(DOWNLOAD_SRC).toContain('contact/?platform=macos&intent=pilot');
    expect(DOWNLOAD_SRC).toContain('download.pilotFeedbackCta');
  });

  it('only macOS is ready; Windows/Android/Linux stay notify-only', () => {
    const ready = [...DOWNLOAD_SRC.matchAll(/platform: '(\w+)', ready: (true|false)/g)].map(
      (m) => [m[1], m[2]],
    );
    expect(ready).toEqual([
      ['macos', 'true'],
      ['windows', 'false'],
      ['linux', 'false'],
      ['android', 'false'],
    ]);
    expect(DOWNLOAD_SRC).toContain("label: 'macOS 12+ (Apple Silicon)'");
  });
});

describe('Download unsigned-build copy honesty', () => {
  const enJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'en.json'), 'utf-8'),
  );
  const idJson = JSON.parse(
    readFileSync(join(import.meta.dirname, '..', 'i18n', 'id.json'), 'utf-8'),
  );

  it('Gatekeeper note names the macOS 15+ Open Anyway route, both locales', () => {
    // Control-click Open was removed as a bypass in macOS 15; the note
    // must carry the System Settings route the install docs already give.
    for (const d of [enJson, idJson]) {
      expect(d.download.macosUnsigned).toContain('Open Anyway');
      expect(d.download.macosUnsigned).toContain('Privacy & Security');
      expect(d.download.steps[0].body).toContain('Open Anyway');
      expect(d.landing.gratis.how[0]).toContain('Open Anyway');
    }
  });

  it('download meta names every coming-soon platform and the unsigned pilot', () => {
    expect(enJson.pageDesc.download).toContain('Linux');
    expect(enJson.pageDesc.download).toMatch(/unsigned/i);
    expect(enJson.pageDesc.download).not.toMatch(/easy to install/i);
    expect(idJson.pageDesc.download).toContain('Linux');
    expect(idJson.pageDesc.download).toMatch(/belum ditandatangani/i);
    expect(idJson.pageDesc.download).not.toMatch(/mudah dipasang/i);
  });

  it('Android FAQ does not claim the unshipped app already runs', () => {
    expect(enJson.landing.android.faq[1].a).toMatch(/coming soon/i);
    expect(enJson.landing.android.faq[3].a).toMatch(/when it ships|coming soon/i);
    expect(idJson.landing.android.faq[1].a).toMatch(/segera hadir/i);
    expect(idJson.landing.android.faq[3].a).toMatch(/saat rilis|segera hadir/i);
  });
});

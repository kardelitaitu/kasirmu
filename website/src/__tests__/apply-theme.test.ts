// @vitest-environment jsdom
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

/**
 * Tests for the applyTheme inline script.
 *
 * The script reads localStorage.kasirmu_theme and applies it to
 * document.documentElement.dataset.theme before first paint.
 * It also re-applies on astro:after-swap for SPA navigation.
 *
 * A stored choice wins; with none stored, the default follows
 * prefers-color-scheme (dark system -> dark, otherwise light).
 *
 * Migration: reads legacy `oz_theme` key, copies to `kasirmu_theme`,
 * and removes the legacy key on first run.
 *
 * Lives in components/SiteHead.astro (the shared head) since the
 * single-ownership refactor; it used to be inline in Base.astro.
 */

const LAYOUT_SRC = readFileSync(
  join(__dirname, '../components/SiteHead.astro'),
  'utf-8'
);

function extractApplyThemeScript(): string {
  const match = LAYOUT_SRC.match(
    /<script is:inline>\s*\(\(\)\s*=>\s*\{([\s\S]*?)\}\)\(\);\s*<\/script>/
  );
  if (!match) throw new Error('Could not extract applyTheme script from SiteHead.astro');
  return match[1].trim();
}

// The test file and an injected <script> do NOT share a localStorage.
// jsdom gives the script its own realm: measured 2026-12-08, inside the script
// realm `document.defaultView !== window`, and a value seeded from the test
// realm reads back as null there -- which is why the storage-seeded tests below
// used to pass VACUOUSLY (an empty store and the script's own 'light' fallback
// agreed) while the two that seeded 'dark' failed outright. The seed therefore
// goes in as script text, and the script realm's resulting storage is mirrored
// onto a data attribute on the SHARED document so the post-assertions read the
// same store the script actually used.
const SCRIPT_STORAGE_ATTR = 'data-script-storage';

function injectScript(body: string, seed: Record<string, string> = {}, prelude = ''): void {
  const seedLines = Object.entries(seed)
    .map(([k, v]) => `localStorage.setItem(${JSON.stringify(k)}, ${JSON.stringify(v)});`)
    .join('\n');
  const script = document.createElement('script');
  // PLAIN JAVASCRIPT HERE -- this text is executed by jsdom, not compiled by
  // tsc: the TypeScript annotations an earlier draft carried (`const snap:
  // Record<...>`, `key(i)!`) were syntax errors in the injected realm.
  script.textContent = `(() => {
    ${seedLines}
    ${prelude}
    ${body}
    var snap = {};
    for (var i = 0; i < localStorage.length; i++) {
      var k = localStorage.key(i);
      snap[k] = localStorage.getItem(k);
    }
    document.documentElement.setAttribute(${JSON.stringify(SCRIPT_STORAGE_ATTR)}, JSON.stringify(snap));
  })();`;
  document.body.appendChild(script);
}

function scriptStorage(): Record<string, string | null> {
  const raw = document.documentElement.getAttribute(SCRIPT_STORAGE_ATTR);
  return raw ? (JSON.parse(raw) as Record<string, string | null>) : {};
}

// The script realm's store SURVIVES a test (it lives on the jsdom window), so a
// test-realm `localStorage.clear()` in beforeEach does not empty it: the
// migration test was reading the previous test's `kasirmu_theme`. Clear it in the
// realm the script will use.
function clearScriptStorage(): void {
  const script = document.createElement('script');
  script.textContent = '(() => { localStorage.clear(); })();';
  document.body.appendChild(script);
}

describe('Base.astro applyTheme', () => {
  describe('source structure', () => {
    it('has applyTheme function', () => {
      expect(LAYOUT_SRC).toContain('applyTheme');
    });

    it('reads localStorage.kasirmu_theme', () => {
      expect(LAYOUT_SRC).toContain("localStorage.getItem('kasirmu_theme')");
    });

    it('sets document.documentElement.dataset.theme', () => {
      expect(LAYOUT_SRC).toContain('document.documentElement.dataset.theme');
    });

    it('falls back to prefers-color-scheme when nothing is stored', () => {
      expect(LAYOUT_SRC).toContain("matchMedia('(prefers-color-scheme: dark)')");
    });

    it('calls applyTheme immediately', () => {
      expect(LAYOUT_SRC).toContain('applyTheme();');
    });

    it('registers astro:after-swap listener', () => {
      expect(LAYOUT_SRC).toContain("astro:after-swap");
    });
  });

  describe('theme application behavior', () => {
    beforeEach(() => {
      document.documentElement.removeAttribute('data-theme');
      document.documentElement.removeAttribute(SCRIPT_STORAGE_ATTR);
      localStorage.clear();
      clearScriptStorage();
      document.body.innerHTML = '';
    });

    it('applies dark theme when localStorage has "dark"', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'dark' });
      expect(document.documentElement.dataset.theme).toBe('dark');
      expect(scriptStorage()['kasirmu_theme']).toBe('dark');
    });

    it('applies light theme when localStorage has "light"', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'light' });
      expect(document.documentElement.dataset.theme).toBe('light');
      expect(scriptStorage()['kasirmu_theme']).toBe('light');
    });

    it('defaults to light when localStorage is empty', () => {
      const script = extractApplyThemeScript();
      injectScript(script);
      expect(document.documentElement.dataset.theme).toBe('light');
    });

    it('defaults to light when localStorage has unknown value', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'blue' });
      expect(document.documentElement.dataset.theme).toBe('light');
    });

    it('defaults to dark when nothing is stored and the system prefers dark', () => {
      const script = extractApplyThemeScript();
      injectScript(script, {}, "window.matchMedia = (q) => ({ matches: q.includes('dark'), media: q });");
      expect(document.documentElement.dataset.theme).toBe('dark');
    });

    it('stored light wins over a dark system preference', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'light' }, "window.matchMedia = (q) => ({ matches: q.includes('dark'), media: q });");
      expect(document.documentElement.dataset.theme).toBe('light');
    });

    it('stored dark wins over a light system preference', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'dark' }, "window.matchMedia = () => ({ matches: false, media: '' });");
      expect(document.documentElement.dataset.theme).toBe('dark');
    });

    it('kasirmu_theme wins over a stale legacy oz_theme', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'light', oz_theme: 'dark' });
      expect(document.documentElement.dataset.theme).toBe('light');
      expect(scriptStorage()['kasirmu_theme']).toBe('light');
      expect(scriptStorage()['oz_theme'] ?? null).toBeNull();
    });

    it('overwrites existing theme on page load', () => {
      document.documentElement.dataset.theme = 'dark';
      const script = extractApplyThemeScript();
      injectScript(script, { kasirmu_theme: 'light' });
      expect(document.documentElement.dataset.theme).toBe('light');
    });

    it('migrates legacy oz_theme key to kasirmu_theme', () => {
      const script = extractApplyThemeScript();
      injectScript(script, { oz_theme: 'dark' });
      expect(document.documentElement.dataset.theme).toBe('dark');
      expect(scriptStorage()['kasirmu_theme']).toBe('dark');
      expect(scriptStorage()['oz_theme'] ?? null).toBeNull();
    });
  });
});

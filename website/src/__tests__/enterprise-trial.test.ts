import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

// Audit round 4 pins: the enterprise-trial island rendered raw server
// error text (data.error) and raw parse failures on both locales, waited
// unbounded on the licence origin, and trusted data.license_key blindly.
const astro = readFileSync(
  join(import.meta.dirname, '..', 'pages', '[locale]', 'enterprise-trial.astro'),
  'utf8',
);
const contact = readFileSync(
  join(import.meta.dirname, '..', 'components', 'ContactForm.tsx'),
  'utf8',
);

describe('enterprise trial failure handling', () => {
  it('never renders raw server or exception text', () => {
    expect(astro).not.toContain('data.error');
    expect(astro).not.toContain('err.message');
    expect(astro).toContain('errorEl.textContent = requestFailed');
  });
  it('bounds the request and validates the key shape', () => {
    expect(astro).toContain('AbortController');
    expect(astro).toContain("typeof licenseKey !== 'string'");
    expect(astro).toContain('.catch(() => null)');
  });
  it('posts same-origin through the Worker, never direct to licence', () => {
    expect(astro).toContain("fetch('/__oz/enterprise-trial'");
    expect(astro).toContain("'X-Oz-Bff': '1'");
    expect(astro).not.toContain('license.kasir.mu');
    expect(astro).not.toContain('apiBase');
  });
  it('moves focus to the success heading and uses theme tokens', () => {
    expect(astro).toContain("getElementById('success-title')?.focus()");
    expect(astro).not.toMatch(/bg-green-|text-green-|bg-gray-|bg-white/);
  });
});

describe('contact form fetch bound', () => {
  it('posts through timedFetch, not a bare fetch', () => {
    expect(contact).toContain('timedFetch(endpoint');
    expect(contact).not.toContain('await fetch(endpoint');
  });
});

// @vitest-environment jsdom
import { describe, it, expect, beforeEach } from 'vitest';
import { act } from 'react';
import { toggleSearch, type SearchPayload } from '../search-mount';
import { SEARCH_LABELS } from '../SearchModal';
import { labelMap } from '../../i18n';
import type { SearchDoc } from '../../lib/search-index';

(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

// The real corpus coverage lives in lib/__tests__/search-index.test.ts; these
// tests only need the payload present.
const DOCS: SearchDoc[] = [
  { slug: 'cloud-sync', title: 'Cloud Sync', description: 'Sync across stores.' },
  { slug: 'settings', title: 'Settings & Data', description: 'Branding and receipts.' },
];

const payload = (locale = 'en'): SearchPayload => ({
  locale,
  labels: labelMap(locale, SEARCH_LABELS),
  docs: DOCS,
});

const dialog = () => document.body.querySelector('[role="dialog"]');
// SearchModal portals only after its mounted effect runs.
const settle = () => act(async () => { await new Promise((r) => setTimeout(r, 10)); });

describe('search-mount (lazy React root behind the vanilla trigger)', () => {
  beforeEach(async () => {
    // Close whatever a previous test left open; the mount is a singleton.
    await act(async () => toggleSearch(payload(), 'open'));
    await act(async () => toggleSearch(payload(), 'toggle'));
    expect(dialog()).toBeNull();
  });

  it('opens the modal on open intent, with the payload docs searchable', async () => {
    await act(async () => toggleSearch(payload('en'), 'open'));
    await settle();
    expect(dialog()).not.toBeNull();
    const input = dialog()!.querySelector('input')!;
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')!.set!;
      setter.call(input, 'cloud sync');
      input.dispatchEvent(new Event('input', { bubbles: true }));
    });
    expect(document.body.textContent).toContain('Cloud Sync');
  });

  it('toggles closed on a second toggle intent (Cmd/Ctrl-K)', async () => {
    await act(async () => toggleSearch(payload('en'), 'toggle'));
    await settle();
    expect(dialog()).not.toBeNull();
    await act(async () => toggleSearch(payload('en'), 'toggle'));
    expect(dialog()).toBeNull();
  });

  it('recreates its root after an SPA swap orphaned the container', async () => {
    await act(async () => toggleSearch(payload('en'), 'open'));
    await settle();
    expect(dialog()).not.toBeNull();
    // ClientRouter replaces body children on swap.
    document.body.innerHTML = '';
    await act(async () => toggleSearch(payload('id'), 'open'));
    await settle();
    expect(dialog()).not.toBeNull();
    expect(document.body.querySelector('[data-search-mount]')).not.toBeNull();
  });
});

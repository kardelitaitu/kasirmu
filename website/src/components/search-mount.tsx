import React from 'react';
import { createRoot, type Root } from 'react-dom/client';
import SearchModal from './SearchModal';
import type { Labels } from '../i18n/labels';
import type { SearchDoc } from '../lib/search-index';

/**
 * Lazy mount for the quick-search modal — the module the header's tiny
 * delegated script dynamic-imports on first intent (trigger click or
 * Cmd/Ctrl-K), so React + the modal only download for visitors who
 * actually search. Before this, SearchTrigger was a `client:visible`
 * island: every docs page paid ~75 KB JS gzip (React runtime + trigger
 * chunk) for a button most visitors never press.
 *
 * The payload (locale, labels, docs) is read by the header script from
 * the JSON block in the current document at intent time and handed in
 * here, so an SPA swap to another locale/docs page searches that page's
 * payload, not the one the session started with.
 */
export interface SearchPayload {
  locale: string;
  labels: Labels;
  docs: SearchDoc[];
}

let root: Root | null = null;
let container: HTMLDivElement | null = null;
let payload: SearchPayload | null = null;
let isOpen = false;
let swapListenerBound = false;

function render() {
  if (!root || !payload) return;
  root.render(
    <SearchModal
      isOpen={isOpen}
      onClose={() => setOpen(false)}
      locale={payload.locale}
      labels={payload.labels}
      docs={payload.docs}
    />,
  );
}

function setOpen(next: boolean) {
  isOpen = next;
  render();
}

function ensureRoot() {
  // ClientRouter swaps replace <body> children, which orphans the mount
  // container (and the modal portal inside it). Recreate rather than
  // render into a detached tree the visitor cannot see.
  if (container?.isConnected && root) return;
  // Do not unmount the orphaned root: React tries to remove portal
  // nodes the swap already detached and throws NotFoundError. Dropping
  // the reference lets it be collected with its detached tree.
  root = null;
  container = document.createElement('div');
  container.dataset.searchMount = '';
  document.body.appendChild(container);
  root = createRoot(container);
  if (!swapListenerBound) {
    swapListenerBound = true;
    // Navigating away (e.g. clicking a result) closes the modal; the
    // next intent reopens it against the new page's payload.
    document.addEventListener('astro:before-swap', () => {
      isOpen = false;
    });
  }
}

/**
 * Open (trigger click) or toggle (Cmd/Ctrl-K) the modal against the
 * payload from the current document.
 */
export function toggleSearch(nextPayload: SearchPayload, mode: 'open' | 'toggle') {
  payload = nextPayload;
  ensureRoot();
  setOpen(mode === 'open' ? true : !isOpen);
}

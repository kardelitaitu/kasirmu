/**
 * Offline reading for docs/guides (public/sw.js): registered only from
 * docs/guide pages (ServiceWorkerRegister.astro), deferred to idle so it
 * never competes with first paint. Scope "/" covers docs<->guide
 * navigation; the worker itself refuses to cache auth/account/pricing/API.
 *
 * External bundled script (was a ~55-line inline block duplicated in four
 * templates): locale strings arrive as data attributes on the component's
 * marker element, re-read on astro:page-load so a ClientRouter swap to the
 * other locale prompts in that page's language.
 */
interface UpdateStrings {
  available: string;
  reload: string;
  dismiss: string;
}

let strings: UpdateStrings = { available: '', reload: '', dismiss: '' };
let registrationStarted = false;

function readStrings(): boolean {
  const marker = document.querySelector<HTMLElement>('[data-sw-register]');
  if (!marker) return false;
  strings = {
    available: marker.dataset.updateAvailable ?? '',
    reload: marker.dataset.updateReload ?? '',
    dismiss: marker.dataset.updateDismiss ?? '',
  };
  return true;
}

// Update prompt: a new worker version activating under an open docs page
// offers a reload — never auto-reloads, dismissible, no animation
// (reduced-motion safe by construction). Only prompts when an existing
// controller is being replaced, not on first install (callers check).
function showUpdatePrompt(): void {
  if (document.getElementById('sw-update-prompt')) return;
  const bar = document.createElement('div');
  bar.id = 'sw-update-prompt';
  bar.setAttribute('role', 'status');
  bar.style.cssText =
    'position:fixed;left:1rem;right:1rem;bottom:1rem;z-index:60;display:flex;gap:.75rem;align-items:center;justify-content:center;flex-wrap:wrap;background:#111827;color:#f9fafb;border-radius:.75rem;padding:.5rem 1rem;box-shadow:0 8px 24px rgba(0,0,0,.35);font-size:.875rem';
  const text = document.createElement('span');
  text.textContent = strings.available;
  const reload = document.createElement('button');
  reload.type = 'button';
  reload.textContent = strings.reload;
  reload.style.cssText =
    'min-height:44px;padding:0 1rem;border-radius:.5rem;background:#1170ec;color:#fff;font-weight:600;border:0;cursor:pointer';
  reload.addEventListener('click', () => window.location.reload());
  const dismiss = document.createElement('button');
  dismiss.type = 'button';
  dismiss.textContent = strings.dismiss;
  dismiss.style.cssText =
    'min-height:44px;padding:0 1rem;border-radius:.5rem;background:transparent;color:#f9fafb;border:1px solid rgba(249,250,251,.4);cursor:pointer';
  dismiss.addEventListener('click', () => bar.remove());
  bar.append(text, reload, dismiss);
  document.body.append(bar);
}

function watchForUpdate(registration: ServiceWorkerRegistration): void {
  if (registration.waiting && navigator.serviceWorker.controller) showUpdatePrompt();
  registration.addEventListener('updatefound', () => {
    const installing = registration.installing;
    if (!installing) return;
    installing.addEventListener('statechange', () => {
      if (installing.state === 'installed' && navigator.serviceWorker.controller) {
        showUpdatePrompt();
      }
    });
  });
}

function register(): void {
  if (registrationStarted) return;
  registrationStarted = true;
  navigator.serviceWorker
    .register('/sw.js')
    .then(watchForUpdate)
    .catch(() => {});
}

function init(): void {
  if (!('serviceWorker' in navigator)) return;
  if (!readStrings()) return;
  if (registrationStarted) return;
  if (typeof window.requestIdleCallback === 'function') {
    window.requestIdleCallback(register);
  } else if (document.readyState === 'complete') {
    register();
  } else {
    window.addEventListener('load', register, { once: true });
  }
}

init();
document.addEventListener('astro:page-load', init);

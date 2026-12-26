// ── Browser opening (ADR #38) ──────────────────────────────────────
//
// `openProductImagesScoped` asks the backend to open the OS default
// browser in a new tab at a Google Images search for the product's
// name (+ brand). The query is built server-side; the frontend only
// passes the SKU.

// Specta (2026-12-26): the two product-image doors are generated
// from Rust — the scoped door exists only on desktop
// (generated/desktop.ts), the unscoped door only on tablet
// (generated/tablet.ts). Generated calls route through loggedInvoke;
// the fallback logic below is unchanged.
import { isTauriWebview } from '@/api/tauri';
import { commands as desktopCommands } from './generated/desktop';
import { commands as tabletCommands } from './generated/tablet';

/**
 * Origin of the marketing site, for links that leave the app (pricing,
 * addon checkout). The app's own WebView origin is `https://tauri.localhost`
 * under `useHttpsScheme`, so an in-app relative path such as `/pricing/`
 * resolves to a 404 rather than to the website — external links must be
 * absolute.
 */
export const WEBSITE_ORIGIN = 'https://ozpos.my.id';

/**
 * The web dashboard, where a merchant signs in and activates the licence this
 * terminal is missing.
 *
 * NOT the licence server: `license.kasir.mu` is the JSON API behind the web
 * pages, so a browser sent there lands on an API error rather than on anything
 * offering "activate". The marketing site's per-locale account portal is the
 * surface that does this — it shows the account's licence key and links the
 * activation guide (`AccountQuickActions` → `/{locale}/docs/activation`).
 *
 * It targets `/login` rather than `/account` on purpose. A browser that has
 * never signed in only reaches the account page's "you are not signed in"
 * placeholder, which costs a second click; `AuthForm` honours `?next=` (same-origin
 * paths only, `lib/safe-next.ts`), so signing in lands back on the account page
 * that carries the key.
 *
 * Locale-prefixed because the site is served path-prefixed only (`/en/…`,
 * `/id/…`) — the bare origin 404s. An unknown or absent locale falls back so
 * this can never build `/undefined/login`.
 */
export function dashboardActivationUrl(locale: string | null | undefined, fallbackLocale = 'en'): string {
  const code = locale === 'en' || locale === 'id' ? locale : fallbackLocale;
  const account = `/${code}/account`;
  return `${WEBSITE_ORIGIN}/${code}/login?next=${account}`;
}

/**
 * Open the web dashboard in the OS browser so the merchant can sign in and
 * activate.
 *
 * Routed through `openExternalUrl` — see the note there for why the tablet's
 * WebView silently discards `window.open`.
 */
export function openDashboardActivation(locale: string | null | undefined): void {
  void openExternalUrl(dashboardActivationUrl(locale));
}

/**
 * Open an ABSOLUTE URL in the OS default browser, in both shells.
 *
 * The URL must be on one of the origins the opener grant names — see the scope
 * note below; anything else is refused by the plugin before the OS sees it.
 *
 * `window.open()` cannot be used for this on the tablet. It needs either
 * `WebSettings.setSupportMultipleWindows(true)` or a `WebChromeClient.onCreateWindow`
 * override, and `wry` (0.55.1) has neither: `RustWebChromeClient.kt` overrides
 * onShowCustomView / onPermissionRequest / onJsAlert / onJsConfirm / onJsPrompt /
 * onGeolocationPermissionsShowPrompt / onShowFileChooser and nothing else. With
 * multi-window support off the WebView discards the request — no navigation, no
 * error, no log line. Desktop WebView2 happens to open the system browser for
 * the same call, which is exactly why this divergence went unnoticed.
 *
 * `tauri-plugin-opener` is registered in BOTH shells (mobile lib.rs:74,
 * desktop lib.rs:109) and `opener:allow-open-url` is granted in BOTH capability
 * files, so `openUrl` is the supported cross-shell route. That grant is SCOPED,
 * per capability file, to the four destinations this product actually opens:
 * `https://ozpos.my.id/*` (download / pricing / sign-in pages),
 * `https://github.com/kardelitaitu/kasirmu/releases`,
 * `https://www.google.com/search*` (the product-image search) and
 * `https://accounts.google.com/o/oauth2/v2/auth*` (the device-link consent URL
 * the licence server hands back). The plugin denies anything else, so a new
 * destination needs a scope entry in all three capability files —
 * `scripts/checks/check-opener-scope.mjs` fails when one is missing.
 *
 * Outside a real webview (dev preview, dev-mock, plain browser) `window.open`
 * is still correct and is what runs there.
 */
export async function openExternalUrl(url: string): Promise<void> {
  if (isTauriWebview()) {
    try {
      const { openUrl } = await import('@tauri-apps/plugin-opener');
      await openUrl(url);
      return;
    } catch (err) {
      // Plugin missing or refused (unregistered shell, denied permission).
      console.warn('openUrl unavailable, falling back to window.open', err);
    }
  }
  window.open(url, '_blank', 'noopener,noreferrer');
}

/**
 * Open the default browser at a Google Images search for a product
 * (ADR #38 D2/D3: query = name + brand, built server-side).
 *
 * Returns `false` when the opener is unavailable (dev-mock fallback:
 * `openExternalUrl`), `true` when the backend accepted the request.
 */
export const openProductImagesScoped = async (
  sessionToken: string,
  sku: string,
): Promise<boolean> => {
  try {
    await desktopCommands.openProductImagesScoped(sessionToken, sku);
    return true;
  } catch (err) {
    // Dev-mock / browser fallback: open a Google Images search directly.
    console.warn('open_product_images_scoped unavailable, using window.open fallback', err);
    const url = `https://www.google.com/search?tbm=isch&q=${encodeURIComponent(sku)}`;
    void openExternalUrl(url);
    return false;
  }
};

/**
 * Open a Google Images search for a product on the TABLET shell.
 *
 * The tablet registers open_product_images and NOT the scoped twin (measured
 * 2026-10-25: apps/mobile-tauri/src/lib.rs:1204 AS OF 749a9fa19 registers the unscoped command;
 * the scoped twin has ZERO registrations there). The tablet command is a
 * global-db read because the tablet AppState cannot build a BridgeCtx yet, and
 * its own module doc names the desktop command as the other half.
 *
 * Callers must already be on the tablet branch -- RetailPosScreen guards the
 * call site with isTabletShell(), which is what makes the site read as guarded
 * to verify-scoped-reads.py. This function does NOT branch; it is one door.
 */
export const openProductImagesOnTablet = async (
  sessionToken: string,
  sku: string,
): Promise<boolean> => {
  try {
    await tabletCommands.openProductImages(sessionToken, sku);
    return true;
  } catch (err) {
    console.warn('open_product_images unavailable, using window.open fallback', err);
    const url = `https://www.google.com/search?tbm=isch&q=${encodeURIComponent(sku)}`;
    void openExternalUrl(url);
    return false;
  }
};


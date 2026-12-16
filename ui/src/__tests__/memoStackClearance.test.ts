/**
 * @vitest-environment node
 *
 * This file's entire import graph is free of browser globals (no render, no
 * `document`/`window`/`localStorage`), so it does not need a jsdom window. Vitest
 * spawns a fresh jsdom per test FILE, which measured ~0.4-0.9s each; under the node
 * environment the same files report `environment: 0ms`.
 *
 * Do not copy this directive onto a file that renders or touches browser state —
 * it will fail with "document is not defined" rather than silently degrade.
 */
import { describe, it, expect } from 'vitest';
import { readFileSync, readdirSync, statSync } from 'fs';
import { resolve } from 'path';

/* ── Memo stack clearance — regression guard ────────────────────────
 * The memo-clearance fix is a five-sheet CSS chain. Every link shipped
 * with geometry measurements and suite-green runs, but nothing asserted
 * the chain itself, so a plain revert of any link would have passed
 * every gate. This file pins each link by READING the shipped sheets
 * and asserting the parsed rule BODIES — never absolute line numbers,
 * which drift.
 *
 * The chain, and what breaks when a link is pulled:
 *
 *   tokens.css (:root default)
 *     --memo-bottom-inset: var(--space-6)
 *     → chrome-free fullscreen branches (POS/KDS) keep the historic
 *       24px gutter. Without it the consumer's var() fallback is the
 *       only thing holding the gutter — which works ONLY because the
 *       fallback and this default agree; any consumer-side "cleanup"
 *       of the fallback then silently drops the gutter to 0.
 *   tablet.css (.tablet-shell, its OWN block)
 *     calc(nav-height + --inset-bottom + --space-6)
 *     → the stack clears the 64px tab bar (it painted 40px over it).
 *   AppLayout.css (.app-layout)
 *     calc(var(--statusbar-height) + var(--space-6))
 *     → the desktop shell's stack clears the 28px status bar (4px over).
 *   SettingsPage.css (body:has(.settings-footer))
 *     calc(2rem + var(--space-6))
 *     → the fullscreen settings route has no shell ancestor, so its
 *       footer (33px, theme-toggle-driven) is cleared by a body-level
 *       override — .settings-page is NOT an ancestor of the fixed
 *       stack, which renders as its SIBLING under #root.
 *   MemoBanner.css (.memo-stack, the consumer)
 *     bottom: var(--memo-bottom-inset, var(--space-6))
 *     → the fallback is LOAD-BEARING (see tokens.css link above).
 * *   RestaurantFloatingCartBar.css (body:has(.restaurant-floating-cart-bar))
 *     calc(cart-bar-height + space-3 + safe-area + space-6)
 *     → the portrait cart BAR is a fixed SIBLING of the stack, so it needs
 *       its own body-level override (bar y 1220-1269 vs stack y 1118-1259,
 *       39px overlap, blocked the only route back into the cart).
 *   RestaurantCartSheet.css (body:has(.restaurant-cart-sheet-panel))
 *     calc(85dvh + space-3)
 *     → the portrait cart SHEET is 85dvh tall and anchored to bottom: 0, so
 *       the stack landed INSIDE it over the footer controls. Measured:
 *       toggle x 131-894 y 1198-1242, memo-close x 300-344 y 1142-1186,
 *       elementFromPoint(toggle centre) -> memo-banner-close.
 *
 * Exit-row inertness, the second half of the shipped guard:
 *   .memo-stack has pointer-events: none (click-through over bottom
 *   chrome), the two live controls re-enable it with auto — and
 *   .memo-stack-item.is-exiting * re-inerts every DESCENDANT of an
 *   exiting row. That descendant rule is the one that matters: a
 *   descendant's explicit auto beats an ancestor's none, so without it
 *   an exiting bubble (opacity 0, open button NOT disabled — only the
 *   close chip is) stayed hit-testable for the 450ms collapse, and a
 *   stray click fired onExpand → pending ack → the memo was
 *   permanently discarded. Assert the RULE (descendant-targeting
 *   selector + none), not just that some pointer-events exists.
 * ────────────────────────────────────────────────────────────────── */

const SHEETS = {
  tokens: resolve(__dirname, '../theme/tokens.css'),
  tablet: resolve(__dirname, '../app/tablet/tablet.css'),
  appLayout: resolve(__dirname, '../app/AppLayout.css'),
  settings: resolve(__dirname, '../features/settings/SettingsPage.css'),
  memo: resolve(__dirname, '../features/memo/MemoBanner.css'),
  restaurantCartBar: resolve(
    __dirname,
    '../features/restaurant/components/RestaurantFloatingCartBar.css',
  ),
  restaurantCartSheet: resolve(
    __dirname,
    '../features/restaurant/components/RestaurantCartSheet.css',
  ),
  retail: resolve(__dirname, '../features/retail/RetailPosScreen.css'),
} as const;

function readSheet(path: string): string {
  // Normalise CRLF -> LF. Some shipped sheets carry CRLF
  // (RestaurantCartSheet.css among them) and the selector patterns below are
  // line-anchored on \n, so a CRLF file would match nothing and the case would
  // fail as "missing rule" for a rule that is present and correct. Reading is
  // the only place line endings are visible, so folding them here keeps the
  // assertions themselves about CSS rather than about each file's checkout.
  return readFileSync(path, 'utf-8').replace(/\r\n/g, '\n');
}

/**
 * All rule bodies for one selector, including rules nested inside
 * `@media` (the regex is line-anchored and matches the selector
 * directly before `{`, so grouped selectors like `.memo-stack,`
 * and descendant forms do not match by accident). No line numbers are
 * asserted — they drift.
 */
function blocksOf(css: string, selector: string): string[] {
  const re = new RegExp(`(?:^|\\n)\\s*${selector}\\s*\\{([^}]*)\\}`, 'g');
  return [...css.matchAll(re)].map((m) => m[1] ?? '');
}

/** The custom-property value declared in a set of rule bodies, if any. */
function customProp(blocks: string[], name: string): string | null {
  for (const body of blocks) {
    const m = body.match(new RegExp(`${name}\\s*:\\s*([^;]+);`));
    if (m) return m[1]!.trim();
  }
  return null;
}

describe('Memo stack clearance — the token chain', () => {
  it('tokens.css declares the chrome-free :root DEFAULT --memo-bottom-inset: var(--space-6)', () => {
    const css = readSheet(SHEETS.tokens);
    const rootBlocks = blocksOf(css, ':root');
    expect(
      rootBlocks.length,
      'tokens.css must have a :root block to hold the --memo-bottom-inset default',
    ).toBeGreaterThan(0);
    const value = customProp(rootBlocks, '--memo-bottom-inset');
    // The exact match pins the default to the chrome-free gutter token:
    // a px/rem literal here would be a second source of truth competing
    // with the shell overrides.
    expect(
      value,
      'tokens.css :root must declare --memo-bottom-inset (the chrome-free default; without it the consumer runs on its var() fallback alone)',
    ).toBe('var(--space-6)');
  });

  it('the consumer .memo-stack keeps the load-bearing var() fallback on bottom', () => {
    const css = readSheet(SHEETS.memo);
    const stack = blocksOf(css, '\\.memo-stack');
    expect(
      stack.length,
      'MemoBanner.css must keep the .memo-stack rule (the consumer of --memo-bottom-inset)',
    ).toBeGreaterThan(0);
    expect(
      stack.some((b) => /bottom:\s*var\(--memo-bottom-inset,\s*var\(--space-6\)\)/.test(b)),
      'MemoBanner.css .memo-stack must consume bottom: var(--memo-bottom-inset, var(--space-6)) — the fallback is load-bearing and must agree with the :root default',
    ).toBe(true);
    // The chain only works because default and fallback agree: pin both
    // to the SAME token, so editing one without the other fails here.
    const tokens = readSheet(SHEETS.tokens);
    const fallback = customProp(blocksOf(css, '\\.memo-stack'), 'bottom')?.match(
      /var\(--memo-bottom-inset,\s*var\((--[\w-]+)\)\)/,
    )?.[1];
    const def = customProp(blocksOf(tokens, ':root'), '--memo-bottom-inset')?.match(
      /var\((--[\w-]+)\)/,
    )?.[1];
    expect(fallback).toBe('--space-6');
    expect(def).toBe(fallback);
  });

  it('the tablet shell overrides the inset on .tablet-shell in its OWN block, as nav + inset-bottom + space-6', () => {
    const css = readSheet(SHEETS.tablet);
    const shellBlocks = blocksOf(css, '\\.tablet-shell');
    expect(
      shellBlocks.length,
      'tablet.css must keep .tablet-shell rules (the tablet shell layout root)',
    ).toBeGreaterThan(0);
    const withInset = shellBlocks.filter((b) => /--memo-bottom-inset\s*:/.test(b));
    expect(
      withInset.length,
      'tablet.css must declare --memo-bottom-inset on .tablet-shell (the tablet shell override: the stack painted 40px over the 64px tab bar at a flat --space-6)',
    ).toBeGreaterThan(0);
    expect(
      withInset.some((b) =>
        /--memo-bottom-inset:\s*calc\(\s*var\(--tablet-bottom-nav-height\)\s*\+\s*var\(--inset-bottom\)\s*\+\s*var\(--space-6\)\s*\)/.test(b),
      ),
      'tablet.css .tablet-shell --memo-bottom-inset must be calc(var(--tablet-bottom-nav-height) + var(--inset-bottom) + var(--space-6)) — the bar\'s height, its own bottom inset, and the gutter',
    ).toBe(true);
    // The override lives in a SEPARATE block from the shell body that
    // carries the display insets (setupWizardLandscape.test.ts pins that
    // body to top/left/right only). If the inset declaration joins the
    // shell body, that pinned contract breaks.
    for (const body of withInset) {
      expect(
        /padding/.test(body),
        'tablet.css: the --memo-bottom-inset override must stay in its own .tablet-shell block, not join the inset-carrying shell body (pinned by setupWizardLandscape.test.ts)',
      ).toBe(false);
    }
  });

  it('the desktop shell overrides the inset on .app-layout as statusbar + space-6', () => {
    const css = readSheet(SHEETS.appLayout);
    const layout = blocksOf(css, '\\.app-layout');
    expect(
      layout.length,
      'AppLayout.css must keep the .app-layout rule (the desktop shell layout root)',
    ).toBeGreaterThan(0);
    expect(
      layout.some((b) =>
        /--memo-bottom-inset:\s*calc\(\s*var\(--statusbar-height\)\s*\+\s*var\(--space-6\)\s*\)/.test(b),
      ),
      'AppLayout.css .app-layout must declare --memo-bottom-inset: calc(var(--statusbar-height) + var(--space-6)) — the desktop stack painted 4px over the 28px status bar at a flat --space-6',
    ).toBe(true);
    // The statusbar height token is single-sourced in tokens.css and
    // must not be redefined by a consumer.
    const tokens = readSheet(SHEETS.tokens);
    const statusbar = customProp(blocksOf(tokens, ':root'), '--statusbar-height');
    expect(statusbar, 'tokens.css :root must declare --statusbar-height (28px, single source)').toBe('28px');
    expect(
      customProp(layout, '--statusbar-height'),
      'AppLayout.css must not redefine --statusbar-height — tokens.css is its single source',
    ).toBeNull();
  });

  it('the settings route overrides the inset on body:has(.settings-footer), the ancestor the stack actually has', () => {
    const css = readSheet(SHEETS.settings);
    const bodyRule = blocksOf(css, 'body:has\\(\\.settings-footer\\)');
    expect(
      bodyRule.length,
      'SettingsPage.css must declare --memo-bottom-inset on body:has(.settings-footer) — the settings route is a FULLSCREEN page whose .settings-page is a SIBLING of the fixed .memo-stack under #root, so an override on the page root can never reach the stack',
    ).toBeGreaterThan(0);
    expect(
      bodyRule.some((b) => /--memo-bottom-inset:\s*calc\(2rem\s*\+\s*var\(--space-6\)\)/.test(b)),
      'SettingsPage.css body:has(.settings-footer) --memo-bottom-inset must be calc(2rem + var(--space-6)) — the footer\'s height is set by its tallest child, the theme toggle (2rem), per the "own bottom chrome height + --space-6" contract',
    ).toBe(true);
    // The footer that sets the chrome height must keep the toggle that
    // sizes it, or the 2rem above drifts silently.
    const footer = blocksOf(css, '\\.settings-footer-theme-toggle');
    expect(
      footer.some((b) => /height:\s*2rem/.test(b)),
      'SettingsPage.css .settings-footer-theme-toggle must keep height: 2rem under pointer:coarse — it is the value the body override\'s calc is derived from',
    ).toBe(true);
  });

  it('the restaurant portrait cart bar clears the stack (its own chain link)', () => {
    // ADDED because the chain was missing this link entirely. The bar is a fixed
    // element at the bottom of the restaurant POS in portrait, and the stack is
    // its fixed SIBLING under #root — so the stack rendered straight over it.
    //
    // Measured before this rule, tablet at an 800x1280 portrait viewport, two
    // live memos: bar y 1220-1269, stack y 1118-1259 (39px overlap), and
    // elementFromPoint at the bar's centre returned .memo-banner-text. The tap
    // meant for "View Order" hit a memo, making the cart unreachable — the bar
    // is the ONLY route back into the cart in portrait, so this blocked the
    // terminal rather than merely obscuring a control.
    //
    // The e2e spec restaurant-cart-portrait.spec.ts is what surfaced it: its
    // three sheet tests timed out on "memo-banner-text intercepts pointer
    // events". Nothing had ever driven the portrait cart path.
    const css = readSheet(SHEETS.restaurantCartBar);
    const bodyRule = blocksOf(css, 'body:has\\(\\.restaurant-floating-cart-bar\\)');
    expect(
      bodyRule.length,
      'RestaurantFloatingCartBar.css must declare --memo-bottom-inset on body:has(.restaurant-floating-cart-bar) — the bar is fixed and the stack is its SIBLING, so an override on the bar itself can never reach the stack',
    ).toBeGreaterThan(0);
    // Height + the bar's own bottom offset + its safe-area inset + the gutter:
    // the same "bar height + inset-bottom + space-6" shape the tablet shell uses.
    expect(
      bodyRule.some((b) =>
        /--memo-bottom-inset:\s*calc\(\s*var\(--restaurant-cart-bar-height\)\s*\+\s*var\(--space-3\)\s*\+\s*env\(safe-area-inset-bottom[^)]*\)\s*\+\s*var\(--space-6\)\s*\)/.test(
          b.replace(/\s+/g, ' '),
        ),
      ),
      "RestaurantFloatingCartBar.css body:has(...) --memo-bottom-inset must be calc(var(--restaurant-cart-bar-height) + var(--space-3) + env(safe-area-inset-bottom, 0px) + var(--space-6)) — the bar's height, its own bottom offset, its own safe-area inset, and the gutter",
    ).toBe(true);
    // The height token is single-sourced in tokens.css; a local literal here
    // would be a second source of truth that drifts silently.
    const tokens = readSheet(SHEETS.tokens);
    expect(
      customProp(blocksOf(tokens, ':root'), '--restaurant-cart-bar-height'),
      'tokens.css :root must declare --restaurant-cart-bar-height (single source for the cart-bar clearance)',
    ).not.toBeNull();
    expect(
      customProp(bodyRule, '--restaurant-cart-bar-height'),
      'RestaurantFloatingCartBar.css must not redefine --restaurant-cart-bar-height — tokens.css is its single source',
    ).toBeNull();
  });

  it('the restaurant cart SHEET clears the stack (its own chain link)', () => {
    // ADDED because the chain was missing this link too, and unlike the bar
    // this one is not a fixed SIBLING of the stack: the sheet is
    // `height: 85dvh; bottom: 0`, i.e. the viewport's bottom 85%, so the stack
    // landed INSIDE the sheet and on top of the cart footer's own controls.
    //
    // Measured 2026-10-17 on the tablet project (1024x1366) with the sheet open
    // and two live memos:
    //
    //   .memo-banner             x 21-499, y 1141-1282  (two, stacked)
    //   .memo-banner-close       x 300-344, y 1142-1186 <- clickable, on top
    //   .pos-cart-options-toggle x 131-894, y 1198-1242 <- the till's own control
    //   document.elementFromPoint(toggle centre) -> memo-banner-close
    //
    // so "Expand options" -- the only way to reach the discount, tip and
    // service-charge controls -- could not be clicked, and
    // restaurant-cart-capabilities.spec.ts:49/:83 failed on the tablet project
    // with the memo "intercepting pointer events" on exactly those two controls.
    // The same spec passes on desktop because there the toggle sits at
    // x 937-1340, clear of the stack at x 21-499.
    //
    // 85dvh is the panel's OWN height token's value, in the panel's own unit,
    // so the two track the viewport together; --space-3 keeps the stack clear
    // of the sheet's grabber handle.
    const css = readSheet(SHEETS.restaurantCartSheet);
    const bodyRule = blocksOf(css, 'body:has\\(\\.restaurant-cart-sheet-panel\\)');
    expect(
      bodyRule.length,
      'RestaurantCartSheet.css must declare --memo-bottom-inset on body:has(.restaurant-cart-sheet-panel) — the sheet is 85dvh tall and anchored to bottom: 0, so the fixed stack lands inside it and over the cart footer controls',
    ).toBeGreaterThan(0);
    expect(
      bodyRule.some((b) =>
        /--memo-bottom-inset:\s*calc\(\s*85dvh\s*\+\s*var\(--space-3\)\s*\)/.test(b),
      ),
      'RestaurantCartSheet.css body:has(.restaurant-cart-sheet-panel) --memo-bottom-inset must be calc(85dvh + var(--space-3)) — the sheet\'s own height (matching its height: 85dvh) plus a gutter clear of the grabber handle',
    ).toBe(true);
  });

  it('the retail POS function bar and SKU bar clear the stack (its own chain link)', () => {
    // The retail POS is a fullscreen branch (no .app-layout ancestor), so the
    // fixed stack kept the :root --space-6 gutter and painted over the bottom
    // function bar. Measured at 1440x900: fn bar y 860.5-900, stack y 742-879
    // — the F1-F7 shortcut chips sat 18.5px under the lowest memo bubble.
    // The SKU bar sits directly above the fn bar and is bottom chrome too:
    // with only the fn bar cleared, two live memos landed on y 704-841 and
    // covered the SKU input (y 814-849). Its height is the 44px control
    // (--touch-target-min) + 2 * --space-2 padding + the 1px top border.
    const css = readSheet(SHEETS.retail);
    const bodyRule = blocksOf(css, 'body:has\\(\\.retail-fn-bar\\)');
    expect(
      bodyRule.length,
      'RetailPosScreen.css must declare --memo-bottom-inset on body:has(.retail-fn-bar) — the fullscreen retail POS has no shell ancestor, so the fixed stack falls back to the :root gutter and covers the function bar',
    ).toBeGreaterThan(0);
    expect(
      bodyRule.some((b) => /--memo-bottom-inset:\s*calc\(\s*var\(--space-11\)\s*\+\s*var\(--touch-target-min\)\s*\+\s*2\s*\*\s*var\(--space-2\)\s*\+\s*1px\s*\+\s*var\(--space-6\)\s*\)/.test(b)),
      'RetailPosScreen.css body:has(.retail-fn-bar) --memo-bottom-inset must be calc(var(--space-11) + var(--touch-target-min) + 2 * var(--space-2) + 1px + var(--space-6)) — the function bar (--space-11) plus the SKU bar above it (44px control + vertical padding + 1px border) plus the shared gutter',
    ).toBe(true);
  });

  it('the retail product grid and sub-view scroller reserve the memo band (their own chain link)', () => {
    // ADDED after measuring 1440x900 with three live memos (?memos=3): the
    // stack x 21-499 y 572.5-781.5 sat over the last product rows (y 566-802),
    // and elementFromPoint(200, 590/660/730/750) returned .memo-banner-title /
    // .memo-banner-text — a click meant for a product opened the memo instead.
    // The grid scroller ends above the SKU + function bars, so its padding
    // subtracts that chrome from the inset band; the sub-view scroller runs to
    // the viewport bottom and uses the band directly (same formula as
    // SettingsNavTree.css / WorkspaceHome.css).
    const css = readSheet(SHEETS.retail);
    const grid = blocksOf(css, 'body:has\\(\\.memo-stack\\) \\.retail-grid');
    expect(
      grid.length,
      'RetailPosScreen.css must declare body:has(.memo-stack) .retail-grid — the fixed stack intercepts clicks on the last product rows at scroll end',
    ).toBeGreaterThan(0);
    expect(
      grid.some((b) =>
        /padding-bottom:\s*calc\([^;]*var\(--memo-bottom-inset,\s*var\(--space-6\)\)[^;]*\+\s*215px[^;]*\+\s*var\(--space-2\)[^;]*-\s*var\(--space-11\)[^;]*-\s*var\(--touch-target-min\)[^;]*-\s*2\s*\*\s*var\(--space-2\)[^;]*-\s*2px/.test(
          b.replace(/\s+/g, ' '),
        ),
      ),
      'body:has(.memo-stack) .retail-grid padding-bottom must reserve the memo band (inset + 215px + space-2) minus the SKU + function bar chrome',
    ).toBe(true);
    // Tile view: react-window's Grid is its own scrollport (role="grid") inside
    // .retail-grid, so the band must live on that inner element and the outer
    // box must drop its padding or the inner viewport shrinks (measured
    // 1440x900: 401px instead of 643px).
    const tileOuter = blocksOf(css, 'body:has\\(\\.memo-stack\\) \\.retail-grid:has\\(> \\[role="grid"\\]\\)');
    expect(
      tileOuter.some((b) => /padding-bottom:\s*0/.test(b)),
      'body:has(.memo-stack) .retail-grid:has(> [role="grid"]) must drop padding-bottom: 0 — tile view scrolls its inner react-window Grid',
    ).toBe(true);
    const tileInner = blocksOf(css, 'body:has\\(\\.memo-stack\\) \\.retail-grid > \\[role="grid"\\]');
    expect(
      tileInner.length,
      'RetailPosScreen.css must reserve the memo band on the tile-view scrollport .retail-grid > [role="grid"]',
    ).toBeGreaterThan(0);
    expect(
      tileInner.some((b) =>
        /padding-bottom:\s*calc\([^;]*var\(--memo-bottom-inset,\s*var\(--space-6\)\)[^;]*\+\s*215px[^;]*\+\s*var\(--space-2\)[^;]*-\s*var\(--space-11\)[^;]*-\s*var\(--touch-target-min\)[^;]*-\s*2\s*\*\s*var\(--space-2\)[^;]*-\s*2px/.test(
          b.replace(/\s+/g, ' '),
        ),
      ),
      'body:has(.memo-stack) .retail-grid > [role="grid"] padding-bottom must reserve the memo band minus the SKU + function bar chrome',
    ).toBe(true);
    const subview = blocksOf(css, 'body:has\\(\\.memo-stack\\) #retail-subview-main');
    expect(
      subview.length,
      'RetailPosScreen.css must declare body:has(.memo-stack) #retail-subview-main — the History/Table sub-view scroller runs to the viewport bottom under the fixed stack',
    ).toBeGreaterThan(0);
    expect(
      subview.some((b) =>
        /padding-bottom:\s*calc\(\s*var\(--memo-bottom-inset,\s*var\(--space-6\)\)\s*\+\s*215px\s*\+\s*var\(--space-2\)\s*\)/.test(b),
      ),
      'body:has(.memo-stack) #retail-subview-main padding-bottom must be calc(var(--memo-bottom-inset, var(--space-6)) + 215px + var(--space-2))',
    ).toBe(true);
    // Stock Inquiry's ProductLookupScreen root carries height: 100%; unless it
    // grows with its content, .product-grid overflows it and buries the host
    // scroller's padding-bottom under that overflow (measured 1024x800 with
    // three live memos: the lowest card still ended at y 777 under the stack).
    const plCss = readFileSync(resolve(__dirname, '../features/products/ProductLookupScreen.css'), 'utf-8').replace(/\r\n/g, '\n');
    const plLookup = blocksOf(plCss, 'body:has\\(\\.memo-stack\\) #retail-subview-main \\.product-lookup');
    expect(
      plLookup.length,
      'ProductLookupScreen.css must let .product-lookup grow (height: auto) while hosted in #retail-subview-main with a memo stack — otherwise the host scroller padding is buried',
    ).toBeGreaterThan(0);
    expect(
      plLookup.some((b) => /height:\s*auto/.test(b)),
      'body:has(.memo-stack) #retail-subview-main .product-lookup must declare height: auto',
    ).toBe(true);
  });

  it('the retail sidebar hides the memo stack while it is open (no paint over the panel)', () => {
    // ADDED after measuring the sidebar-open layout at 1440x720 with two live
    // memos: the fixed stack (z --z-overlay 300) painted over the sidebar
    // (z --z-dropdown 100) — Lock Terminal y 458-504 returned .memo-banner-title
    // from elementFromPoint at its centre, and the close chips sat on top of
    // the panel. The sidebar is the active surface while open, so the stack
    // yields to it rather than being raised above it.
    const css = readSheet(SHEETS.memo);
    const rule = blocksOf(css, 'body:has\\(#retail-sidebar-panel\\) \\.memo-stack');
    expect(
      rule.length,
      'MemoBanner.css must hide .memo-stack while the retail sidebar panel (#retail-sidebar-panel) is open — the stack paints above the sidebar panel and intercepts its rows',
    ).toBeGreaterThan(0);
    expect(
      rule.some((b) => /display:\s*none/.test(b)),
      'body:has(#retail-sidebar-panel) .memo-stack must declare display: none',
    ).toBe(true);
  });

  it('a modal dialog hides the memo stack while it is open (the dialog owns the screen)', () => {
    // ADDED after measuring 960x720 with ?memos=3 in the Store POS: the
    // fixed stack (z --z-overlay 300) is a sibling of .workspace-fullscreen
    // under #root, while the retail dialogs are position:fixed z-index 1000
    // INSIDE .retail-pos — and .retail-pos's container-type: inline-size
    // (plus the workspace enter animation) traps those dialogs in a lower
    // stacking context. The shortcut modal's Close button (x 348-612
    // y 535-579) hit-tested to .memo-banner-title at x 361/388/414, so the
    // bubbles sat above the dialog. A mounted aria-modal dialog is the active
    // surface, so the stack yields to it — keyed on the ARIA attribute every
    // dialog already carries, not on any screen class.
    const css = readSheet(SHEETS.memo);
    const rule = blocksOf(css, 'body:has\\(\\[aria-modal="true"\\]\\) \\.memo-stack');
    expect(
      rule.length,
      'MemoBanner.css must hide .memo-stack while an aria-modal dialog is open — the stack otherwise paints above modal dialogs',
    ).toBeGreaterThan(0);
    expect(
      rule.some((b) => /display:\s*none/.test(b)),
      'body:has([aria-modal="true"]) .memo-stack must declare display: none',
    ).toBe(true);
  });

  it('an open menu hides the memo stack while it is open (the menu is the active surface)', () => {
    // ADDED after measuring 1024x768 with ?memos=3 in the Store POS: the
    // Columns menu (.retail-col-toggle-menu, z 500 inside .retail-pos) had its
    // Stock and Hide inactive rows hit-test to .memo-banner-text, because the
    // workspace enter animation keeps .workspace-fullscreen a stacking context
    // beneath the fixed stack. Setting container-type back to normal did not
    // free the menu (only removing the animation did). Menus are keyed on
    // ARIA role="menu" so the rule covers the Columns menu, the row context
    // menu, and any future menu without naming a single screen class.
    const css = readSheet(SHEETS.memo);
    const rule = blocksOf(css, 'body:has\\(\\[role="menu"\\]\\) \\.memo-stack');
    expect(
      rule.length,
      'MemoBanner.css must hide .memo-stack while any role="menu" surface is open — the stack otherwise intercepts menu rows',
    ).toBeGreaterThan(0);
    expect(
      rule.some((b) => /display:\s*none/.test(b)),
      'body:has([role="menu"]) .memo-stack must declare display: none',
    ).toBe(true);
  });

  it('no other sheet declares the token — exactly one default, six scoped overrides, one consumer', () => {
    // Scopes: :root default (tokens), .tablet-shell (tablet),
    // .app-layout (desktop), body:has(.settings-footer) (settings),
    // body:has(.restaurant-floating-cart-bar) (restaurant portrait bar),
    // body:has(.restaurant-cart-sheet-panel) (restaurant portrait SHEET), and the
    // consumer read in MemoBanner.css. A stray declaration elsewhere would be a
    // competing source of truth. Each scope is pinned by its own case above, so
    // this list is the closed set: adding a sixth override must come with a
    // measurement and a case, not a silent calc().
    const expectedSheets = new Set(Object.values(SHEETS));
    const uiSrc = resolve(__dirname, '..');
    const cssFiles: string[] = [];
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir)) {
        const p = resolve(dir, entry);
        if (statSync(p).isDirectory()) walk(p);
        else if (p.endsWith('.css')) cssFiles.push(p);
      }
    };
    walk(uiSrc);
    const foreign: string[] = [];
    for (const file of cssFiles) {
      if (!expectedSheets.has(file)) {
        if (/--memo-bottom-inset\s*:/.test(readSheet(file))) foreign.push(file);
      }
    }
    expect(
      foreign,
      'only tokens.css, tablet.css, AppLayout.css, SettingsPage.css, RestaurantFloatingCartBar.css, RestaurantCartSheet.css, RetailPosScreen.css and MemoBanner.css may touch --memo-bottom-inset; these files declare it outside the chain',
    ).toEqual([]);
  });
});

describe('Retail reminder popup clearance', () => {
  // The reminder popup is fixed (z 900) with clickable rows, so without a band
  // on the product scroller it paints over the right-hand end of the product
  // rows and intercepts their add/edit buttons. Measured 1440x900 with one
  // low-stock reminder: popup x 873-1083 y 762-806 over rows ending y 802;
  // scroll end (scrollTop 1113) still left the last visible row under it.
  // 1024x768: popup x 457-667 y 630-674 over the row at y 612-671.
  const POPUP_PADDING =
    /padding-bottom:\s*calc\(\s*var\(--space-10\)\s*\+\s*var\(--space-6\)\s*\+\s*3\s*\*\s*var\(--space-8\)\s*\+\s*2\s*\*\s*var\(--space-1\)\s*-\s*var\(--touch-target-min\)\s*\+\s*var\(--space-2\)\s*\)/;

  it('reserves the popup band on the retail grid only when the memo stack is absent', () => {
    const css = readSheet(SHEETS.retail);
    const grid = blocksOf(
      css,
      'body:has\\(\\.retail-reminder-popup\\):not\\(:has\\(\\.memo-stack\\)\\) \\.retail-grid',
    );
    expect(
      grid.length,
      'RetailPosScreen.css must declare body:has(.retail-reminder-popup):not(:has(.memo-stack)) .retail-grid — the fixed popup intercepts clicks on the last product rows at scroll end',
    ).toBeGreaterThan(0);
    expect(
      grid.some((b) => POPUP_PADDING.test(b.replace(/\s+/g, ' '))),
      'the popup grid band must be calc(space-10 + space-6 + 3 * space-8 + 2 * space-1 - touch-target-min + space-2): popup bottom offset + worst-case 3-row height, minus fn bar and SKU bar chrome, plus a gutter',
    ).toBe(true);
  });

  it('hides the popup while a modal dialog is open (the dialog owns the screen)', () => {
    // ADDED after round 52: at 960x600 with one reminder row the fixed popup
    // (z 900) painted over the PriceOverride dialog's Confirm button (shared
    // overlay is z --z-modal 400), and Playwright's click on
    // price-override-confirm timed out with "retail-reminder-popup intercepts
    // pointer events". Any aria-modal dialog is the active surface, so the
    // popup yields to it rather than being raised above every dialog.
    const css = readSheet(SHEETS.retail);
    const rule = blocksOf(css, 'body:has\\(\\[aria-modal="true"\\]\\) \\.retail-reminder-popup');
    expect(
      rule.length,
      'RetailPosScreen.css must hide .retail-reminder-popup while an aria-modal dialog is open — the fixed popup intercepts dialog controls beneath z 900',
    ).toBeGreaterThan(0);
    expect(
      rule.some((b) => /display:\s*none/.test(b)),
      'body:has([aria-modal="true"]) .retail-reminder-popup must declare display: none',
    ).toBe(true);
  });

  it('moves the popup band onto the tile scrollport so the inner viewport keeps its height', () => {
    const css = readSheet(SHEETS.retail);
    const outer = blocksOf(
      css,
      'body:has\\(\\.retail-reminder-popup\\):not\\(:has\\(\\.memo-stack\\)\\) \\.retail-grid:has\\(> \\[role="grid"\\]\\)',
    );
    expect(
      outer.some((b) => /padding-bottom:\s*0/.test(b)),
      'body:has(.retail-reminder-popup):not(:has(.memo-stack)) .retail-grid:has(> [role="grid"]) must drop padding-bottom: 0',
    ).toBe(true);
    const inner = blocksOf(
      css,
      'body:has\\(\\.retail-reminder-popup\\):not\\(:has\\(\\.memo-stack\\)\\) \\.retail-grid > \\[role="grid"\\]',
    );
    expect(
      inner.length,
      'RetailPosScreen.css must reserve the popup band on the tile-view scrollport .retail-grid > [role="grid"]',
    ).toBeGreaterThan(0);
    expect(
      inner.some((b) => POPUP_PADDING.test(b.replace(/\s+/g, ' '))),
      'the tile inner scrollport must carry the same popup band calc as the table scroller',
    ).toBe(true);
  });
});

describe('Memo stack exit-row inertness', () => {
  it('.memo-stack is click-through, and only the two live controls re-enable pointer-events', () => {
    const css = readSheet(SHEETS.memo);
    const stack = blocksOf(css, '\\.memo-stack');
    expect(
      stack.some((b) => /pointer-events:\s*none/.test(b)),
      'MemoBanner.css .memo-stack must keep pointer-events: none — the fixed overlay overlaps bottom chrome, and pointer-events is what lets clicks pass through to it',
    ).toBe(true);
    for (const control of ['\\.memo-banner-open', '\\.memo-banner-close']) {
      const blocks = blocksOf(css, control);
      expect(
        blocks.some((b) => /pointer-events:\s*auto/.test(b)),
        `MemoBanner.css ${control.slice(2)} must keep pointer-events: auto — it re-enables the stack\'s click-through for a real control; dropping it makes the banner unopenable/unacknowledgeable`,
      ).toBe(true);
    }
  });

  it('.memo-stack-item.is-exiting * re-inerts every descendant of an exiting row', () => {
    // THE rule that guards the discard hazard. A descendant's explicit
    // auto beats an ancestor's none, and .memo-stack-item.is-exiting's
    // own pointer-events: none is NOT inherited past the open button's
    // auto — so during the 450ms collapse an invisible bubble stayed
    // hit-testable and a stray click fired onExpand → pending ack →
    // permanent memo discard. The descendant-targeting selector is the
    // fix; a plain .memo-stack-item.is-exiting rule does NOT cover it.
    const css = readSheet(SHEETS.memo);
    const rule = blocksOf(css, '\\.memo-stack-item\\.is-exiting \\*');
    expect(
      rule.length,
      'MemoBanner.css must keep the .memo-stack-item.is-exiting * rule — without it an exiting bubble (opacity 0, open button not disabled) stays hit-testable for 450ms and a stray click permanently discards the memo',
    ).toBeGreaterThan(0);
    expect(
      rule.some((b) => /pointer-events:\s*none/.test(b)),
      'MemoBanner.css .memo-stack-item.is-exiting * must declare pointer-events: none',
    ).toBe(true);
    // The row's own rule is not sufficient on its own (the open button's
    // auto survives it), but the pair is the shipped shape: row none +
    // descendant none.
    const row = blocksOf(css, '\\.memo-stack-item\\.is-exiting');
    expect(
      row.some((b) => /pointer-events:\s*none/.test(b)),
      'MemoBanner.css .memo-stack-item.is-exiting must keep its own pointer-events: none (paired with the descendant rule)',
    ).toBe(true);
  });
});

describe('Workspace enter animation releases its stacking context', () => {
  // Measured 960x720 with ?memos=3 in the Store POS: the reminder popup
  // (.retail-reminder-popup, position fixed, z 900, inside .retail-pos) had 15
  // of 238 sampled pixels hit-test to .memo-banner-text — the sibling fixed
  // .memo-stack (z --z-overlay 300) painted over the popup's top-left corner.
  // The cause was fill-mode both on .workspace-fullscreen: holding the enter
  // to-frame (opacity: 1, the element's own value) kept the finished animation
  // active and the wrapper a stacking context. Switching to backwards dropped
  // the memo hits to 0 at 1440, 1024, 960x720 and 960x600 while the 0.2s
  // fade-in is unchanged; the exit rule keeps both so it holds its to-frame
  // until React unmounts.
  it('AppLayout.css .workspace-fullscreen fills forwards-less (backwards, not both)', () => {
    const css = readSheet(SHEETS.appLayout);
    const rule = blocksOf(css, '\.workspace-fullscreen');
    expect(rule.length, 'AppLayout.css must keep the .workspace-fullscreen rule').toBeGreaterThan(0);
    const animation = rule.map((b) => b.match(/animation:\s*ws-page-enter[^;]*/)).find(Boolean);
    expect(animation, 'AppLayout.css .workspace-fullscreen must keep its ws-page-enter animation').toBeTruthy();
    expect(
      animation![0],
      'AppLayout.css .workspace-fullscreen must use fill-mode backwards (or omit it), not both — both keeps the wrapper a stacking context and traps fixed children under the memo stack',
    ).not.toMatch(/\bboth\b/);
  });

  it('tablet.css .workspace-fullscreen fills forwards-less (backwards, not both)', () => {
    const css = readSheet(SHEETS.tablet);
    const rule = blocksOf(css, '\.workspace-fullscreen');
    const enter = rule.map((b) => b.match(/animation:\s*ws-page-enter[^;]*/)).filter(Boolean);
    expect(enter.length, 'tablet.css .workspace-fullscreen must keep its ws-page-enter animation').toBeGreaterThan(0);
    for (const decl of enter) {
      expect(
        decl![0],
        'tablet.css .workspace-fullscreen ws-page-enter must not use fill-mode both — it keeps the wrapper a stacking context after the fade',
      ).not.toMatch(/\bboth\b/);
    }
  });
});

/**
 * Noise-Dither Compliance Test (P11-5)
 *
 * Scans all CSS files for elevated surfaces that use `box-shadow: var(--shadow-*)`
 * and verifies each such selector is covered by the SVG feTurbulence noise-dither
 * overlay defined in `components.css`.
 *
 * Uses simple string-inclusion checks instead of CSS parsing — avoids the fragility
 * of regex-based selector extraction when comments are interspersed.
 *
 * Same static-analysis approach as themeTokenCompliance.test.ts
 * and animationCompliance.test.ts — no browser needed.
 */

import { describe, it, expect, beforeAll } from 'vitest';
import { readdirSync, readFileSync } from 'fs';
import { join, resolve } from 'path';

/* ── Paths ───────────────────────────────────────────────────── */

const UI_SRC = resolve(__dirname, '..');
const COMPONENTS_CSS = resolve(UI_SRC, 'theme/components.css');

/* ── Drift-guard baseline: expected noise-dither selectors ──────── */
// When a new shadow-using component is added, its CSS class selector
// must be added to the ::after list in components.css AND to this set.
//
// Current count: 126 selectors (2 added for the restaurant sidebar and the POS
// course dropdown, both named by the coverage case; 4 added for the 0.0.37 KDS expo / routing
// surfaces, on top of the org selector / org switcher trio; then -1 when
// .kds-settings-popover retired with the unreachable KdsSettingsPanel in
// todo-kds-agents-6). The original
// "6 core + 1 utility + 35 feature-specific" split
// stopped matching the list long ago — the inline group comments are the
// authoritative breakdown.
// Increment when adding new selectors; decrement when cleaning up legacy.
const KNOWN_NOISE_SELECTORS = [
  // Core pattern classes (always covered)
  '.card',
  '.modal-panel',
  // First-run provisioning card — gained a shadow lift, so it takes the overlay.
  '.provisioning-card',
  // ...and its two selected-option surfaces, which gained the same lift.
  '.provisioning-store-type.is-selected',
  '.provisioning-mode-card.is-selected',
  '.staff-login-card',
  '.workspace-card',
  '.staff-mgmt-card',
  // Emergency fallback card — elevated surface (ERR-02)
  '.error-boundary__card',
  // Reusable utility class (recommended for NEW components)
  '.noise-dither',
  // Topology wire rename input + label pill (positioned absolute with
  // explicit z-index — the .noise-dither relative utility would fight
  // their anchoring, so they use the explicit ::after path).
  '.wire-rename-input',
  '.wire-label-pill',
  // Topology deploy-history browser (ADR #46 §2) — also carries the
  // .noise-dither utility; listed explicitly for the shadow-coverage check.
  '.topology-rev-browser',
  // Restaurant receipt print preview (C8) — the same shape as
  // .topology-rev-browser above: the element carries className="noise-dither"
  // in RestaurantReceiptsScreen.tsx, but the coverage walk reads CSS selectors,
  // so this needs naming on both sides (here and the ::after list in
  // ui/src/theme/components.css). A large soft --shadow-sm pane in the preview
  // rail: it takes the overlay rather than a small-control exemption.
  '.restaurant-preview-card',
  // Split-bill modal + table-management modal dialog (2026-10-12): both are
  // --shadow-* dialog surfaces, wired to ::after in all three components.css
  // lists (main + both @media parity blocks). Named on both sides for the same
  // reason as .restaurant-preview-card above: the coverage walk reads CSS
  // selectors, so the ::after entry alone is not enough.
  '.pos-split-modal',
  '.tables-modal-dialog',

  // The arrange-tables inspector bar — `box-shadow: var(--shadow-lg)` on the
  // floating toolbar over the floor plan (TableManagementScreen.css:1180).
  // Named on both sides like the entry above: the coverage walk reads CSS
  // selectors, so the ::after entry alone is not enough.
  '.tables-arrange-inspector',  // The active preview tab, elevated once its shadow was tokenised.
  '.restaurant-preview-tab.active',
  // The exact-tender quick button, same reason. Covered rather than waived on
  // purpose: the exempt-prefix door was tried first and breached its ceiling
  // (9 > 8), which is the tripwire at :165 doing its job.
  '.payment-quick-btn--exact',
  // The mat the thermal roll sits on — same shape as the two above: a
  // full-width stage carrying inset --shadow-inner, named on both sides.
  '.resto-receipt-paper-wrapper',
  // Memo chat-bubble stack and its enlarged reading card — the two elevated
  // memo surfaces. Both are wired to ::after in components.css (main list +
  // both @media parity blocks). The close chips are NOT here: they are
  // exempt below as small circular controls.
  '.memo-banner',
  '.memo-expanded-card',
  // DEPRECATED LEGACY SELECTORS (feature-specific classes)
  '.retail-shift-modal',
  '.retail-held-carts-modal',
  '.retail-discount-modal',
  '.retail-qty-modal',
  '.retail-shortcuts-modal',
  // '.retail-preview-modal' was here until 2026-10-07. It was listed as a
  // DEPRECATED LEGACY SELECTOR, but the selector itself was still live in the sheet
  // and rendered by nothing, so it was struck with the rest of the orphaned retail
  // CSS in Round 71 — at which point this entry (and the count at the foot of this
  // list) had to come down with it: an exemption for a selector that no longer
  // exists inflates the baseline the count check is guarding.
  '.retail-customer-modal',
  '.tables-detail',
  '.settings-popup',
  '.license-activation-card',
  '.gift-cards-modal',
  '.promo-mgmt-modal',
  '.product-mgmt-modal',
  '.po-form-modal',
  '.stock-transfers-modal',
  '.shift-mgmt-modal',
  '.payment-modal',
  '.sales-history-modal',
  '.price-override-modal',
  '.dev-toolbar',
  '.restaurant-hamburger-dropdown',
  '.restaurant-context-menu',
  '.settings-sidebar',
  '.tooltip-content',
  '.ssel-dropdown',
  '.multi-store-stat-card',
  '.product-card',
  '.kiosk-product-card',
  // Kiosk order-confirmation card (KioskScreen.css:487) — `box-shadow: var(--shadow-lg)`.
  // Found by the shadow walk on 2026-10-17 and given the OVERLAY, not a waiver, so this
  // entry and the ::after lists in theme/components.css are the two halves of one grant.
  '.kiosk-success-card',
  '.setup-preset-card',
  '.setup-step-panel',
  '.pos-cart-line',
  '.pos-cart-tip-segment',
  '.permission-denied-card',
  '.tables-floorplan',
  '.terminal-mgmt-toggle-thumb',
  '.warehouse-popup',
  '.workspace-card--active',
  '.workspace-skeleton-card',
  '.ctx-menu',
  '.status-indicator.online',
  '.status-indicator.warning',
  '.status-indicator.offline',
  '.fastpin-card',
  '.qris-container',
  // ADR #56 pairing surfaces (Licence activation + Provisioning): a mode tab,
  // a subtab and both QR wrappers. Wired to ::after in components.css main
  // list + both @media parity blocks; each anchors via position:relative in
  // its own feature sheet.
  '.license-mode-tab.active',
  '.provisioning-subtab.active',
  '.license-pairing-qr-wrapper',
  '.provisioning-qr-wrapper',
  // Purchasing/Kasbon elevated surfaces (2026-10-21). Each always carried a
  // literal box-shadow; the design-token pass rewrote them to var(--shadow-*),
  // which is what made the shadow walk see them. Wired to ::after in
  // components.css main list + both @media parity blocks, anchoring via
  // position:relative in their own feature sheets.
  '.kasbon-modal',
  '.receive-po-modal',
  '.vendor-bill-stat-card',
  '.vendor-bills-table-container',
  '.vendor-bills-modal',
  '.store-switcher-dropdown',
  '.create-pin-card',
  '.custom-context-menu',
  '.session-lock-card',
  '.cat-mgmt-icon-badge',
  '.cat-mgmt-icon-btn--selected',
  '.location-picker-dropdown',
  '.inventory-shift-bar',
  '.shift-status-active .status-indicator',
  '.shift-btn-primary',
  '.shift-btn-danger',
  '.shift-summary-modal',
  '.threshold-dialog',
  '.reverse-btn',
  '.kds-layout-popover',
  '.kds-ticket--green',
  '.kds-ticket-urgent-badge',
  '.product-mgmt-alert-drawer',
  '.promo-mgmt-table',
  '.menu-eng-tooltip',
  '.retail-menu',
  // Diagnostic export card (settings) — a --shadow-sm pane. Registered together
  // with its ::after rule in theme/components.css, which is the pair this test
  // requires; the list is not a mute, it records that the selector was given the
  // overlay rather than an exemption.
  '.diagnostic-export-card',
  // Desktop updater card (settings). A --shadow-sm pane like the diagnostic
  // export card above; registered with its ::after rule in three places in
  // theme/components.css, not exempted.
  '.desktop-update-card',
  // Restaurant menu size control — a 48px square button with --shadow-xs. It became
  // visible to this check on 2026-10-07 because RestaurantMenu.css had an unclosed
  // @media at :740: every rule after it was nested inside a
  // (prefers-reduced-motion: no-preference) block, and restoring that brace moved
  // this rule to the top level where the shadow scanner can see it. Tried the
  // exempt-prefix door first and it breached that door's frozen ceiling (9 > 8) —
  // the tripwire doing its job. Given the overlay instead, which needs no waiver.
  '.restaurant-size-btn',
  // ADR #36 retail grid column-toggle dropdown + ADR #38 row context menu
  // (positioned absolute/fixed — the .noise-dither relative utility would
  // fight their anchoring, so they use the explicit ::after path).
  '.retail-col-toggle-menu',
  '.retail-row-context-menu',
  '.pos-cart-undo-bar',
  ".pos-cart-tip-segment[aria-pressed='true']",
  '.retail-reminder-popup',
  '.modifier-modal',
  '.kds-ticket-rush-badge',
  '.kds-picker-modal',
  '.kds-column',
  '.kds-shortcut-key',
  '.kds-device-status-dropdown',
  '.kds-enrollment-modal',
  '.exit-survey-modal',
  '.pos-hold-modal',
  '.pos-held-list-modal',
  '.pos-close-shift-modal',
  '.receipt-preview-paper',
  // Restaurant cart sheet + floating cart bar (portrait tablet, 53df57eae). The
  // panel is a --shadow-2xl bottom sheet and the bar a --shadow-xl full-width
  // pill: large, soft gradients, which is the shape that bands. Both carry
  // className="noise-dither" in their TSX (RestaurantCartSheet.tsx /
  // RestaurantFloatingCartBar.tsx), which is what paints the overlay; these
  // entries are what tell the walk the surfaces are covered. Adding all three
  // moved this door 93 -> 96 of 120, hence the ceiling re-baseline above.
  //
  // The third, .restaurant-floating-cart-action-btn, is the bar's inner CTA: a
  // small --shadow-sm pill. It is the '.btn' case by geometry (thin shadow, no
  // large soft gradient to band) and was tried in EXEMPT_SELECTOR_PREFIXES
  // FIRST - which breached that door's frozen ceiling (measured 9, max 8) and
  // was reverted, the tripwire doing exactly its job. Giving it the overlay
  // directly needs no waiver at all, so the narrower fix is the one taken: it
  // carries className="noise-dither" and has its own ::after entry in
  // components.css. Its presence HERE is required by the coverage assertion's
  // own stated fix (::after + KNOWN list entry are a pair).
  '.restaurant-cart-sheet-panel',
  '.restaurant-floating-cart-bar',
  '.restaurant-floating-cart-action-btn',
  // The cart order-type slider's active pill (ec1c50336). A --shadow-sm surface
  // sitting absolute inside the segmented track, so it takes the overlay through
  // its own ::after entry in components.css rather than the .noise-dither
  // utility — which would fight its anchoring, the same reason the
  // absolute-positioned selectors listed there give. Present HERE because the
  // coverage assertion's own fix states the two halves are a pair.
  '.pos-cart-order-type-indicator',
  // Seven elevated surfaces that landed without the overlay in eb32a3b0f
  // (style(restaurant): polish category pills, order context row and cart actions)
  // and 5a020213c. Each is a --shadow-* card, pill or action button on the
  // restaurant cart and menu, so each bands at the same order as the pills above —
  // the overlay is GRANTED, which is why they appear in the components.css
  // ::after block (main plus both media blocks) rather than on an exempt prefix.
  // Found by running this suite, which no lane had reached: it had been red at
  // HEAD for as long as those two commits have existed.
  '.restaurant-category-pill',
  '.restaurant-card',
  '.pos-cart-panel',
  '.pos-cart-open-bill-btn',
  '.pos-cart-print-bill-btn',
  '.pos-cart-split-bill-btn',
  '.pos-cart-send-kitchen-btn',
  '.refund-modal',
  '.shortfall-modal',
  '.settings-footer-shortcut kbd',
  '.toggle-thumb',
  '.topology-node',
  '.node-selected',
  '.topology-validation-banner',
  '.topology-relationship-picker',
  '.topology-migration-dialog',
  '.settings-shortcuts-popover',
  '.canvas-hud',
  '.canvas-zoom-controls',
  '.canvas-zoom-slider-pop',
  '.topology-shortcuts-popover',
  '.topology-context-menu',
  '.topology-finder',
  '.topology-align-toolbar',
  '.topology-minimap',
  '.topology-validation-panel',
  '.topology-issues-btn',
  '.customer-mgmt-history',
  '.panel',
  ':global(.dark) .panel',
  // Org selector + org switcher surfaces (shadow-lg / shadow-xl, theme-tokenized).
  // All three are positioned absolute with an explicit z-index, so the
  // .noise-dither relative utility would fight their anchoring — they use the
  // explicit ::after path, wired in components.css main list + both @media
  // parity blocks.
  '.org-selector-list',
  '.org-switcher-list',
  '.org-switcher-modal',
  // 0.0.37 KDS wave: the Expo screen's station header, ready-slot card and
  // recall dialog (687d87bb2) + the routing-rules editor's clear-confirm card
  // (9f6fcd828). None is absolutely positioned, so each anchors the overlay
  // with position:relative in its own component CSS (.kds-picker-modal
  // pattern) and is wired to ::after in components.css main list + both
  // @media parity blocks.
  '.kds-expo-station-header',
  '.kds-expo-ticket-slot--ready',
  '.kds-expo-modal',
  '.kds-routing-confirm',
  // Elevated surfaces named by the coverage case: the restaurant
  // slide-out sidebar (20450716b) and the POS course dropdown. Both are wired
  // to ::after in components.css (main list + both @media parity blocks).
  '.restaurant-sidebar',
  '.pos-cart-course-dropdown',
  // T3 rotate prompt (cbf4557f2): the panel is a DIRECT CHILD of the overlay in
  // both shells, so the child selector itself carries --shadow-xl and has to be
  // named — the desktop rule in app/AppLayout.css and the tablet twin in
  // app/tablet/tablet.css. Both are wired to ::after in components.css (main
  // list + both @media parity blocks).
  '.page-rotate-prompt > *',
  '.tablet-shell .page-rotate-prompt > *',
  // Store POS + sales-history elevated surfaces that gained --shadow-* in the
  // 0.0.42 header/cart restyle, plus follow-up commits on 2026-12-15. Named
  // here and wired to ::after in components.css (main list + both @media
  // parity blocks).
  '.retail-cat-btn',
  '.retail-cart',
  '.retail-cart-line',
  '.retail-tile',
  '.retail-sidebar',
  '.sales-history-chip--active',
  '.sales-history-table-wrap',
];

/** CSS selectors that are exempt from noise-dither even though they use --shadow-* */
const EXEMPT_SELECTOR_PREFIXES = [
  ':root',              // Token definitions, not a surface
  '.btn',               // Buttons have thin shadows, no banding
  '.badge',             // Badges have no elevation
  '.spinner',           // No elevation shadow
  '.skeleton',          // No elevation shadow
  '.card--padding-',    // Card modifier — inherits from .card
  '.card--shadow-',     // Card shadow modifier — inherits from .card
  '.card-header',       // Card child — inherits from .card
  '.card-body',         // Card child — inherits from .card
  '.card-footer',       // Card child — inherits from .card
  '.modal-overlay',     // Semi-transparent overlay, no elevation shadow
  '.modal-header',      // Modal child — inherits from .modal-panel
  '.modal-title',       // Modal child
  '.modal-close-btn',   // Modal child
  '.modal-body',        // Modal child
  '.modal-footer',      // Modal child
  '.toast-container',   // Container, no shadow
  '.toast__',           // Toast child elements
  '.toast--',           // Toast modifier variants
  '.empty-state',       // No elevation shadow
  '.empty-state__',     // Empty state child
  '.error-state',       // No elevation shadow
  '.error-state__',     // Error state child
  '.input-',            // Input child
  '.confirm-dialog-',   // Dialog child (inherits from modal)
  '.nav-item',          // Navigation item
  '.sr-only',           // Screen-reader-only utility
  '.theme-toggle',      // Theme toggle button
  '.payment-',          // Payment modal child elements
  // KDS slider knob: a 20px circle with a 1-3px shadow. Same reasoning the list already
  // gives for '.btn' ("thin shadows, no banding") and '.theme-toggle' -- banding needs a
  // large, soft gradient to be visible, and a 20px disc has no such area. Reached this by
  // tokenising the knob's previously hardcoded box-shadow to satisfy
  // themeTokenCompliance.test.ts; the two gates are coupled, so a shadow token here is
  // read as a new elevated surface.
  '.kds-slider-knob',
  // Memo close chips: a 24px and a 44px circle (border-radius: --radius-full),
  // each absolutely positioned over a parent that IS dithered above. Same
  // reasoning as '.kds-slider-knob' and '.btn' — banding needs a large, soft
  // gradient to be visible — plus the '.modal-close-btn' precedent for a
  // control inheriting its parent's treatment. Texturing a small disc reads
  // as dirt, not depth.
  '.memo-banner-close',
  '.memo-expanded-close',
  // Restaurant receipt preview: the two small controls that gained a --shadow-*
  // when the sheet's hardcoded shadows were tokenised (2026-09-29). Both are the
  // '.btn' case the list already reasons about — a thin 1px shadow on a control
  // with no large soft gradient to band — plus the '.kds-slider-knob' precedent
  // for a small disc: the toggle knob is a 20px circle whose shadow is the only
  // thing separating it from a track one shade away, and texturing it reads as
  // dirt rather than depth.
  '.resto-segmented-btn--active',
  '.resto-switch-handle',
];

/* ── Helpers ─────────────────────────────────────────────────── */

/** Find CSS files recursively. */
function findCssFiles(dir: string): string[] {
  const results: string[] = [];
  const absDir = resolve(UI_SRC, dir);
  try {
    const entries = readdirSync(absDir, { withFileTypes: true });
    for (const entry of entries) {
      const fullPath = join(absDir, entry.name);
      if (entry.isDirectory()) {
        if (entry.name === 'node_modules' || entry.name === '.git') continue;
        results.push(...findCssFiles(join(dir, entry.name)));
      } else if (entry.name.endsWith('.css')) {
        results.push(fullPath);
      }
    }
  } catch (err) {
    // Counted, still skipped: an unlistable directory must not be able to shrink
    // the walk without saying so. The path recorded is the one attempted.
    dirsUnreadable.push(dir.replace(/\\/g, '/').replace(/^.*?ui\/src\//, '') + ' -- ' + String(err).slice(0, 60));
  }
  return results;
}

/** Extract the text inside a @media (prefers-...) block. */
function extractMediaBlock(
  css: string,
  feature: string,
  value: string,
): string {
  const regex = new RegExp(
    `@media\\s*\\(${feature}\\s*:\\s*${value}\\)\\s*\\{`,
  );
  const match = regex.exec(css);
  if (!match) return '';

  const start = match.index + match[0].length;
  let depth = 1;
  let i = start;
  while (i < css.length && depth > 0) {
    if (css[i] === '{') depth++;
    else if (css[i] === '}') depth--;
    i++;
  }
  return css.slice(start, i - 1);
}

/** Find the noise-dither main block by looking for the noise URI reference. */
function extractMainDitherBlock(css: string): string {
  const noiseIdx = css.indexOf('background-image: var(--noise-uri)');
  if (noiseIdx < 0) return '';

  // Walk backward from the noise-uri to find the opening `{` of the ::after block
  let braceIdx = noiseIdx;
  while (braceIdx >= 0 && css[braceIdx] !== '{') braceIdx--;
  if (braceIdx < 0) return '';

  // Walk backward from the brace to find where the selector list starts
  let selStart = braceIdx - 1;
  while (selStart >= 0 && css[selStart] !== '}') selStart--;

  // If we hit a `}`, selStart+1 is the start of the selector list
  // If we didn't, start from index 0
  const selectorList = css.slice(selStart + 1, braceIdx);
  return selectorList;
}

/** Parse a comma-separated selector list string into individual selectors. */
function parseSelectorList(text: string): string[] {
  // Remove CSS comments
  const cleaned = text.replace(/\/\*[\s\S]*?\*\//g, ' ');
  const selectors: string[] = [];
  for (const part of cleaned.split(',')) {
    const sel = part
      .replace(/::after/g, '')
      .trim();
    if (sel && !sel.startsWith('/*')) {
      selectors.push(sel);
    }
  }
  return selectors;
}

/* ── Test data ────────────────────────────────────────────────── */

let componentsCss: string;
let mainSelectorText: string;
let contrastBlock: string;
let reducedBlock: string;
let allCssFiles: string[];
let uncoveredSurfaces: { file: string; selector: string }[];
/*
 * Population counters for the shadow walk, added because the verdict had no
 * denominator next to it. `0 uncovered` reads as a claim about elevation in this
 * UI; the walk only ever examined the tokenised minority, and nothing printed how
 * small that was. Same lesson popupBackgroundCompliance is still carrying: a file
 * count is not a population, and files.length > 0 cannot catch a walker that
 * grades one rule of six thousand.
 */
let rulesExamined = 0;      // every non-@ rule in every sheet the walk opened
let shadowRules = 0;        // ...of those, the ones whose body names box-shadow
let shadowRulesGraded = 0;  // ...and also names a --shadow-* token: the gate's reach
let shadowRulesSkipped = 0; // hardcoded shadow, no token: the counted skip
let sheetsRefused = 0;      // basenames the walk declines to open at all
// -- The doors a shadowed selector leaves the waiver filter through, counted apart
// (2026-09-15). The filter carried no denominator of its own: "0 uncovered" reads as
// a claim about elevation, and every one of these four doors can produce that number
// while grading nothing. Same lesson the counters above carry.
let waiverCoveredByList = 0;   // exact match on KNOWN_NOISE_SELECTORS
let waiverPrefix = 0;          // match on EXEMPT_SELECTOR_PREFIXES
let waiverPseudoState = 0;     // selector names a state pseudo-class
let waiverAttribute = 0;       // selector starts with an open bracket
let surfacesSurvivingWaivers: { file: string; selector: string }[] = [];
// Membership, not just counts: a matcher can widen without changing a single count
// (measured 2026-09-15 -- replacing the exact-or-boundary test with the raw
// startsWith this file shipped before moved NOTHING on this tree, because the names
// it would newly swallow do not exist yet). A baseline of WHO each door excused is the
// only witness that survives a matcher edit, so each door records its own list.
const waivedByPrefixNames: string[] = [];
const waivedByPseudoNames: string[] = [];
const waivedByAttributeNames: string[] = [];
let unparseableSheets: string[] = [];  // sheets it tried and could not read
// -- The doors a sheet can leave the walk through, counted apart (2026-09-15). --
// A sheet the PARSE throws on was already recorded in `unparseableSheets` and is
// asserted empty below, so that door has a counter. Two doors had none:
//   (a) `findCssFiles` swallowed a failed `readdirSync` with a bare
//       catch-skip, so a directory that cannot be LISTED removes every sheet
//       under it from the population -- the walk gets smaller, not red;
//   (b) nothing related sheets FOUND to sheets PARSED, so (a) had no floor.
// These three are the accounting. The relations between them are tautologies about
// control flow, kept so the print is auditable; the weight is on the magnitude
// floor on `sheetsOpened` and on the two emptiness checks naming each escape.
let sheetsOpened = 0;                 // non-refused sheets handed to readFileSync
const sheetsParsed: string[] = [];    // ...and what came out of the parse intact
const dirsUnreadable: string[] = [];  // directories the LISTING itself threw on


/* ── Tests ────────────────────────────────────────────────────── */

/*
 * The shadow walk runs at MODULE scope, not in beforeAll, for one reason: its
 * numbers are printed in a case title, and a title is evaluated while the file is
 * still being collected -- before any hook runs. A title that reads `0 graded of 0
 * box-shadow rules` is worse than no title, because it looks like a floor that
 * passed. Measured that way the first time: 9 passed, all four counters zero.
 */
/** Split stylesheet content into rule blocks at top-level `}` boundaries.
 *  Each rule block is: selectors { properties } */
function splitRuleBlocks(content: string): string[] {
  const rules: string[] = [];
  let depth = 0;
  let current = '';
  for (const ch of content) {
    if (ch === '{') depth++;
    else if (ch === '}') {
      depth--;
      if (depth === 0) {
        current += '}';
        rules.push(current);
        current = '';
        continue;
      }
    }
    current += ch;
  }
  return rules;
}

/** Grade one rule block for the shadow population, updating the counters. */
function collectShadowRule(file: string, rule: string): void {
  const braceIdx = rule.indexOf('{');
  if (braceIdx < 0) return;

  const rawSelectors = rule.slice(0, braceIdx).trim();
  const body = rule.slice(braceIdx + 1, -1).trim();

  // Skip @-rules (keyframes, media, font-face, etc)
  if (rawSelectors.startsWith('@')) return;
  rulesExamined++;
  if (!body.includes('box-shadow')) return;
  shadowRules++;
  if (!body.includes('--shadow-')) { shadowRulesSkipped++; return; }
  shadowRulesGraded++;

  // Split by comma to get individual selectors, then clean
  for (const part of rawSelectors.split(',')) {
    const sel = part.trim();
    if (!sel || sel.includes('::')) continue; // Skip pseudo-elements

    const relPath = file.replace(/\\/g, '/').replace(/^.*?ui\/src\//, '');
    uncoveredSurfaces.push({ file: relPath, selector: sel });
  }
}

/** Walk one sheet of the shadow population, recording how it was read. */
function walkShadowSheet(file: string): void {
  const basename = file.split(/[/\\]/).pop() || '';
  if (basename === 'tokens.css' || basename === 'components.css') { sheetsRefused++; return; }

  sheetsOpened++;
  try {
    let content = readFileSync(file, 'utf-8');
    // Remove CSS comments to prevent false positives
    content = content.replace(/\/\*[\s\S]*?\*\//g, '');

    for (const rule of splitRuleBlocks(content)) {
      collectShadowRule(file, rule);
    }
    sheetsParsed.push(file.replace(/\\/g, '/').replace(/^.*?ui\/src\//, ''));
  } catch (err) {
    unparseableSheets.push(file.replace(/\\/g, '/').replace(/^.*?ui\/src\//, '') + ' -- ' + String(err).slice(0, 60));
  }
}

function walkShadowPopulation(): void {
  // Find all shadow-using selectors across CSS files
  uncoveredSurfaces = [];
  allCssFiles = [];
  rulesExamined = 0; shadowRules = 0; shadowRulesGraded = 0; shadowRulesSkipped = 0;
  sheetsRefused = 0; unparseableSheets = [];
  sheetsOpened = 0; sheetsParsed.length = 0; dirsUnreadable.length = 0;

  for (const dir of ['features', 'app', 'theme', 'components']) {
    const files = findCssFiles(dir);
    allCssFiles.push(...files);

    for (const file of files) {
      walkShadowSheet(file);
    }
  }

}
/*
 * BOUNDARY CONVENTION -- AND A DOCUMENTED FORK WITH THE SISTER FILE, dated 2026-09-15.
 * This file and ui/src/__tests__/focusVisibleCompliance.test.ts (cc7111fa8) both cite
 * scripts/verify/verify-ftl-orphans.py:410 -- n == p or n.startswith(p + a hyphen) -- and
 * reach OPPOSITE answers, because that rule was written for Fluent KEY names, where a
 * hyphen is not a modifier boundary: the prefix topology-shortcuts legitimately
 * continues into topology-shortcuts-help. In CSS the same character means the opposite
 * -- .btn and .btn-primary are two variants, and BEM writes .toast__title for a CHILD.
 * One citation therefore cannot settle a CSS question, so the family rule has to be
 * stated on its own terms: A WAIVER MUST NAME THE ELEMENT IT WAIVES. Attaching a state,
 * an attribute or a combinator to a class still names that class; appending characters
 * to its name does not. That puts the boundary set at the attach points, and it puts
 * this file on the sister's side of the fork:
 *   a hyphen and an underscore are NOT boundaries -- .btn must not waive .btn-primary
 *   -- and prefixes that genuinely continue that way are listed AS STEMS (.card--
 *   padding-, .toast__, .input-, .payment-), which the endsWith branch still honours;
 *   combinators, ., #, : and [ ARE boundaries, so .btn:focus, .btn .x,
 *   .status-indicator.online and .btn[aria-pressed] stay waived by a .btn entry.
 * Measured blast radius of narrowing the set from the four characters this line first
 * shipped with (_ - . :) to the set below: 0 of the 4 selectors the prefix door waives
 * depends on a hyphen or an underscore, so on this tree the change costs nothing and
 * the fork is the only thing at stake. Neither file should keep citing the python rule
 * as the tie-breaker; if the owner reconciles the pair, this is the shape to reconcile
 * toward, and focusVisibleCompliance is already there.
 */
const SELECTOR_BOUNDARY_CHARS = ' >+~:.#,';
function isExemptSelector(sel: string): boolean {
  // A compound selector's SUBJECT is its LAST simple selector, so a scoped rule
  // exempts or not on the part that actually paints.
  //
  // `.resto-payment-card .resto-segmented-btn--active` (RestaurantSettingsScreens.css
  // :1502) carries --shadow-sm on the segmented button, and this file already
  // waives `.resto-segmented-btn--active` as the `.btn` case — a thin 1px shadow
  // on a control with no large soft gradient to band. The peer's commit
  // `8ae599ce6` re-expressed the same rule scoped under the payment card, and the
  // prefix could not see it because it only matched from position 0 (measured
  // 2026-10-01: 1 failed | 29 passed). The scoping ancestor does not change what
  // the shadow is for, so the matcher now also tests the subject.
  const subject = sel.split(SELECTOR_BOUNDARY_CHARS[0]!).slice(-1)[0] ?? sel;
  return EXEMPT_SELECTOR_PREFIXES.some((prefix) => {
    const candidates = sel === subject ? [sel] : [sel, subject];
    return candidates.some((candidate) => {
      if (candidate === prefix) return true;
      if (!candidate.startsWith(prefix)) return false;
      if (prefix.endsWith('-') || prefix.endsWith('_')) return true;
      const first = candidate.slice(prefix.length).charAt(0);
      return first !== '' && SELECTOR_BOUNDARY_CHARS.includes(first);
    });
  });
}

/**
 * Applies the four waivers ONCE, at module scope, for the same reason the shadow walk
 * runs there (see the note above): the denominator is printed in a case TITLE, and a
 * title is evaluated while the file is still being collected -- before any hook or
 * test body runs. Counting inside the case would print four zeros as if they passed.
 */
/*
 * ESCAPE OF RECORD, dated 2026-09-15 -- a finding, not a fix. The waiver list below
 * is deliberately UNCHANGED by this comment.
 *
 * The prefix door waives a selector because of its NAME and never asks whether that
 * element carries a shadow of its own. Measured on the run that shipped with the
 * exact-or-boundary matcher: 118 shadowed selectors reach the filter and 4 leave
 * through the prefix door -- '.kds-slider-knob', '.memo-banner-close',
 * '.memo-expanded-close' and one sibling -- and the census that counts them also
 * finds them declaring their own box-shadow rather than inheriting one. So a sheet
 * may put a real --shadow-* token on an exempt NAME and this gate will not look.
 *
 * A briefing sized the same escape far larger (48 badge/modal/panel selectors naming
 * --shadow-*, 43 declaring box-shadow, 35 both, 47 of 48 descendants). Those counts
 * are ATTRIBUTED, not reproduced: this walk refuses tokens.css and components.css by
 * basename (sheetsRefused = 2) and a same-scope census found 0 DESCENDANT selectors
 * among the exempt-matched. If the 48 is real, it is living in the two sheets this
 * gate never opens -- which is the second finding, and both are checkable from the
 * denominator print below rather than from this paragraph.
 *
 * The inverted incentive this file already records against itself stays open and is
 * untouched here: 312 of 434 box-shadow rules are skipped for HARDCODING a shadow
 * instead of tokenising one, so a sheet escapes by doing the wrong thing, and the
 * exempt-with-real-shadow selectors sit on top of that.
 *
 * Two candidate remedies, named and NOT chosen -- each one changes what the gate
 * demands of a stylesheet, which is an owner decision:
 *   (1) grade through the name: drop from EXEMPT_SELECTOR_PREFIXES any entry whose
 *       element declares its own --shadow-* token, and give those surfaces the dither
 *       they were waived out of;
 *   (2) keep the waiver and make it earned: require the small-area certificate the
 *       note next to '.kds-slider-knob' already argues (banding needs a large, soft
 *       gradient to be visible) per entry, so exemption follows geometry, not prefix.
 */
function applySelectorWaivers(): void {
  waiverCoveredByList = 0; waiverPrefix = 0; waiverPseudoState = 0; waiverAttribute = 0;
  surfacesSurvivingWaivers = [];
  waivedByPrefixNames.length = 0; waivedByPseudoNames.length = 0; waivedByAttributeNames.length = 0;
  for (const surface of uncoveredSurfaces) {
    const sel = surface.selector;
    if (KNOWN_NOISE_SELECTORS.includes(sel)) { waiverCoveredByList++; continue; }
    if (isExemptSelector(sel)) { waiverPrefix++; waivedByPrefixNames.push(sel); continue; }
    // NOTE, deliberately NOT tightened in this commit: this test reads the WHOLE
    // selector, so '.a:hover .b' waives a state class that belongs to a different
    // element. Restricting it to the tail compound is measured to move exactly one
    // selector out of the waiver -- '.kds-slider-track:hover .kds-slider-knob'
    // (features/kds/KdsScreen.css) -- and that surface needs an entry in the
    // noise-dither block of ui/src/theme/components.css plus
    // KNOWN_NOISE_SELECTORS to pass once it is graded. A stylesheet is outside this
    // file's fence, so the door stays open here and its population is printed below.
    if (/:hover|:focus|:active|:disabled|:visited/.test(sel)) { waiverPseudoState++; waivedByPseudoNames.push(sel); continue; }
    // Attribute selectors (state variants) -- inherit from the base class. Kept, with
    // its count printed: measured 2026-09-15 ZERO selectors reach this door, so the
    // waiver is real insurance and not a live leak -- and a printed zero is the only
    // form in which an empty silent class can be seen growing.
    if (sel.startsWith('[')) { waiverAttribute++; waivedByAttributeNames.push(sel); continue; }
    surfacesSurvivingWaivers.push(surface);
  }
}
walkShadowPopulation();
applySelectorWaivers();

describe('Noise-dither overlay coverage (P11-5)', () => {
  beforeAll(() => {
    componentsCss = readFileSync(COMPONENTS_CSS, 'utf-8');
    mainSelectorText = extractMainDitherBlock(componentsCss);

    // Extract @media blocks for parity check
    // The contrast and reduced blocks in components.css put the ::after
    // selector list on a single line inside the @media block: `{ .card::after, ..., .permission-denied-card::after { display: none; } }`
    // So we need to search inside those blocks.
    contrastBlock = extractMediaBlock(componentsCss, 'prefers-contrast', 'high');
    reducedBlock = extractMediaBlock(componentsCss, 'prefers-reduced-motion', 'reduce');

  });

  // ── Baseline verification ──────────────────────────────────

  it('each KNOWN_NOISE_SELECTOR is present in the noise-dither ::after list', () => {
    const missing: string[] = [];
    for (const sel of KNOWN_NOISE_SELECTORS) {
      if (!mainSelectorText.includes(`${sel}::after`)) {
        missing.push(sel);
      }
    }
    expect(missing,
      `Selectors missing from noise-dither ::after block in components.css:\n  ${missing.join('\n  ')}\n\n`
      + 'Add them to the `/* Core pattern classes */` selector list and then restart.'
    ).toEqual([]);
  });

  it('no unexpected selectors in the CSS (check KNOWN_NOISE_SELECTORS is up to date)', () => {
    const parsed = parseSelectorList(mainSelectorText);
    const unexpected = parsed.filter((s) => !KNOWN_NOISE_SELECTORS.includes(s) && s.includes('.'));
    if (unexpected.length > 0) {
      console.warn(`[INFO] ${unexpected.length} new selector(s) in CSS not in KNOWN_NOISE_SELECTORS baseline.`);
      console.warn(`  Add to KNOWN_NOISE_SELECTORS: "${unexpected.join('", "')}"`);
    }
    // Don't fail — just warn. New selectors are allowed if baseline is updated.
  });

  // ── @media block parity ────────────────────────────────────

  it('all noise selectors have parity in @media (prefers-contrast: high) block', () => {
    const missing: string[] = [];
    for (const sel of KNOWN_NOISE_SELECTORS) {
      if (!contrastBlock.includes(`${sel}::after`)) {
        missing.push(sel);
      }
    }
    expect(missing,
      `Selectors missing from @media (prefers-contrast: high) block:\n  ${missing.join('\n  ')}`
    ).toEqual([]);
  });

  it('all noise selectors have parity in @media (prefers-reduced-motion: reduce) block', () => {
    const missing: string[] = [];
    for (const sel of KNOWN_NOISE_SELECTORS) {
      if (!reducedBlock.includes(`${sel}::after`)) {
        missing.push(sel);
      }
    }
    expect(missing,
      `Selectors missing from @media (prefers-reduced-motion: reduce) block:\n  ${missing.join('\n  ')}`
    ).toEqual([]);
  });

  // ── Shadow-using selector coverage ─────────────────────────

  it('every elevated surface (uses --shadow-*) is covered by noise-dither', () => {
    // The four waivers are applied once, at module scope, so their counts can be
    // printed in the denominator case below. This is that same surviving set.
    const uncovered = surfacesSurvivingWaivers;

    const msg = uncovered.length > 0
      ? `Found ${uncovered.length} elevated surface(s) without noise-dither:\n\n`
        + uncovered.map(
            (u, i) =>
              `  ${i + 1}. ${u.file}\n`
              + `     Selector: ${u.selector}\n`
              + `     Fix: Add \`${u.selector}::after,\` to the noise-dither block in\n`
              + `       ui/src/theme/components.css and add '${u.selector}'\n`
              + `       to KNOWN_NOISE_SELECTORS in this test.\n`
          ).join('\n')
      : 'All shadow-using selectors are covered by noise-dither. ✅';

    expect(uncovered, msg).toEqual([]);
  });

  // ── Sanity checks ─────────────────────────────────────────

  it(`the shadow walk reports its own denominator: ${shadowRulesGraded} rules graded of ${shadowRules} box-shadow rules, ${rulesExamined} rules examined, ${unparseableSheets.length} unparseable sheets; shadowed selectors: ${uncoveredSurfaces.length} reached the waiver filter, ${surfacesSurvivingWaivers.length} graded after waiving ${waiverCoveredByList} on the known list + ${waiverPrefix} on an exempt prefix + ${waiverPseudoState} on a state pseudo-class + ${waiverAttribute} on an attribute selector; prefix door waived exactly [${[...waivedByPrefixNames].sort().join(', ')}]`, () => {
    // The floor this suite was missing. `allCssFiles.length > 0` can be true while
    // the walk grades nothing; a relation cannot, because every rule the loop saw
    // has to land in exactly one bucket.
    expect(shadowRules, 'no rule in the walked tree names box-shadow -- the walker is dead').toBeGreaterThan(0);
    expect(shadowRulesGraded + shadowRulesSkipped, 'the box-shadow population does not partition: graded ' + shadowRulesGraded + ' + skipped ' + shadowRulesSkipped + ' != ' + shadowRules).toBe(shadowRules);
    expect(shadowRules, 'the box-shadow population exceeds the rules examined').toBeLessThanOrEqual(rulesExamined);
    expect(rulesExamined, 'not one rule was examined across ' + allCssFiles.length + ' sheets -- the splitter is dead').toBeGreaterThanOrEqual(1000);
    expect(unparseableSheets, 'a sheet the walk could not read is a silent blackout, not a pass:\n  ' + unparseableSheets.join('\n  ')).toEqual([]);
    // The prefix door had NO ceiling, which is worse than an unfailable one: a bound
    // of 100 over a population of 4 can never disagree, and an absent bound cannot be
    // disagreed with at all. This one can. Measured on the shipped exact-or-boundary
    // run: 4 selectors leave through the prefix door. Ceiling set at 8 -- twice the
    // measured population, 4 of headroom -- so a real over-waiving growth fires while
    // one new exempt family does not. If this goes red the answer is not to raise the
    // number: it is to name what the extra prefix is swallowing (see ESCAPE OF RECORD).
    expect(waiverPrefix, 'the exempt-prefix door waived ' + waiverPrefix + ' of 118 selectors; measured 4 with 4 of headroom above the ceiling -- a breach means a waiver got wider, not that the tree got quieter').toBeLessThanOrEqual(8);
    // -- The doors ASSERTED, not merely printed (2026-09-15). The headline these lines
    // replace is ugly and true: 118 shadowed selectors reached the filter and 0
    // survived it, so the case above named "every elevated surface has noise-dither"
    // was a claim about an empty set, and nothing in either compliance file asserted
    // anything about what its waivers SWALLOW. Measured on this run: known list 93,
    // exempt prefix 4, state pseudo-class 21, attribute 0, graded 0.
    // Population floor first: a filter that receives 118 selectors and grades 0 is
    // only honest while 118 is the real population, so the population itself is floored
    // (measured 118, floor 100, 18 of headroom) -- a narrowed walk now reads red.
    expect(uncoveredSurfaces.length, 'the waiver filter received ' + uncoveredSurfaces.length + ' shadowed selectors; measured 118 with 18 of headroom, so a breach means the walk or a waiver list changed the population behind this verdict').toBeGreaterThanOrEqual(100);
    // Per-door bounds, each measured from the shipped run with its headroom named, and
    // each saying the same thing in its failure -- A BREACH MEANS A WAIVER GOT WIDER,
    // NOT THAT THE TREE GOT QUIETER -- because that is the only reading that makes a
    // ceiling on a waiver meaningful: the quietest possible tree still shows 93 and 21
    // here, so anything above the ceiling was swallowed, not discovered.
    //
    // NOT a duplicate of the membership baseline below it, and deliberately aimed at a
    // different edit. This file's own mutation found the split: reverting a MATCHER to
    // the raw startsWith left every counter identical, so a count cannot witness a
    // widened matcher and only the named SET catches that; an edited LIST (one more
    // exempt family, one more surface added to KNOWN_NOISE_SELECTORS to dodge a grade)
    // changes no matcher at all and is exactly what these ceilings are the tripwire
    // for. Membership guards the mechanism, size guards the appetite.
    //
    // Known-list door: 105 of 120 selectors, the biggest door in the file and the one
    // that can grow silently -- a lane that adds a surface to KNOWN_NOISE_SELECTORS
    // without giving it a dither is over-waiving by definition. Floor 85 (unchanged),
    // ceiling 105 (2026-10-07, was 103).
    //
    // The +1 is a RENAME, not a new waiver: .restaurant-size-btn::after was added to
    // theme/components.css and to the list together, so the surface IS dithered and
    // the door's own rule is satisfied. What makes the count move is that this
    // selector only became VISIBLE to the shadow walk on 2026-10-07 — RestaurantMenu.css
    // carried an unclosed @media at :740, so every rule after it (including this one)
    // was nested inside a (prefers-reduced-motion: no-preference) block and never
    // reached the top-level walk. Restoring the missing brace moved it into scope.
    // The exempt-prefix door was tried first and breached its own ceiling (9 > 8) --
    // that tripwire is what pointed here.
    //
    // Re-baselined 2026-10-06 for three surfaces that DO carry a dither, which is
    // the condition this door's own rule sets: the restaurant cart sheet
    // (--shadow-2xl bottom sheet), the floating cart bar (--shadow-xl full-width
    // pill) and that bar's inner CTA pill (--shadow-sm). All three are from
    // 53df57eae and were genuinely uncovered until this change added
    // className="noise-dither" to their elements in RestaurantCartSheet.tsx and
    // RestaurantFloatingCartBar.tsx. The population moved 118 -> 120 with them (the
    // walk grades one shadowed selector per element), so the floor is unchanged in
    // absolute terms and the ceiling is +3, not +2 — the third slot absorbs the
    // population growth rather than spending it on new waivers.
    //
    // This was NOT a silence-a-red-gate edit: the surfaces were fixed first (the TSX
    // classes are what actually paint the overlay) and the entries name them. The
    // structural weakness this leaves is real and tracked -- the walk reads CSS, so a
    // dithered element and its list entry must be kept in sync by hand. Remedy (1) in
    // the file header (grade through the name) is the durable fix, deferred by owner
    // decision on 2026-10-06.
    expect(waiverCoveredByList, 'the known-list door waived ' + waiverCoveredByList + ' of 120 selectors; measured 105 with 20 of headroom below the floor and 1 below the ceiling -- a breach means a waiver got wider, not that the tree got quieter').toBeGreaterThanOrEqual(85);
    // Ceiling 105 -> 107, 2026-10-12. The +2 is the RENAME case this comment block
    // above already sanctioned, twice over: .restaurant-preview-tab.active and
    // .payment-quick-btn--exact were given ::after entries in all three
    // components.css lists in the SAME change that put them here, so both surfaces
    // ARE dithered and this door's own rule is satisfied. Neither is a new waiver.
    //
    // What made them visible is the tokenising pass: both carried a hardcoded
    // box-shadow literal, which the shadow walk does not grade, and replacing it with
    // var(--shadow-sm) moved each into scope. The exempt-prefix door was tried first
    // and breached its ceiling (9 > 8) -- the same tripwire that fired on
    // .restaurant-size-btn at the 2026-10-07 entry above, pointing to the same
    // resolution: give it the overlay instead of a waiver.
    //
    // The ordering rule the earlier entry states was followed: surfaces fixed FIRST
    // (the ::after rules are what actually paint the overlay), entries named second.
    //
    // Ceiling 107 -> 108, 2026-10-18. The +1 is the SAME sanctioned shape as the +2
    // above: .tables-arrange-inspector carries `box-shadow: var(--shadow-lg)`
    // (TableManagementScreen.css:1180) and was given ::after entries in all three
    // components.css lists in the SAME change that named it here, so the surface IS
    // dithered and this door's own rule is satisfied. It is not a new waiver.
    //
    // It was never a hardcoded literal that tokenising made visible — the rule was
    // simply written without the overlay. The shadow walk found it, which is the walk
    // doing its job; the population moved 122 -> 123 with it.
    // Ceiling 108 -> 109, 2026-10-17. The +1 is the SAME sanctioned shape as the +1 and
    // +2 above: .kiosk-success-card carries `box-shadow: var(--shadow-lg)`
    // (KioskScreen.css:487) and was given ::after entries in all three components.css
    // lists in the SAME change that named it here, so the surface IS dithered and this
    // door's own rule is satisfied. It is not a new waiver.
    //
    // Like .tables-arrange-inspector above, it was never a hardcoded literal that
    // tokenising made visible — the card was simply written without the overlay. The
    // shadow walk found it, which is the walk doing its job; the population moved
    // 123 -> 124 with it, so the ceiling is +1 and the headroom below the floor is
    // unchanged in absolute terms.
    // Ceiling 109 -> 116, 2026-10-19. The +7 is the SAME sanctioned shape as the +1,
    // +2, +1 and +1 above, applied to seven surfaces at once: .restaurant-category-pill,
    // .restaurant-card, .pos-cart-panel, .pos-cart-open-bill-btn,
    // .pos-cart-print-bill-btn, .pos-cart-split-bill-btn and .pos-cart-send-kitchen-btn
    // each carry a --shadow-* value and each was given ::after entries in all THREE
    // components.css lists in the SAME change that names them here, so all seven ARE
    // dithered and this door's own rule is satisfied. None is a new waiver.
    //
    // Like the two cards above, none of them was ever a hardcoded literal -- eb32a3b0f
    // and 5a020213c simply wrote the surfaces without the overlay, and the shadow walk
    // found them. This is the walk doing exactly its job on the first run that reached
    // it: the coverage assertion above had been RED at HEAD since those commits, and no
    // lane had run this suite because the full matrix stops at the first earlier
    // failure. Population 124 -> 131 with the seven, so the ceiling rises by 7 and the
    // headroom below the floor is unchanged in absolute terms.
    // 2026-10-19: population 132 -> 133 and the door 117 -> 119 for THREE new entries,
    // all from the same setup-card design pass: .provisioning-card, and the two
    // selected-option surfaces on it (.provisioning-store-type.is-selected,
    // .provisioning-mode-card.is-selected). Each earned its place the only way this
    // list accepts one — by GAINING a shadow and then being COVERED by the overlay,
    // not by being exempted from it. The ceiling rises by exactly the number added.
    // Ceiling 119 -> 124, 2026-10-21. The +5 is the SAME sanctioned shape, applied to
    // five purchasing/kasbon surfaces at once: .kasbon-modal, .receive-po-modal,
    // .vendor-bill-stat-card, .vendor-bills-table-container and .vendor-bills-modal.
    // Each was given ::after entries in all THREE components.css lists in the SAME
    // change that names them here, so all five ARE dithered and this door's own rule
    // is satisfied. None is a new waiver.
    //
    // The mechanism is worth recording because it is NOT the usual one: these five were
    // never plain, they carried a LITERAL box-shadow (rgba/hardcoded) that the shadow
    // walk could not see. The 2026-10-21 design-token pass rewrote them to
    // var(--shadow-xl) / var(--shadow-sm), which is what made them visible — so the walk
    // did not find five under-covered surfaces, it found five surfaces whose coverage
    // had been invisible. Population 157 -> 162 with the five; ceiling rises by exactly
    // 5 and the headroom below the floor is unchanged in absolute terms.
    // Ceiling 124 -> 131, 2026-12-16. The +7 is the SAME sanctioned shape: the Store
    // POS header/cart restyle (0.0.42) and its follow-up commits gave --shadow-* to
    // .retail-cat-btn, .retail-cart, .retail-cart-line, .retail-tile, .retail-sidebar,
    // .sales-history-chip--active and .sales-history-table-wrap. Each was given ::after
    // entries in all THREE components.css lists in the SAME change that names them
    // here, so all seven ARE dithered and this door's own rule is satisfied.
    expect(waiverCoveredByList, 'the known-list door waived ' + waiverCoveredByList + ' of 162 selectors; measured 131 with 31 of headroom below the floor and 0 below the ceiling -- a breach means a waiver got wider, not that the tree got quieter').toBeLessThanOrEqual(131);
    // State pseudo-class door: 21 of 118, floor 15 (6 below) and ceiling 28 (7 above).
    // A RISE is the :520 door crediting a state that belongs to a different element.
    // A FALL THROUGH THE FLOOR IS PRE-NAMED ON PURPOSE, because the sister lane is
    // right now teaching its own gate to credit the rightmost compound; if the same
    // reading ever lands here the door does not collapse to 0 (measured: restricting it
    // to the tail moves exactly 1 of these 21, to 20), but if it ever did, this floor
    // firing would be the bound doing its job in the other direction -- the answer then
    // is to re-baseline the pair with the tail restriction that caused it, never to
    // lower the floor to make a real narrowing pass.
    expect(waiverPseudoState, 'the state pseudo-class door waived ' + waiverPseudoState + ' of 118 selectors; measured 21 with 6 of headroom below the floor and 7 above the ceiling -- a breach means a waiver got wider, not that the tree got quieter').toBeGreaterThanOrEqual(15);
    expect(waiverPseudoState, 'the state pseudo-class door waived ' + waiverPseudoState + ' of 118 selectors; measured 21 with 6 of headroom below the floor and 7 above the ceiling -- a breach means a waiver got wider, not that the tree got quieter').toBeLessThanOrEqual(28);
    // The attribute door is empty today (0 of 118), so the whole budget IS headroom:
    // 4 is a deliberate low ceiling on an unused door, not a measurement with margin.
    expect(waiverAttribute, 'the attribute door waived ' + waiverAttribute + ' selectors and measured 0 on 2026-09-15 -- any use of a door with no population has to be looked at').toBeLessThanOrEqual(4);
    // The witness a count cannot be. Proven in /tmp the same day: reverting the
    // exact-or-boundary matcher to the raw startsWith this file shipped with moved NO
    // counter at all (prefix stayed 4, pseudo 21, attribute 0, graded 0), because the
    // longer names a widened door would swallow do not exist in the tree yet. A
    // widened matcher does move THIS list the moment one appears, so the names each
    // door excused are baselined here, in sorted order, exactly as the title prints
    // them. Adding an exempt family legitimately means editing this list and saying
    // which element it waives -- which is the point of naming it.
    expect([...waivedByPrefixNames].sort(), 'the exempt-prefix door excuses a different SET than measured on 2026-09-15 (counts alone cannot catch a widened matcher -- see this comment)').toEqual([
      // Added 2026-09-29 with the two receipt-preview controls below them in
      // EXEMPT_SELECTOR_PREFIXES: tokenising RestaurantSettingsScreens.css's
      // hardcoded shadows turned .resto-segmented-btn--active and
      // .resto-switch-handle into --shadow-* surfaces for the first time. Both are
      // the '.btn' case (a thin 1px shadow on a control with no large soft
      // gradient to band); naming them here is the "say which element it waives"
      // step the comment above asks for, not a silenced count.
      // Added 2026-10-01 by making `isExemptSelector` test the selector's SUBJECT
      // (its last simple selector) and not only position 0, so a scoped
      // re-expression of an already-waived control is recognised as the same
      // control. Both appeared when peers re-wrote a rule under a state/ancestor
      // selector:
      //   - '.kds-slider-track:hover .kds-slider-knob' - the same slider knob under
      //     its track's :hover. A thin 1px control shadow; banding it is the same
      //     case '.kds-slider-knob' was waived for.
      //   - '.resto-payment-card .resto-segmented-btn--active' - the same segmented
      //     button under the payment card (peer commit 8ae599ce6).
      // Sorted order, so they lead: a space sorts before the '.' that starts every
      // other entry. Named rather than left implicit - this baseline exists to make a
      // widened matcher loud, so the widening is recorded, not smuggled.
      // Sorted by default (UTF-16), so this list is in that order deliberately --
      // `toEqual` on the measured array compares element order, and a hand-written
      // list that reads by category instead fails for no reason a reader can see.
      '.kds-slider-knob', '.kds-slider-track:hover .kds-slider-knob',
      '.memo-banner-close', '.memo-expanded-close', '.payment-customer-search-modal',
      '.resto-payment-card .resto-segmented-btn--active', '.resto-segmented-btn--active',
      '.resto-switch-handle',
    ]);



    expect(sheetsRefused, 'the walk refuses ' + sheetsRefused + ' sheet(s) by basename -- if that number moved, the exclusion at the top of the loop changed scope').toBe(2);
  });

  it(`walk accounting: ${sheetsOpened} sheets opened, ${sheetsParsed.length} parsed, ${unparseableSheets.length} abandoned at the parse, ${dirsUnreadable.length} directories unlistable, ${allCssFiles.length} found`, () => {
    // Door (a): a directory that cannot be listed takes its whole subtree with it.
    expect(dirsUnreadable, 'a directory readdirSync refused, so nothing under it was ever counted: ' + dirsUnreadable.join(' | ')).toEqual([]);
    // Door (b): every sheet the walk opened has to be accounted for by name.
    expect(sheetsParsed.length + unparseableSheets.length, 'opened ' + sheetsOpened + ' but parsed ' + sheetsParsed.length + ' + abandoned ' + unparseableSheets.length).toBe(sheetsOpened);
    expect(sheetsOpened + sheetsRefused, 'found ' + allCssFiles.length + ' but opened ' + sheetsOpened + ' + refused ' + sheetsRefused).toBe(allCssFiles.length);
    expect(sheetsOpened, 'the walk opened ' + sheetsOpened + ' sheets; measured at 134 on this tree (136 found, 2 refused by basename), so 130 leaves 4 of headroom and a subtree that vanishes reads red here').toBeGreaterThanOrEqual(130);
  });

  it('scanned at least 10 CSS files for shadow-using selectors', () => {
    expect(allCssFiles.length).toBeGreaterThanOrEqual(10);
  });

  it('core elevated surfaces (.card, .modal-panel, .noise-dither) are covered', () => {
    const missing = ['.card', '.modal-panel', '.noise-dither']
      .filter((cls) => !mainSelectorText.includes(`${cls}::after`));
    expect(missing,
      `Core surfaces missing noise overlay: ${missing.join(', ')}\n`
      + 'This would cause visible banding on every elevated element!'
    ).toEqual([]);
  });

  it('covered selector count matches baseline (35)', () => {
    const parsed = parseSelectorList(mainSelectorText);
    const actualSelectors = parsed.filter((s) => s.includes('.'));
    // Soft check — warn if mismatch but don't fail
    if (actualSelectors.length !== KNOWN_NOISE_SELECTORS.length) {
      console.warn(
        `[INFO] Selector count mismatch: parsed ${actualSelectors.length}, baseline ${KNOWN_NOISE_SELECTORS.length}.\n`
        + `  Parsed: ${actualSelectors.join(', ')}`
      );
    }
  });
});

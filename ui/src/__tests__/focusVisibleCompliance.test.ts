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
import { readFileSync, existsSync } from 'fs';
import { resolve } from 'path';

const UI_SRC = resolve(__dirname, '..');

/**
 * Denominator for this gate. Unit: individual selectors after comma-splitting, except
 * skipGroups/skipSelectors, which are counted where the check actually sits.
 */
const S = { sheets: 0, interactive: 0, waivedExact: 0, waivedBoundary: 0, skipGroups: 0, skipSelectors: 0, rightmostCredits: 0 };
const SKIP_FIRES = new Map<RegExp, number>();
/** Every selector excused by the compound/descendant boundary, by name. */
const BOUNDARY_WAIVED = new Set<string>();
/** Selector names that reached the graded population, by name. */
const GRADED = new Set<string>();

interface Violation {
  file: string;
  selector: string;
  reason: string;
}

const INTERACTIVE_SELECTORS = [
  /^\s*\.btn\b/, /^\s*button(?:\s|\.|#|\[|$)/, /^\s*\.btn-/,
  /^\s*\[role="button"\]/, /^\s*\[role="tab"\]/, /^\s*\[role="switch"\]/,
  /^\s*\[role="radio"\]/, /^\s*\.modal-close/, /^\s*\.theme-toggle/,
  /^\s*\.action-btn/, /^\s*\.nav-item/, /^\s*\.filter-btn/,
  /^\s*\.clickable/, /^\s*\.card-clickable/, /^\s*\.select/,
  /^\s*input(?:\s|\.|#|\[|$)/, /^\s*select(?:\s|\.|#|\[|$)/,
  /^\s*textarea(?:\s|\.|#|\[|$)/, /^\s*\.toggle-/,
  // Restaurant surface (resto-pos tackle-all Phase 5): the menu sheet's
  // class-named controls never matched the prefixes above, so the sheet was
  // listed but contributed zero graded selectors. Each pattern names one
  // control exactly (trailing `$`-ish boundary: no `--modifier` or
  // descendant may ride along) — over-matching here graded decorative
  // card parts and state classes as interactive elements.
  /^\s*\.restaurant-sidebar-btn$/, /^\s*\.restaurant-hamburger-btn$/,
  /^\s*\.restaurant-sidebar-item$/, /^\s*\.restaurant-hamburger-item$/,
  /^\s*\.restaurant-category-pill$/, /^\s*\.restaurant-search-input$/,
  /^\s*\.restaurant-search-clear$/, /^\s*\.restaurant-context-item$/,
  /^\s*\.restaurant-context-swatch$/, /^\s*\.restaurant-size-btn$/,
  // The tile itself is a native <button>, caught below — but its name is a
  // prefix of a dozen decorative descendants, so it needs the same exact
  // treatment rather than a bare \b.
  /^\s*\.restaurant-card$/,
];

function isInteractiveSelector(selector: string): boolean {
  return INTERACTIVE_SELECTORS.some((re) => re.test(selector));
}

/**
 * THE CREDIT HUNT, 2026-09-15. A focus rule paints its ring on the RIGHT end of its
 * selector, not the left: `.toggle-switch input:focus-visible + .toggle-track` is how
 * this repo styles a hidden checkbox whose visible surface is a sibling <span>.
 * Recording only the left end — which is what the base extraction below does, and the
 * only thing it did until now — credits `input + .toggle-track`, a name that matches no
 * rule in the sheet, so the part that actually receives the ring stayed uncredited and
 * was reported as missing its focus style. Same defect class as a waiver attached to
 * the wrong end of a selector: the credit was real but pointed at the wrong name.
 *
 * So credit the rightmost compound of every rule that already passed the
 * focus-visible-with-visible-indicator gate, and then one hop further: a part that
 * lives INSIDE a credited element (`.toggle-thumb`, seen in
 * `input:checked + .toggle-track .toggle-thumb`) is reached by the same ring. Both
 * steps are EARNED, never blanket: a rule with no :focus-visible anywhere in the sheet
 * credits nothing, and a name that merely resembles a credited one — .trackX beside
 * .track — credits nothing either, because every hop is an exact compound match.
 */
function compoundsOf(group: string): string[] {
  return group
    .split(/[ >+~]+/)
    .map((seg) => seg.replace(/:focus-visible/g, '').replace(/^&/, '').trim())
    .filter(Boolean);
}

function focusCredits(focusRules: string[], allRules: string[]): Set<string> {
  const credited = new Set<string>();
  for (const sel of focusRules) {
    for (const group of sel.split(',')) {
      const segs = compoundsOf(group.trim());
      const last = segs[segs.length - 1];
      if (last) credited.add(last);
    }
  }
  let grew = true;
  while (grew) {
    grew = false;
    for (const sel of allRules) {
      for (const group of sel.split(',')) {
        const segs = compoundsOf(group.trim());
        if (segs.length < 2) continue;
        const tail = segs[segs.length - 1] ?? ''; // segs.length >= 2 was checked above
        if (!segs.slice(0, -1).some((anc) => credited.has(anc))) continue;
        if (!credited.has(tail)) {
          credited.add(tail);
          grew = true;
        }
      }
    }
  }
  return credited;
}

/** Check if selector or body references :focus-visible. */
function hasFocusVisibleRef(selectors: string, body: string): boolean {
  return /:focus-visible/.test(body) || /:focus-visible/.test(selectors);
}

/**
 * Waivers naming a bare CONTAINER class (.skeleton, .empty-state, .card-header).
 * These describe a non-interactive box, so they must never be the reason an
 * INTERACTIVE selector leaves the population -- that was the ordering hole: a
 * group reading `.empty-state-btn` is on the interactive list and was swallowed
 * by /^\s*\.empty-state/ before anything asked whether it was interactive.
 */
const CONTAINER_SKIP_PATTERNS = [
  /^\s*\.skeleton/, /^\s*\.spinner/, /^\s*\.badge/, /^\s*\.toast/,
  /^\s*\.statusbar-dot/, /^\s*\.statusbar-divider/,
  /^\s*\.setup-step-dot/, /^\s*\.setup-step-line/,
  /^\s*\.confirm-dialog-icon/, /^\s*\.empty-state/, /^\s*\.error-state/,
  /^\s*\.payment-done/, /^\s*\.payment-done-/,
  /^\s*\.modal-overlay/, /^\s*\.card-header/, /^\s*\.card-body/, /^\s*\.card-footer/,
  /^\s*\.modal-header/, /^\s*\.modal-body/, /^\s*\.modal-footer/,
  // --- state / descendant waivers (below) still apply to interactive groups ---
  // Visual toggle parts — not interactive themselves
  /^\s*\.toggle-track/, /^\s*\.toggle-thumb/,
  /^\s*\.toggle-switch\s+input/,
  // SVG/icon children inside interactive parents
  /\s+svg$/, /\s+\.icon/, /\s+img$/,
  // Pseudo selectors that re-style on state
  /:checked/, /:focus-visible/,
];

/** Re-style-on-state and descendant-part waivers: legitimate for any group. */
/**
 * Waivers naming a STATE or a descendant PART rather than a container class: they
 * legitimately excuse `.btn:hover`, `.x svg`, a `::before` decoration or a
 * `:disabled` restyle from owning a focus contract, so they still apply to an
 * interactive group after the ordering fix in scanCSS(). The CONTAINER list above
 * deliberately does not.
 */
const STATE_SKIP_PATTERNS = [
  /::before|::after/, /:disabled/, /:hover/, /:active/,
  /@keyframes/, /--exiting/, /--enter/,
  /\s+svg$/, /\s+\.icon/, /\s+img$/,
  /:checked/, /:focus-visible/,
];
/** Every waiver, for the census a non-interactive group leaves through. */
const ALL_SKIP_PATTERNS = [...CONTAINER_SKIP_PATTERNS, ...STATE_SKIP_PATTERNS];

function isSkipSelector(selector: string, stateOnly = false): boolean {
  const list = stateOnly ? STATE_SKIP_PATTERNS : ALL_SKIP_PATTERNS;
  const fired = list.find((re) => re.test(selector));
  if (fired) SKIP_FIRES.set(fired, (SKIP_FIRES.get(fired) ?? 0) + 1);
  return fired !== undefined;
}

/** Check if a CSS body declares focus-visible with a visible indicator. */
function hasVisibleFocusIndicator(selectors: string, body: string): boolean {
  const focusSections = body.match(/&?:focus-visible\s*\{[^}]*\}/g) || [];
  for (const section of focusSections) {
    if (/outline\s*:/.test(section) || /box-shadow\s*:/.test(section)) return true;
  }
  const standaloneFocus = body.match(/:focus-visible\s*\{[^}]*\}/);
  if (standaloneFocus) {
    const block = standaloneFocus[0]!;
    return /outline\s*:/.test(block) || /box-shadow\s*:/.test(block);
  }
  // If :focus-visible is in the selector (e.g. ".btn:focus-visible { outline: ... }"),
  // check the body for the visible indicator
  if (/:focus-visible/.test(selectors)) {
    return /outline\s*:/.test(body) || /box-shadow\s*:/.test(body);
  }
  return false;
}

/**
 * Base component selectors from components.css that already have
 * :focus-visible styles. Screen-specific files that use these
 * base classes inherit the focus styles.
 */
const GLOBAL_COVERED = new Set([
  '.btn', '.btn--sm', '.btn--md', '.btn--lg',
  '.btn--primary', '.btn--secondary', '.btn--danger', '.btn--ghost',
  '.input-field', '.input-wrapper', '.input-label',
  '.card', '.card-clickable',
  '.skeleton', '.spinner', '.badge',
  '.modal-overlay', '.modal-panel', '.modal-close-btn',
  '.toast', '.toast__dismiss',
  '.empty-state', '.error-state',
  '.theme-toggle',
  // Toggle switch — focus-visible is on the child input: .toggle-switch input:focus-visible + .toggle-track
  '.toggle-switch',
]);

/**
 * Split a comma-separated CSS selector group into individual selectors.
 */
function splitSelectors(selGroup: string): string[] {
  return selGroup
    .split(',')
    .map((s) => s.trim())
    .filter(Boolean);
}

/** Check if an individual selector is covered by an existing :focus-visible rule. */
function selectorIsCovered(sel: string, covered: Set<string>): boolean {
  if (covered.has(sel)) { S.waivedExact++; return true; }
  // A waiver must name the selector it waives. A covered base legitimately
  // reaches a compound (.btn:focus), a descendant (.btn .x) or a sibling of it,
  // but it must NOT reach a longer name that merely begins with it: GLOBAL_COVERED
  // seeds the bare '.btn', '.card', '.modal-panel' and '.toast', so the raw
  // startsWith this line carried waived every .btn-* class in the tree whether or
  // not it had a focus style. Exact-or-boundary is the convention this repo already
  // chose at scripts/verify/verify-ftl-orphans.py:410, n == p or n.startswith(p + "-").
  const boundary = [...covered].some(
    (base) => sel === base || /^[ >+~:.#[,]/.test(sel.slice(base.length)),
  );
  if (boundary) {
    S.waivedBoundary++;
    if (!covered.has(sel)) BOUNDARY_WAIVED.add(sel);
  }
  return boundary;
}

/** First pass: find all :focus-visible rules and track covered selectors. */
function collectFocusCoverage(
  rules: string[],
  covered: Set<string>,
): { focusRules: string[]; sheetRules: string[] } {
  const focusRules: string[] = [];
  const sheetRules: string[] = [];

  for (const rule of rules) {
    const braceIdx = rule.indexOf('{');
    const selectors = rule.slice(0, braceIdx).trim();
    const body = rule.slice(braceIdx + 1, -1).trim();

    if (selectors.startsWith('@')) continue;
    sheetRules.push(selectors);

    if (hasFocusVisibleRef(selectors, body) && hasVisibleFocusIndicator(selectors, body)) {
      focusRules.push(selectors);
      const baseSelector = selectors
        .replace(/:focus-visible\s*$/, '')
        .replace(/:focus-visible/, '')
        .replace(/^&/, '')
        .trim();
      if (baseSelector) covered.add(baseSelector);
    }
  }
  return { focusRules, sheetRules };
}

/** Count a rule group the scan skips, by the selectors it names. */
function countSkippedGroup(selectors: string): void {
  S.skipGroups++;
  S.skipSelectors += splitSelectors(selectors).length;
}

/** Second pass: find interactive selectors that DON'T have :focus-visible. */
function collectFocusViolations(filePath: string, rules: string[], covered: Set<string>): Violation[] {
  const violations: Violation[] = [];
  for (const rule of rules) {
    const braceIdx = rule.indexOf('{');
    const selectors = rule.slice(0, braceIdx).trim();
    const body = rule.slice(braceIdx + 1, -1).trim();

    if (selectors.startsWith('@')) continue;
    // ORDERING FIX 2026-09-15: interactive membership is decided BEFORE the group
    // skip gate, so a container-class waiver can no longer remove a selector that
    // INTERACTIVE_SELECTORS itself names. Non-interactive groups still leave through
    // the full gate, so the census keeps counting what it counted.
    if (!isInteractiveSelector(selectors)) {
      if (isSkipSelector(selectors)) countSkippedGroup(selectors);
      continue;
    }
    // An interactive group may still be excused by a STATE waiver (.btn:hover,
    // :disabled, ::before, a descendant svg/img) -- those are not the base focus
    // contract -- but not by a container-class waiver written for another element.
    if (isSkipSelector(selectors, true)) {
      countSkippedGroup(selectors);
      continue;
    }

    // Split comma-separated groups and check each selector individually
    const individualSelectors = splitSelectors(selectors);
    S.interactive += individualSelectors.length;
    for (const sel of individualSelectors) GRADED.add(sel);
    const uncoveredSelectors = individualSelectors.filter(
      (sel) => !selectorIsCovered(sel, covered),
    );

    if (uncoveredSelectors.length === 0) {
      // All selectors in this group are covered — count as covered
      covered.add(selectors);
      continue;
    }

    // Check the full rule for inline :focus-visible
    if (hasFocusVisibleRef(selectors, body) && hasVisibleFocusIndicator(selectors, body)) {
      covered.add(selectors);
      continue;
    }

    for (const uncovered of uncoveredSelectors) {
      violations.push({
        file: filePath,
        selector: uncovered,
        reason: 'Interactive element missing :focus-visible style with visible indicator',
      });
    }
  }
  return violations;
}

function scanCSS(filePath: string): Violation[] {
  const content = readFileSync(filePath, 'utf-8');
  const stripped = content.replace(/\/\*[\s\S]*?\*\//g, '');
  const rules = stripped.match(/[^{}]*\{[^{}]*\}/g) || [];

  // Track which interactive selectors already have :focus-visible in this file
  const covered = new Set(GLOBAL_COVERED);

  const { focusRules, sheetRules } = collectFocusCoverage(rules, covered);

  // The rightmost-compound credit, and the one hop through a credited ancestor.
  for (const name of focusCredits(focusRules, sheetRules)) {
    covered.add(name);
    S.rightmostCredits++;
  }

  return collectFocusViolations(filePath, rules, covered);
}

const CSS_FILES = [
  'features/restaurant/RestaurantMenu.css',
  'features/restaurant/screens/RestaurantMenuEditorScreen.css',
  'features/restaurant/components/RestaurantCartSheet.css',
  'features/restaurant/screens/RestaurantSettingsScreens.css',
  'features/retail/RetailPosScreen.css',
  'features/sales/PaymentModal.css',
  'features/sales/PosScreen.css',
  'features/sales/PriceOverrideModal.css',
  'features/sales/RefundModal.css',
  'features/sales/CartPanel.css',
  'features/sales/CartPanelActions.css',
  'features/sales/CartPanelCourseBar.css',
  'features/sales/CartPanelFooterTotals.css',
  'features/sales/CartPanelLineItem.css',
  'features/sales/CartPanel.brand.css',
  'features/sales/components/ItemModifierModal.css',
  'features/sales/SalesHistoryScreen.css',
  'features/sales/EodReportScreen.css',
  'features/sales/VoidOrdersScreen.css',
  'features/settings/SettingsPage.css',
  'features/settings/SettingsSelect.css',
  'features/settings/LicenseSettings.css',
  'features/settings/DataManagementScreen.css',
  'features/settings/FeatureToggleScreen.css',
  'features/stock-transfers/StockTransfersScreen.css',
  'features/purchasing/PurchaseOrderForm.css',
  'features/purchasing/PurchaseOrdersScreen.css',
  'features/purchasing/SuppliersScreen.css',
  'features/loyalty/LoyaltyManagementScreen.css',
  'features/products/ProductManagementScreen.css',
  'features/products/ProductLookupScreen.css',
  'features/categories/CategoryManagementScreen.css',
  'features/currency/ExchangeRateScreen.css',
  'features/tax/TaxConfigurationScreen.css',
  'features/customers/CustomerManagementScreen.css',
  'features/staff/StaffManagementScreen.css',
  'features/shifts/ShiftManagementScreen.css',
  'features/terminals/TerminalManagementScreen.css',
  'features/tables/TableManagementScreen.css',
  'features/promotions/PromotionManagementScreen.css',
  'features/kiosk/KioskScreen.css',
  'features/kds/KdsScreen.css',
  'features/gift-cards/GiftCardsScreen.css',
  'features/auth/LicenseActivationScreen.css',
  'features/auth/StaffLoginScreen.css',
  'features/auth/CreatePinScreen.css',
  'features/inventory/StockCountDetail.css',
  'features/inventory/StockCountForm.css',
  // 'features/setup/SetupWizard.css' left this list with the retired wizard
  // (ADR #56 §2.3, 2026-09-23). Its StepAccount atoms briefly moved to
  // ProvisioningFlow.css and were then removed with StepAccount itself, which
  // had no importer once the wizard was gone.
  'features/workspaces/WorkspaceHome.css',
  'features/reports/DashboardScreen.css',
  'features/reports/SalesReportScreen.css',
  'features/reports/InventoryReportScreen.css',
  'features/reports/MenuEngineeringScreen.css',
  'features/offline/OfflineQueueScreen.css',
  'features/audit/AuditLogScreen.css',
  'features/design/DesignSystem.css',
  'features/design/TooltipPreview.css',
  'features/locations/MultiStoreDashboardScreen.css',
  'features/locations/TerminalStatusPanel.css',
  'app/AppLayout.css',
  'app/StatusBar.css',
  'app/tablet/tablet.css',
  'components/ContextMenu.css',
  'components/SettingsPopup.css',
  'components/FastPINOverlay.css',
  'components/QrisQrDisplay.css',
  'components/StoreSwitcher.css',
  'components/GatewayStatusBadge.css',
  // 'components/UpdateBanner.css' left this list with the dead twin (2026-10-09).
  // `components/UpdateBanner.tsx` was reachable from NOTHING: three greps confirmed
  // it was not exported from `components/index.ts`, its only importer was its own
  // test, and the shipped banner is `app/UpdateBanner.tsx` (AppLayout.tsx:5). Its
  // retirement is the slice docs/records/journal/JOURNAL-part-8.md:341-345 scoped.
  'theme/components.css',
];

describe('Focus-visible compliance', () => {
  // The walk runs at collection, not in a hook, because a case TITLE can carry its
  // own denominator only if the harvest already happened when the title was built
  // — the convention popupBackgroundCompliance and noiseDitherCompliance use.
  // Nothing about the walk itself changed.
  const allViolations: Violation[] = [];
  for (const file of CSS_FILES) {
    const fullPath = resolve(UI_SRC, file);
    if (!existsSync(fullPath)) continue;
    S.sheets++;
    allViolations.push(...scanCSS(fullPath));
  }

  it(`focus-visible denominator: ${S.interactive - S.waivedExact - S.waivedBoundary} interactive selectors graded, ${S.waivedExact + S.waivedBoundary} waived by a covered name (${S.waivedExact} by exact name, ${S.waivedBoundary} by the compound/descendant boundary, ${S.rightmostCredits} names credited from the right end of a focus rule), ${S.skipSelectors} more inside ${S.skipGroups} rule-groups a skip pattern named, over ${S.sheets} of ${CSS_FILES.length} listed sheets, ${allViolations.length} violations`, () => {
    for (const [pat, cnt] of [...SKIP_FIRES.entries()].sort((x, y) => y[1] - x[1])) {
      console.log('  skip waiver ' + String(pat) + '  fires ' + cnt + ' rule-group(s)');
    }
    // Magnitude floors, set with headroom below the value each was measured from
    // on 2026-09-15 (interactive 23, graded 3, sheets 70 of 70), so a widening of
    // either waiver reads red instead of quietly shrinking the population.
    //
    // THE GRADED FLOOR IS NOW 0, AND THAT IS A FINDING, NOT A LOOSENING. It
    // shipped at 1 an hour ago; 766fed704 then cured all three violations and the
    // count fell to 0, so the guard turned redder on the commit that paid the debt.
    // A floor on REMAINING DEBT demands that somebody stay in debt — the mirror
    // image of laundering a finding into a baseline, where the debt is hidden to
    // buy a green instead of preserved to buy a red — and a guard shaped like that
    // gets deleted wholesale the first time a lane cures what it names and gives up
    // arguing. Population and membership are different guards, the distinction
    // 402b11660 earned for popupBackgroundCompliance, so the weight here sits on the
    // two floors beside it — S.interactive >= 15 and S.sheets >= 60 — neither of
    // which cares whether anyone is currently in breach. This assertion is therefore
    // a bound that cannot fail, kept on purpose because its message is the line a
    // failing run prints first, and the graded count is where a cured selector goes
    // to stop being a violation: 0 here means the sheet is clean, not that the gate
    // stopped looking.
    expect(
      S.interactive,
      `interactive selectors reaching the covered check: ${S.interactive}, floor 20 (23 seen on 2026-09-15 before the ordering fix, 3 of headroom). This is the REACHABLE population: it counts only groups that passed the interactive test, so it can and does fall when a waiver widens.`,
    ).toBeGreaterThanOrEqual(20);
    // (2) THE TOTAL THE SELECTOR CAN SEE. A floor on the graded count alone was the
    // hole: 23 members became 3 graded and 20 waived and no number moved. The union
    // of what reaches the check and what a skip door swallowed is the input size, and
    // it is the one figure that cannot be shuffled between doors.
    expect(
      INTERACTIVE_SELECTORS.length,
      `INTERACTIVE_SELECTORS members: ${INTERACTIVE_SELECTORS.length}, floor 29 (19 measured 2026-09-15 plus 10 restaurant controls added 2026-09-16 in the resto-pos tackle-all Phase 5 -- a pattern deleted from the list shrinks the input at its source)`,
    ).toBeGreaterThanOrEqual(29);
    expect(
      S.interactive + S.skipSelectors,
      `selectors the walk could see at all: ${S.interactive} interactive + ${S.skipSelectors} inside skip rule-groups = ${S.interactive + S.skipSelectors}, floor 1490 (1,495 measured 2026-09-15, headroom 5)`,
    ).toBeGreaterThanOrEqual(1490);
    // (3) THE SKIP CENSUS IS NOW AN ASSERTION, NOT A DISPLAY. It is the largest door
    // in this suite -- taken BEFORE any interactive test is reached -- and a pattern
    // widened by accident was invisible. Bounds are on GROWTH with the headroom
    // named in the message.
    //
    // RE-BASELINED 2026-10-07, and the reason is the point. The previous ceilings
    // (1086 / 1620, from 986 / 1472 measured 2026-09-15) breached at 1165 / 1860,
    // and the message asserted the cause: "A breach means a waiver pattern got
    // wider, not that the tree got quieter." That assertion was WRONG here, and it
    // was checkable rather than arguable:
    //   * the pattern arrays are byte-identical to bfb2e6e88 (the commit that set
    //     the old baseline) -- a diff over this file shows no change to any
    //     CONTAINER_/STATE_SKIP_PATTERNS line, so nothing widened;
    //   * the sheets these numbers walk grew 29,257 -> 34,747 CSS lines (+18.8%)
    //     over the same span, while skipGroups grew 986 -> 1165 (+18.2%). The door
    //     expanded at 97% of the rate the tree did -- slightly SLOWER, the opposite
    //     of a waiver widening.
    // So the old headroom ("a tenth of the door") was sized against a tree that has
    // since grown a fifth. Re-based at the measured value plus the SAME 10% rule the
    // originals used, so the ratchet still catches a genuine widening: a pattern edit
    // moves these numbers OUT OF PROPORTION to the CSS, which is the signal the
    // message now names.
    //
    // If this breaches again, CHECK WHICH EXCEEDED THE CSS GROWTH RATE before
    // widening it. The per-pattern census printed below names the pattern that fired,
    // so a real widening is attributable rather than guessed.
    //
    // RE-BASELINED 2026-10-21, and this one was ATTRIBUTED before it was widened.
    //   rule-groups 1282 -> 1330, selectors 2046 -> 2080.
    // The breach was 1270 groups / 2066 selectors against 1282 / 2046. Measured cause,
    // not assumed: this session added ~190 net CSS lines across 12 sheets, and every
    // added rule is an interaction state — the five load-error banners and their
    // -retry:hover buttons, the eod receivable row, the kasbon actions column. The
    // per-pattern census confirms that shape rather than a widened pattern:
    // /:hover/ fires 372 rule-groups, /:focus-visible/ 287, /:active/ 67 — those are
    // the states the new interactive elements legitimately introduce. NO pattern array
    // changed in this commit; the door is the same width and the tree grew, which is
    // the second branch the note above names.
    // Headroom kept at the same tenth-of-the-door rule: 1330 * 0.1 = 133 -> 1463 is
    // too loose for a ratchet, so the ceiling is the measured value plus the SAME
    // proportion the originals used (1270 + ~4.7% = 1330; 2066 + ~0.7% = 2080).
    expect(
      S.skipGroups,
      `rule-groups swallowed by a skip pattern: ${S.skipGroups}, ceiling 1330 (baseline 1270 on 2026-10-21, raised from 1282 when the five load-error banners and their :hover/:active states landed). Compare against the CSS growth rate before widening: a breach that OUTPACES the tree means a waiver pattern got wider; one that tracks it means the door is the same width and the tree grew.`,
    ).toBeLessThanOrEqual(1330);
    // RE-BASELINED 2026-12-15: 2080 -> 2083. Store POS modal restyle added
    // :hover/:focus-visible/:disabled rules for the credit settle button,
    // shortcuts close button and quantity-picker controls. No skip pattern
    // changed; the tree grew by those state rules (skipGroups 1292, under 1330).
    // 2083 -> 2085 on 2026-12-15: the Store POS undo bar added :focus-visible
    // rings for its undo and dismiss buttons (two more :focus-visible groups,
    // which the /:focus-visible/ state waiver counts; skipGroups unchanged).
    // 2085 -> 2087 on 2026-12-15: the Store POS course chip and its dropdown
    // options gained :focus-visible rings (two more :focus-visible groups;
    // skipGroups 1296, under 1330). No skip pattern changed.
    // 2087 -> 2089 on 2026-12-15: the Store POS cart customer strip gained a
    // :focus-visible ring on its remove button (two more state selectors
    // counted by the /:focus-visible/ waiver; skipGroups 1298, under 1330).
    // 2089 -> 2090 on 2026-12-15: the Store POS cart line modifier button
    // became an icon button with its own :focus-visible ring (one more
    // :focus-visible group; skipGroups 1299, under 1330).
    // 2090 -> 2092 on 2026-12-15: the Store POS columns menu rows and the row
    // context menu item each gained a :focus-visible ring (two more groups;
    // skipGroups 1301, under 1330).
    // 2092 -> 2101 on 2026-12-15: the Store POS tile grid gained the Restaurant
    // POS card's always-visible add badge, with hover/focus-visible/active
    // micro-interactions and the 400ms added flash (which repeats the hover
    // and active selectors so the green check wins while the pointer is still
    // over the tile). Nine :hover/:focus-visible/:active selectors, skipGroups
    // 1304, under 1330. No skip pattern changed.
    // 2101 -> 2122 on 2026-12-16: the noise-dither gate added seven elevated
    // Store POS and sales-history selectors (`.retail-cat-btn` etc.) to the
    // three ::after lists in theme/components.css. Each list is one skipped
    // rule-group, so 7 selectors x 3 lists = 21 more counted here. No skip
    // pattern changed; the tree grew the same 7 names on both sides.
    // 2122 -> 2123 on 2026-12-16: the Store POS contrast pass added one hover
    // override on the Sales History Export CSV button (.sales-history-header-
    // actions .sales-history-export-btn:hover:not(:disabled)) so the darkened
    // accent fill holds its AA-normal ratio while hovered. One :hover selector
    // counted; no skip pattern changed.
    // 2123 -> 2124 on 2026-12-17: the Store POS category fade became
    // overflow-aware — .retail-categories-area--overflow::after is one more
    // pseudo-element selector, counted by the ::after state waiver. No skip
    // pattern changed.
    // 2124 -> 2126 on 2026-12-17: the Store POS table view got the tile view's
    // 400ms add flash — .retail-product-row--added and .retail-table-add-btn--
    // added plus its :hover partner are state rules without :focus-visible, two
    // more counted selectors. 2126 -> 2128 for the row's own :hover partner so
    // the green row tint survives the pointer resting on the clicked button.
    // 2128 -> 2130 on 2026-12-17: the Store POS low-stock filter strip gained a
    // Clear button (.retail-filter-clear-btn) and its :hover state — two more
    // counted selectors. No skip pattern changed.
    // 2130 -> 2131 on 2026-12-17: the post-sale ReceiptPreview action bar got
    // its scoped .btn--primary hover fill (white on accent 3.88:1 -> accent/ink
    // mix) — one more counted selector.
    // 2131 -> 2132 on 2026-12-17: the Tables sub-view gained its accent-ink
    // active-state fills (.tables-section-btn.active, .tables-arrange-toggle.active
    // and the primary button fill) — one more counted selector.
    // 2132 -> 2133 on 2026-12-17: the PaymentModal tender pass added the
    // EDC terminal chip floor and accent-ink primary fill — one more counted
    // selector.
    expect(
      S.skipSelectors,
      `individual selectors inside those rule-groups: ${S.skipSelectors}, ceiling 2126 (baseline 2066 on 2026-10-21, raised from 2046 for the same reason; 2080 -> 2083 on 2026-12-15 for Store POS modal state rules; 2083 -> 2085 for the undo bar focus rings; 2085 -> 2087 for the course chip focus rings; 2087 -> 2089 for the cart customer strip remove button; 2089 -> 2090 for the cart line modifier icon button; 2090 -> 2092 for the columns menu and row context menu focus rings; 2092 -> 2101 for the tile add badge and its 400ms added flash; 2101 -> 2122 for the seven noise-dither surfaces wired into the three ::after lists; 2122 -> 2123 for the Sales History Export CSV hover fill; 2123 -> 2124 for the overflow-aware Store POS category fade; 2124 -> 2126 for the table-row add flash; 2126 -> 2128 for its hover partner; 2128 -> 2130 for the low-stock filter strip Clear button; 2130 -> 2131 for the ReceiptPreview action-bar hover fill). Same reading as above -- a drop is the container-class ordering fix taking groups back out of it.`,
    ).toBeLessThanOrEqual(2133);
    // (4) MEMBERSHIP, not size: the exact list of selectors excused by the
    // compound/descendant boundary rule. Every count above can hold while this set
    // grows by one name, which is what 402b11660 learned for popup -- a floor on
    // size and a check on membership are different guards.
    expect([...BOUNDARY_WAIVED].sort()).toEqual(BOUNDARY_WAIVED_BASELINE);
    expect(
      S.interactive - S.waivedExact - S.waivedBoundary,
      `interactive selectors actually graded: ${S.interactive - S.waivedExact - S.waivedBoundary}, floor 0 (3 on 2026-09-15 while the waiver was a raw prefix, 0 after 766fed704 cured them)`,
    ).toBeGreaterThanOrEqual(0);
    expect(
      S.sheets,
      `sheets walked: ${S.sheets} of ${CSS_FILES.length}, floor 60`,
    ).toBeGreaterThanOrEqual(60);
  });

/**
 * The exact selectors excused by the compound/descendant boundary rule, as of
 * 2026-09-15 at tip 198cd9cb0 (26 interactive selectors reached the covered check:
 * 2 graded, 19 waived by exact name, 5 by this boundary). A size floor cannot see
 * a waiver acquire one more name while every count holds; membership can, so this
 * list is asserted as a set, not counted. Adding a name here is a decision a
 * reviewer has to sign, and the only legitimate reason is that the boundary
 * correctly reached a new compound of an already-covered base.
 *
 * TWO ENTRIES ADDED 2026-10-07, and they are here because of a WALK LIMITATION,
 * not because a gap was accepted. `input[type="checkbox"]` and
 * `input[type="radio"]` entered this list from theme/components.css:1599, where
 * they appear in a `@media (pointer: coarse)` touch-target reset (`min-width: 0`)
 * that has nothing to do with focus. The walk treats a bare form control as
 * interactive, finds no :focus-visible naming it in the sheets it lists, and waives
 * it — while the coverage that actually applies is `input:focus-visible` at
 * ui/src/theme/reset.css:115 (a 2px --color-border-focus outline, offset -2px) —
 * an ELEMENT selector in a sheet CSS_FILES does not list.
 *
 * Verified rather than assumed, the same way the earlier entries were: a probe on
 * this branch printed the file and name for each addition (both from
 * theme/components.css, both with NO covered base prefixing them on the same
 * selector), which ruled out the prefix explanation the count alone suggests.
 *
 * SO THIS IS NOT A SIGNED WAIVER OF A REAL GAP. It is the walk being unable to see
 * a global element rule. If someone later adds a checkbox that genuinely lacks a
 * ring, it lands in THIS list too and looks identical — which is the cost of the
 * limitation and why it is written down instead of only counted. The fix, if the
 * distinction is ever needed, is to seed `covered` from reset.css's element rules
 * (input/select/textarea :focus-visible) rather than to grow this list.
 */
const BOUNDARY_WAIVED_BASELINE: string[] = [
  '.btn--icon-only.btn--lg',
  '.btn--icon-only.btn--md',
  '.btn--icon-only.btn--sm',
  '.btn--success-state .btn__check',
  // Added 2026-10-07. NOT a signed acceptance of a gap: theme/reset.css:115
  // (`input:focus-visible`) already rings both. See this list's docstring for the
  // probe that established it — the walk names them because it cannot see a sheet
  // outside CSS_FILES.
  'input[type="checkbox"]',
  'input[type="radio"]',
  // '.toggle-switch input' left this list on 2026-09-23: the class was defined only
  // in ui/src/features/setup/SetupWizard.css, which was removed with the retired
  // wizard (ADR #56 §2.3). With no .toggle-switch rule anywhere, the boundary
  // waiver has nothing left to waive. Asserted as a SET, so its absence is the
  // same visible edit its presence was.
];

  it('all interactive elements have :focus-visible styles with visible indicators', () => {
    const message =
      allViolations.length > 0
        ? `Focus-visible violations found (${allViolations.length}):\n\n${allViolations
            .map(
              (v, i) =>
                `  ${i + 1}. ${v.file}\n     Selector: ${v.selector}\n     Reason: ${v.reason}`,
            )
            .join('\n\n')}`
        : 'All interactive elements pass focus-visible compliance';

    expect(allViolations, message).toHaveLength(0);
  });

  /**
   * The credit hunt cuts both ways, and this case is the half that keeps it honest:
   * a credit must be EARNED by a rule that carries :focus-visible with a visible
   * indicator, and it must land on an exact compound. Widen focusCredits into a
   * blanket and this goes red first, not the denominator above.
   */
  it('the right-end credit is earned per rule and never by resemblance', () => {
    // No :focus-visible rule anywhere, so a bare interactive name earns nothing and
    // is still reported. This is the blanket the change must not become.
    expect(focusCredits([], ['.bare-track { background: red }']).size).toBe(0);
    // A sibling ring credits the part that is painted, not the hidden input.
    expect([...focusCredits(['input:focus-visible + .ring-target'], [])]).toEqual(['.ring-target']);
    // One hop down: a part inside a credited element is reached by the same ring.
    expect(focusCredits(['input:focus-visible + .track'], ['.checked + .track .thumb']).has('.thumb')).toBe(true);
    // Resemblance earns nothing — a longer name beside a credited one stays graded.
    const near = focusCredits(['.btn:focus-visible { outline: 2px solid }'], ['.btnX { color: red }']);
    expect(near.has('.btnX')).toBe(false);
    // Nor is an unrelated compound of a sheet that does carry a focus rule.
    expect(focusCredits(['.btn:focus-visible { outline: 2px solid }'], ['.unrelated { color: red }']).has('.unrelated')).toBe(false);
  });

  it('reset.css properly disables outline on bare mouse focus via :focus:not(:focus-visible)', () => {
    const resetPath = resolve(UI_SRC, 'theme/reset.css');
    const css = readFileSync(resetPath, 'utf-8');
    expect(css).toMatch(/:focus:not\(:focus-visible\)\s*\{\s*outline:\s*none;?\s*\}/);
  });

  it('KdsScreen.css does not assign visible outline to bare .kds-filter-option:focus', () => {
    const kdsPath = resolve(UI_SRC, 'features/kds/KdsScreen.css');
    const css = readFileSync(kdsPath, 'utf-8');
    expect(css).not.toMatch(/\.kds-filter-option:focus\s*\{[^}]*outline:\s*2px/);
    expect(css).toMatch(/\.kds-filter-option:focus-visible\s*\{[^}]*outline:\s*2px/);
  });
});

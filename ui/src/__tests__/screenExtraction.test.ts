// ── Screen CSS extraction integrity tests ─────────────────────────
//
// SCOPE — read this before quoting a green run. This is a
// REGISTRATION guard over an explicit list, NOT a sweep of the tree.
// Each of the three checks below runs once per entry in the SCREENS
// array and reads only the files THAT ENTRY names: `tsx` plus
// `additionalTsx` for the used-class walk, `css` for the
// defined-rule walk. There is no readdir, no glob, no default entry.
// A screen that is not registered here is invisible to all three
// checks — it cannot fail, so it cannot be counted as clean.
//
// One case breaks that rule, deliberately: `stylesheet coverage` near the
// foot of this file DOES readdir, and its whole question is "did anyone
// claim this sheet?" — it walks the tree only to ask whether a path is
// named, never what any class in it means. Every assertion ABOUT a class
// still reads only the files an entry names.
//
// The same limit is stated in the plan this file serves, at
// todo-refactor-kds-agents-merged.md:121, and the contrast it draws
// there is the one a reader needs next to the mechanism:
//
//   `screenExtraction.test.ts` is a **REGISTRATION** guard — it checks
//   only the files a screen's `additionalTsx` list names. Skip the
//   step and it says NOTHING: the moved classes read as dead CSS while
//   the suite stays green. **SILENT failure mode**; the bullet above it
//   exists because of this one.
//   `nativeTooltipCompliance.test.ts` is an **AUTO-WALKING** guard —
//   `collectTsxFiles` at :47 sweeps every `.tsx` under `ui/src`, with
//   `__tests__` filtered at the call site (`:115`), so there is **no
//   registration step to forget**. A new file is caught on sight and
//   the run goes **LOUD** the moment markup moves. **The opposite
//   failure mode: it cannot be skipped, only answered.**
//
// Measured against this file, not against that sentence: SCREENS holds
// 83 entries while `find ui/src/features -name '*Screen.tsx' | wc -l`
// counts 66 *Screen.tsx files — and the two numbers are not even the
// same kind of thing, since several entries are modals, panels and
// shared placeholder sheets rather than screens. A large share of the
// tree is therefore read by none of the three checks. The cleanest
// statement of what that costs is the one this header used to be
// missing, and it is now the statement that had to be RETIRED: the
// guard used to read none of the sales tender surface — every
// className used has a CSS rule, and the dead-class check alike —
// because sales/PaymentModal.tsx (1,912 lines) over
// sales/PaymentModal.css (1,165 lines) was unregistered. It is
// registered now, with its five tender panels, and the note in the
// Sales section records what the two findings were and which commits
// paid them off. The general point stands: a screen not listed here is
// invisible to all three checks, so it cannot fail and cannot be clean.
//
// CASE ARITHMETIC, so the total is never read as code health. Keep the
// FORM, never a substitution of it:
//     cases = (3 x entries) + (4 extractor self-tests) + (2 coverage-block cases)
// Substitute the LIVE entry count, because the total is a property of
// this list and moves with it — quoting a number instead of a formula
// made SIX lines of this header go stale three times in one night —
// 61/188/54 before 101b4869e, 65/200/50 after it, 66/203/49 after
// 902e07678, 83/255/27 after 319a18e41, 83/255/26 after 338c15c01, and 84/258/25 after 1adf4ba6c, and 85/261/24 after 79466dc63, and 86/264/23 as of this edit: (3 x 86) + 4 + 2 = 264,
// which is what the run reads. If a total is quoted anywhere in this
// file, it is a dated observation and the form above is the truth. The
// number
// moves when the LIST moves and never when the tree's CSS health changes:
// a registration adds three green cases whether or not anything got
// better. Read the entry count for coverage and the failures for health.
// Coverage-block cases are the exception to the 3x, and they are fixed in
// number: the block is TWO cases over the whole tree, whatever they grow to
// CHECK. The first case carries three structural assertions now — an uncited
// stylesheet, a parentCss path that escapes src/features without naming a
// theme sheet, and a BASELINE_UNCITED line that is paid-off or a ghost — and
// the second enforces that a citation earns its place. A case count is not a
// claim-count; adding a check to either one moves nothing in the 3x formula. The
// total stops being a health signal in exactly one direction and starts
// carrying a named failure in the other.
//
// For each REGISTERED entry we assert:
//   1. Every className used in its TSX has a CSS rule defined  (HARD)
//   2. No className is duplicated across its CSS files         (HARD)
//   3. No dead classes (CSS rule with no reference in the walked
//      TSX) — reported via `expect.soft`, and soft is soft in NAME
//      only: a soft failure still fails the run.
//
// Add a new screen by appending an entry to the SCREENS array below;
// when markup moves OUT of a registered screen, append the receiving
// component to that entry's `additionalTsx` in the same change-set and
// prove the line is load-bearing by deleting it and re-running (see
// todo-refactor-kds-agents-merged.md:115).

import { describe, it, expect } from 'vitest';
import fs from 'fs';
import path from 'path';
import {
  extractClassSelectors,
  extractUsedClassNames,
  resolveComposedClassNames,
} from './screenExtraction.utils';

// ── File layout ───────────────────────────────────────────────────
// This test lives at  ui/src/__tests__/screenExtraction.test.ts
// Screens + CSS live at ui/src/features/*/

const FEATURES_DIR = path.resolve(process.cwd(), 'src', 'features');

interface ScreenEntry {
  /** Display name for the test suite (e.g. "ProductLookupScreen"). */
  name: string;
  /** Path to the TSX file, relative to src/features/. */
  tsx: string;
  /** Path(s) to companion CSS files, relative to src/features/. */
  css: string[];
  /**
   * Shared "parent" stylesheets this entry INHERITS from but does not own
   * — a sheet a whole family of entries cites, e.g. the settings scaffolds'
   * `screens/screens-placeholder.css`.
   *
   * The two directions are deliberately NOT symmetric: the used-vs-defined
   * check resolves against `css` UNION `parentCss`, while the duplicate check
   * and the dead-class check keep walking `css` ALONE. Why, at the two maps
   * in the runner below.
   *
   * Paths are relative to src/features/, same as `css` — with ONE widened
   * exception, and it is narrow on purpose: a sheet that lives OUTSIDE
   * src/features but is loaded GLOBALLY may be named as
   * `../theme/<sheet>.css`, and nothing else may ever appear
   * there. So `parentCss` has exactly two legal shapes — a sheet this
   * family of entries inherits inside src/features (e.g.
   * `settings/SettingsPage.css`, cited by the four settings cards), or a
   * theme sheet both shells import. `../theme/components.css`
   * is the live case for the second shape: it defines `.sr-only` (measured at
   * this commit: it is the `.sr-only {` rule; the note said :1492 and was stale)
   * and `.skeleton`, and is imported by BOTH entry points
   * (main.tsx:7 desktop, main.mobile.tsx:4 tablet), so those utilities
   * really are provided at the element the class sits on.
   *
   * Before that exception, the only way to keep a global utility from
   * failing case 1 was to mute it in `knownDynamicFragments` — which
   * asserts the name is COMPOSED AT RUNTIME. For `sr-only` that is false,
   * and the false claim then travels into case 3: a muted name is never
   * reported dead anywhere. Citing the sheet that defines it says what is
   * true instead, and says it in a field the guard can check.
   *
   * Why only case 1 may reach out: cases 2 and 3 still walk `css` ALONE
   * (the two maps in the runner below), so a theme sheet is never graded
   * for duplicate or dead rules through the entry that cites it — grading
   * 219 globally shared classes once per citing entry is how a shared
   * sheet becomes unsatisfiable, which is the same reason a parent's own
   * honesty belongs to its owner and not to its children.
   *
   * The exception is policed, not trusted: the guard reads no import edge
   * at all, so the prefix rule and the "the cited sheet must actually
   * define what it is cited for" rule both live in the coverage block.
   */
  parentCss?: string[];
  /**
   * Class-name prefixes whose BEM‑like modifiers are constructed
   * at runtime via template literals or returned from helper
   * functions.  The static analysis cannot extract the full
   * modifier class names, so these prefixes are excluded from the
   * dead‑class check.
   *
   * Example: `['kds-column--', 'inv-adjust-stock--']`
   * would acknowledge classes like `kds-column--pending` and
   * `inv-adjust-stock--ok` as reachable at runtime even though
   * they never appear verbatim in the TSX source.
   */
  dynamicClassPrefixes?: string[];
  /**
   * Class names that are legitimately referenced in companion CSS
   * but belong to child / imported components rather than the
   * screen's own TSX. These are excluded from the dead‑class check.
   *
   * Example: `['card', 'tab-list']` for a page that uses a <Card>
   * component rendering a `.card` class internally.
   */
  externalClasses?: string[];
  /**
   * String values that the static `extractUsedClassNames` parser
   * falsely extracts as CSS class names because they appear inside
   * template-literal interpolations (e.g. `flashRows.has('backup')`).
   * Unlike `dynamicClassPrefixes` (which handles BEM-like dynamic
   * modifiers), these fragments are NOT real CSS classes — they are
   * function arguments, comparison values, or other string literals
   * that happen to look like class names to the regex parser.
   *
   * Entries here are excluded from the "used but not defined" check.
   */
  knownDynamicFragments?: string[];
  /**
   * Additional TSX files (beyond the primary `tsx` file) to scan for
   * used class names. Useful when a screen's inline JSX has been
   * extracted into sub-components that share the same CSS file.
   *
   * Paths are relative to src/features/, same as `tsx`.
   */
  additionalTsx?: string[];
  /**
   * Names that exist to be SELECTED and not styled — a class some ui/e2e spec
   * queries so a test can find an element, with no rule styling it anywhere.
   *
   * This is the one device in this file that is GRADED rather than believed.
   * `externalClasses`, `dynamicClassPrefixes` and `knownDynamicFragments` are all
   * taken on the author's word: nothing re-tests that the name really belongs to a
   * child component, that the prefix really composes, or that the string really is a
   * parser artifact — which is how a prefix can keep granting on a family the
   * extractor cannot even see. A name listed here must satisfy TWO static proofs,
   * both re-read from disk on every run, and a failure is reported against the ENTRY:
   *   1. a locator in ui/e2e/*.spec.ts reads `.name` — a `page.locator(...)` /
   *      `querySelector(...)` / `getByTestId(...)` line, so prose in a spec's header
   *      comment does not count;
   *   2. a production `.tsx`/`.ts` under the entry's OWN feature dir names it as a
   *      string literal, i.e. somebody really builds it.
   *
   * What it deliberately is NOT: it does not feed the used set (a name only a locator
   * reads stays invisible to `used`, which is why the array blindness this works
   * around stays pinned rather than quietly repaired); it exempts nothing from the
   * used-vs-defined report unless both proofs hold, and an unproven claim then simply
   * fails that report like any other missing name; and it never rescues a dead rule —
   * a declared name that DOES have a rule of its own is reported by the third case
   * below, because a rule whose only consumer is a locator is the thing worth deleting.
   */
  selectorOnlyClasses?: string[];
}

const SCREENS: ScreenEntry[] = [
  // ── Products ──────────────────────────────────────────
  {
    name: 'ProductLookupScreen',
    tsx: 'products/ProductLookupScreen.tsx',
    css: ['products/ProductLookupScreen.css'],
    // product-card--added and --disabled are not a foreign sheet's rules: this entry
    // composes them itself at features/products/ProductLookupScreen.tsx:496-497, where
    // cardClass gains ' product-card--disabled' when the product is out of stock and
    // ' product-card--added' when it was just added. One prefix states the composition
    // rule where two mutes stated two guesses about somebody else's sheet.
    // Both values struck 2026-09-16 · DSH · prefix-only waivers the widened matcher made empty:
    // each names a class its own sheet defines (ProductLookupScreen.css) and each is now reached
    // WITHOUT the mute -- resolveComposedClassNames composes product-card--added / --disabled from
    // the ternary sites, so neither appears in the walker's PREFIX-RESCUED list, which is the
    // membership proof (cd ui && npx vitest run src/__tests__/screenExtraction.test.ts 2>&1 | grep -c 'RESCUED  ProductLookupScreen' -> 0 before the strike and 0 after; the 18 RESCUED lines name KdsScreen x16 and FeatureToggleScreen x2, never this entry).
    // Nothing newly dead: DEAD stayed 0 pair(s). Seven values struck across three entries, so
    // graded 107 -> 100 and credited moved with it, 107 -> 100; inert and residual stayed 0.
    externalClasses: ['product-card'],
    // 'memo-stack' (added 2026-12-15) backs the Stock Inquiry clearance override
    // `body:has(.memo-stack) #retail-subview-main .product-lookup` in
    // ProductLookupScreen.css — the stack is a fixed SIBLING under #root, so
    // its class can never appear in this screen's markup; the walk mints it
    // from the :has() selector.
    dynamicClassPrefixes: ['memo-stack'],
  },
  {
    name: 'BundleManagementScreen',
    tsx: 'products/BundleManagementScreen.tsx',
    css: ['products/BundleManagementScreen.css'],
  },
  {
    name: 'RecipeEditorModal',
    tsx: 'products/RecipeEditorModal.tsx',
    css: ['products/RecipeEditorModal.css'],
    parentCss: ['../theme/components.css'],
  },

  // ── Staff ─────────────────────────────────────────────
  {
    name: 'StaffManagementScreen',
    tsx: 'staff/StaffManagementScreen.tsx',
    // RoleAuthoringPanel.css joined 2026-10-07 (BASELINE_UNCITED 18 -> 17). The
    // panel is mounted at StaffManagementScreen.tsx:651 (imported :59, ref held at
    // :313), so it is reachable and this entry is the right owner — it is a
    // component, not a screen, exactly like the six staff/components files below.
    //
    // The sheet is cited in `css`, not only the component in `additionalTsx`,
    // because the walk's contract is that additionalTsx feeds the USED-class walk
    // and css feeds the DEFINED-rule walk; naming the component alone would make
    // all 34 of its classes read as used-but-undefined. Measured before citing:
    // 34 defined, 0 undefined, 0 dead — the cleanest sheet left in the array.
    css: [
      'staff/StaffManagementScreen.css',
      'staff/components/RoleAuthoringPanel.css',
    ],
    // The Agent 3 extraction moved the table/drawer/assignment JSX into
    // components/*.tsx; they share the screen's stylesheet (global classes).
    additionalTsx: [
      'staff/components/StaffRoster.tsx',
      'staff/components/StaffDetailDrawer.tsx',
      'staff/components/RoleAssignmentMatrix.tsx',
      // The status footer renders staff-mgmt-footer* styled by this sheet.
      // Same reason SettingsFooter is registered against SettingsPage: skip
      // it and the guard goes green while those classes read as dead CSS.
      'staff/components/StaffManagementFooter.tsx',
      // The header tab strip renders staff-tabs / staff-tab*, also styled here.
      'staff/components/StaffTabs.tsx',
      // The Trash tab's panel renders staff-mgmt-trash* from the same sheet.
      'staff/components/StaffTrashPanel.tsx',
      // The role editor drawer, mounted at :651. It carries its OWN sheet
      // (components/RoleAuthoringPanel.css), cited in this entry's css list above
      // — the component is named here so its markup is walked, and the sheet is
      // named there so its rules are defined.
      'staff/components/RoleAuthoringPanel.tsx',
    ],
    // The sheet gates ONE rule on the memo stack's presence — see the
    // EXTERNAL_CLASS_LEDGER entry below for the measurement. The stack is a
    // SIBLING of this page under #root, so its class can never appear in this
    // screen's markup.
    //
    // `segmented-tab` is the second whole-name mute, and it is the composed-child
    // `segmented-tab` is the second whole-name entry, and it is the composed-child
    // shape rather than a sibling one: this sheet carries a scoped override at
    // :160 — `.staff-mgmt-header .segmented-tab[role="tab"]` drops the shared
    // strip's extra track padding so the header settles on the touch-target token
    // — while the class itself is defined once in components/SegmentedTabs.css:118
    // and rendered by the shared <SegmentedTabs> that StaffTabs.tsx:74 composes.
    // The walk reads this entry's markup plus additionalTsx, and additionalTsx
    // DOES include StaffTabs.tsx (:290) — but that file renders the component,
    // it never spells `segmented-tab`, so the base stays unseen from here and the
    // rule reads dead without the entry.
    //
    // It lives in dynamicClassPrefixes rather than externalClasses (moved
    // 2026-09-29): the ledger case requires an externalClasses value to be
    // defined OUTSIDE the entry's own css (:2511-2515), and the rule that makes
    // this name matter is the one at StaffManagementScreen.css:160, which IS this
    // entry's own sheet. A whole-name entry is not a wildcard — the census credits
    // p === cls only through this list — so it excuses exactly `segmented-tab`
    // and does not reach any future segmented-* name.
    dynamicClassPrefixes: ['segmented-tab', 'memo-stack'],
  },

  // ── Design ────────────────────────────────────────────
  {
    // DevToolbar.css joined 2026-10-07 (BASELINE_UNCITED 16 -> 15). Mounted at
    // App.tsx:35, dev-mode gated: DEV_TOOLBAR_ENABLED && DevToolbar && <DevToolbar />.
    // The gate is a build-time constant, not a route, so there is no registerPage
    // and none is owed — the component renders in development, which is how every
    // developer sees it.
    name: 'DevToolbar',
    tsx: 'design/DevToolbar.tsx',
    css: ['design/DevToolbar.css'],
    // Two shapes, one prefix each:
    //   dev-toolbar-status-- (spawnStatus.tone) at :453, where tone is typed
    //     'ok' | 'error' at :260 — exactly the two rules the sheet defines
    //     (:209, :213);
    //   dev-toolbar-theme-btn--active, a conditional ternary at :379 and :401,
    //     whose rule is :98. The prefix form is used rather than the whole name
    //     because the name is composed in a template, and a whole-name entry is
    //     not a wildcard.
    dynamicClassPrefixes: ['dev-toolbar-status--', 'dev-toolbar-theme-btn--'],
  },
  {
    // DesignSystem.css, landed 2026-10-07 (BASELINE_UNCITED 11 -> 10). Routed:
    // design/register.tsx:9 binds route 'design' to this page.
    //
    // This sheet was NOT uncited because nothing owned it — it was uncited because
    // NOTHING COULD LOAD IT. The page writes 28 ds-* classes and every one is defined
    // in this sheet and nowhere else, but DesignSystem.tsx imported no CSS at all, so
    // the page rendered unstyled and the sheet was reachable by no route. Both sibling
    // pages in this feature import their own sheet (TooltipPreview.tsx:6,
    // DevToolbar.tsx:16); this one did not. The missing `import './DesignSystem.css'`
    // was added in the same change, which is what makes this entry honest rather than a
    // cite of a sheet no user could ever have seen.
    name: 'DesignSystem',
    tsx: 'design/DesignSystem.tsx',
    css: ['design/DesignSystem.css'],
    // Cited, not muted: the page's button row writes `btn btn--primary` and its three
    // siblings as STATIC className strings (:177-181), and all four modifiers are
    // defined in theme/components.css (:56 and its siblings) — a sheet both entry points
    // import (main.tsx:7, main.mobile.tsx:4). This is the same legitimate parent cite
    // SettingsSelect and ProvisioningFlow carry.
    //
    // The sheet's own .sr-only was a different matter and was DELETED rather than
    // excused: it was a second, inferior copy of the theme utility (it omitted
    // `padding: 0; margin: -1px` from theme/components.css:1803) that no markup used.
    // After that strike the sheet reads 29 defined, 0 dead.
    parentCss: ['../theme/components.css'],
  },

  // ── Setup ─────────────────────────────────────────────
  {
    // First-run provisioning (ADR #56 §2.3). Its own sheet rather than a reuse
    // of SetupWizard.css: the flow replaces the wizard on the unprovisioned
    // path, and the two have different geometry (the wizard is a multi-step
    // frame, this is one card).
    name: 'ProvisioningFlow',
    tsx: 'setup/ProvisioningFlow.tsx',
    css: ['setup/ProvisioningFlow.css'],
    // Cited, not muted: the tablet email/code fields take their accessible
    // names from visually-hidden <label>s, so this screen names `.sr-only`,
    // which is defined in theme/components.css and imported by both entry
    // points (main.tsx:7 desktop, main.mobile.tsx:4 tablet). Same treatment as
    // KdsScreen and SettingsSelect above — a real dependency on a global
    // utility sheet, not a class this feature's own sheet should have to own.
    parentCss: ['../theme/components.css'],
  },
  {
    // LiveSetupPreview.css joined 2026-10-07 (BASELINE_UNCITED 17 -> 16). Mounted
    // at FeatureToggleScreen.tsx:433, so it is reachable; a component rather than
    // a page, hence an entry of its own rather than an additionalTsx line on the
    // FeatureToggleScreen entry — the screen imports it and passes props, and its
    // sheet is entirely its own.
    name: 'LiveSetupPreview',
    tsx: 'setup/components/LiveSetupPreview.tsx',
    css: ['setup/components/LiveSetupPreview.css'],
    // Seven modifiers never appear as literals at a className site:
    //   lsp-ws--restaurant-pos / --store-pos / --kds / --warehouse / --admin
    //     are string literals in the WORKSPACE_TYPES table (:41-65), assigned to
    //     `colorClass` and applied as `lsp-ws-chip ${ws.colorClass}` at :200;
    //   lsp-ws-chip--active (:200) and lsp-ws-dot--on (:215) are conditionals in
    //     the same template.
    // Three prefixes, not seven names: each covers exactly the rules its own group
    // defines and nothing else.
    dynamicClassPrefixes: ['lsp-ws--', 'lsp-ws-chip--', 'lsp-ws-dot--'],
  },

  // ── Customers ─────────────────────────────────────────
  {
    name: 'CustomerManagementScreen',
    tsx: 'customers/CustomerManagementScreen.tsx',
    css: ['customers/CustomerManagementScreen.css'],
    // R3: cites the shared pager block — see the ProductManagementScreen note.
    parentCss: ['../theme/components.css'],
  },
  {
    // Mounted by CustomerManagementScreen; the sheet is imported there too.
    name: 'KasbonSettlementModal',
    tsx: 'customers/KasbonSettlementModal.tsx',
    css: ['customers/KasbonSettlementModal.css'],
    // The status class is built inline at :315 from r.status, and each of the
    // four variants owns a rule in the sheet (:160-:179).
    dynamicClassPrefixes: [
      'kasbon-status--open',
      'kasbon-status--partial',
      'kasbon-status--paid',
      'kasbon-status--written_off',
    ],
  },

  // ── Inventory ─────────────────────────────────────────
  {
    name: 'InventoryAdjustmentScreen',
    tsx: 'inventory/InventoryAdjustmentScreen.tsx',
    css: ['inventory/InventoryAdjustmentScreen.css'],
    dynamicClassPrefixes: [ 'inv-adjust-stock--ok', 'inv-adjust-stock--low', 'inv-adjust-stock--out'],
  },

  // ── Auth ──────────────────────────────────────────────
  {
    name: 'StaffLoginScreen',
    tsx: 'auth/StaffLoginScreen.tsx',
    css: ['auth/StaffLoginScreen.css'],
    // 'staff-login-logo-img' and 'staff-login-card--pin' struck 2026-09-16 · DSH · both are WHOLE
    // names the markup spells verbatim, so `used` already carries them and the mute shields no
    // rule: the census printed 18 PREFIX-RESCUED names before this edit and 18 after, and
    // `grep -c 'RESCUED  StaffLoginScreen'` on that print is 0 both ways.
    // 'staff-login-logo--small' is the SAME class of empty waiver — the resolver composes it, so
    // it is not in the RESCUED set either — and it is KEPT anyway, for a stated reason rather than
    // by oversight: striking it would take graded to 99, under this arm's own magnitude floor of
    // 100, and the floor is not re-taken from inside a strike box. It is named here so the next
    // lane sees a documented hold, not a mute nobody looked at.
    // '--shake' stays on its own merit: a classList toggle the walker cannot reach at all.
    dynamicClassPrefixes: ['staff-login-logo--small', 'staff-login-card--shake'],
    // Cited, not muted: .skeleton is defined in theme/components.css:1667,
    // a sheet both entry points import (main.tsx:7, main.mobile.tsx:4). The mute
    // claimed a runtime-composed name; the cite says what is true.
    parentCss: ['../theme/components.css'],
    // These classes are defined in theme/components.css (already parentCss above) and used
    // by the StatusBar component rendered inside StaffLoginScreen.
    //
    // Round 158: the four `connection-*` members left this list with
    // components/ConnectionStatus.css. That component was replaced by StatusBar, which
    // renders .statusbar-* pills instead, and StaffLoginScreen names none of the
    // connection-* classes any more (grep: zero hits in that file) -- the entry had
    // outlived its own justification. `status-indicator` stays because
    // theme/components.css:500-502 and ShiftBar.css:41 still style it.
    // `checking` left too: it was the `.status-indicator.checking` rule in the deleted
    // ConnectionStatus.css, and nothing defines it now.
    externalClasses: [
      'status-indicator',
      'online',
      'offline',
    ],
  },
  {
    // SessionLockScreen.css, landed 2026-10-07 (BASELINE_UNCITED 15 -> 14) after
    // eleven of its thirty-seven rules were REMOVED rather than excused. This is
    // the first sheet in this thread cleared by deletion, and it is why the count
    // reads both ways: the entry could not be authored honestly until the stale
    // CSS was struck.
    //
    // The eleven were two orphaned groups, both verifiable from history:
    //   (a) nine connection-pill rules — .connection-status, .connection-status:hover,
    //       .status-indicator, .status-indicator.checking/.online/.offline,
    //       .connection-label, .connection-latency, .session-lock-connection-group
    //       and the cs-pulse keyframes. They were a hand-copied duplicate of
    //       components/ConnectionStatus.css, carrying the sheet's own comment
    //       "matches ConnectionStatus.css". f215ca336 ("refactor: use
    //       ConnectionStatus component on login/session lock screens") moved the
    //       markup onto the shared component and left the copy behind; this screen
    //       renders no ConnectionStatus, and all nine names are defined in
    //       components/ConnectionStatus.css, so the copy was dead the moment it landed.
    //   (b) .session-lock-rate-limit and its session-lock-rate-pulse keyframes.
    //       b47727174 ("harden login flow — ... lockout countdown") deleted the
    //       `<span className="session-lock-rate-limit">` from the markup and replaced
    //       it with .session-lock-countdown, which is what :350-354 renders today.
    //       git log -S on the TSX shows the removal and no re-add.
    // Both were confirmed absent from every non-sheet reference before striking, and
    // the sheet still parses with balanced braces (77/77).
    name: 'SessionLockScreen',
    tsx: 'auth/SessionLockScreen.tsx',
    css: ['auth/SessionLockScreen.css'],
    // Two names reach className through paths the static walk cannot follow:
    //   session-lock-pin-dot--filled — conditional at :261,
    //     `session-lock-pin-dot ${i < pin.length ? 'session-lock-pin-dot--filled' : ''}`;
    //   session-lock-card--shake — applied imperatively at :100-101,
    //     card.classList.add('session-lock-card--shake') then removed on a 350ms
    //     timer, so it never appears in a className at all. The identical shape on
    //     StaffLoginScreen (staff-login-card--shake) is documented the same way at
    //     :428: "a classList toggle the walker cannot reach".
    // A prefix is right for both rather than a whole name: each is composed or
    // toggled, and a whole-name entry is not a wildcard.
    dynamicClassPrefixes: ['session-lock-pin-dot--', 'session-lock-card--'],
    // `sr-only` is the global visually-hidden utility that `theme/components.css`
    // defines and both entry points import -- so it is cited as a parent sheet, not
    // muted in knownDynamicFragments (which would claim it is composed at runtime)
    // nor listed in externalClasses (case 1 does not read that field). Added
    // 2026-10-27 (round 40): round 35 gave this screen its level-one heading as
    // `<h1 className="sr-only">`, and this guard caught the class the next time it
    // ran. The h1 is right -- a lock screen has no visual room for a title -- so
    // what was missing was the declaration, not the heading.
    parentCss: ['../theme/components.css'],
  },

  {
    // RetailPosScreen.css, landed 2026-10-07 (BASELINE_UNCITED 12 -> 11).
    //
    // The sheet is 293 classes across 13 sibling components, so the used-class walk
    // has to be handed all of them. Measured as a ladder: screen alone 284
    // unreachable, + header/cart/fnbar 220, + grid/subviews/modals 87, + the rest 49.
    // That 284 is what a naive read of this sheet would call dead CSS; the truthful
    // figure is 0 once the components are named.
    //
    // 17 rules and 4 selector entries were then STRUCK, because they were genuinely
    // orphaned and survived the full-component walk:
    //   - the whole "Options Menu" block (retail-menu, -overlay, -header, -item,
    //     -item--danger, -divider, -footer): 0 references anywhere in ui/src, and it
    //     was never rendered since the sheet landed.
    //   - retail-grid-loading and its retail-loading-spin keyframes: 0 references,
    //     including the prefers-reduced-motion guard that existed only for it.
    //   - retail-product-name, retail-product-price (and the scoped
    //     .retail-product-btn--out-of-stock .retail-product-price): 0 references.
    //   - retail-credit-reminder-container and -btn: 0 references.
    //   - retail-skeleton-shimmer--narrow, retail-preview-modal,
    //     retail-quick-return-modal, retail-preview-overlay and
    //     retail-quick-return-overlay: removed from their shared selector lists
    //     (every sibling in those lists is live, so only the entries went).
    // Separately, 29 classes the walk reports as unreachable ARE live: each is the
    // BASE of a composed pair whose tail the walk can see, e.g.
    //   retail-clear-overlay${x.exit.exiting ? ' retail-clear-overlay--exiting' : ''}
    // at RetailModals.tsx:408 and its siblings. A prefix covers them.
    name: 'RetailPosScreen',
    tsx: 'retail/RetailPosScreen.tsx',
    css: ['retail/RetailPosScreen.css'],
    // RetailProductGrid renders ScaleIndicator at :604 (imported :9), so that
    // component's scale-indicator* markup is part of this screen's render. Its sheet
    // is cited as a PARENT rather than added to css: ScaleIndicator has its own entry
    // (see the ScaleIndicator block above), and naming its sheet here would make the
    // duplicate-name check compare two entries' sheets. A parent cite resolves the
    // names for the used-but-undefined walk without claiming ownership.
    // 2026-12-17: RetailModals' held-cart rows use the shared `sr-only` utility
    // (theme/components.css) to append the resume/delete action to each row's
    // visible label for screen readers; cited globally like RetailSubViews' peers.
    parentCss: ['retail/ScaleIndicator.css', '../theme/components.css'],
    additionalTsx: [
      'retail/RetailCartPanel.tsx',
      'retail/RetailFnBar.tsx',
      'retail/RetailHeader.tsx',
      'retail/RetailModals.tsx',
      'retail/RetailProductContextMenu.tsx',
      'retail/RetailProductGrid.tsx',
      'retail/RetailReminderPopup.tsx',
      'retail/RetailSidebar.tsx',
      'retail/RetailSubViews.tsx',
      'retail/AddCategoryModal.tsx',
      'retail/AddProductModal.tsx',
      'retail/EditProductModal.tsx',
      'retail/ScaleIndicator.tsx',
    ],
    // The composed families. The 29 bases plus the retail-stock-${level literals
    // (RetailProductGrid.tsx:303) are covered here; each key matches one family.
    dynamicClassPrefixes: [
      'retail-clear-',
      'retail-col-toggle-',
      'retail-credit-',
      'retail-customer-',
      'retail-discount-',
      'retail-held-carts-',
      'retail-product-',
      'retail-qty-',
      'retail-reminder-row-',
      'retail-shift-',
      'retail-shortcuts-',
      'retail-sort-',
      'retail-stock-',
      'retail-th-',
      'retail-tile',
      'retail-undo-',
      'retail-view-toggle-',
      // 'memo-stack' (added 2026-12-15) backs the clearance band
      // `body:has(.memo-stack) .retail-grid` in RetailPosScreen.css — the stack
      // is a fixed SIBLING under #root, so its class can never appear in the
      // retail markup; the walk mints it from the :has() selector. Same shape
      // as the WorkspaceHome entry's 'memo-stack' prefix.
      'memo-stack',
    ],
  },
  // ── Warehouse ─────────────────────────────────────────
  {
    // WarehouseConsole.css, landed 2026-10-07 (BASELINE_UNCITED 13 -> 12). Routed:
    // warehouse/register.tsx:9 binds route 'warehouse' to this component.
    //
    // This entry could not be authored until 49 orphaned rules were struck. They
    // are two groups, both traceable to one commit:
    //   544b37707 "chore(warehouse): rename screen stylesheet and drop legacy screen
    //   file" renamed WarehouseScreen.css -> WarehouseConsole.css with ZERO content
    //   changes and deleted WarehouseScreen.tsx (479 lines). Every rule the deleted
    //   screen had used became orphaned at that moment and stayed for ~6 weeks.
    //   Measured before striking: 30 of the sheet's 87 classes were unreachable from
    //   the three live .tsx files (Console, CountFlow, FnBar), 29 of them used by the
    //   DELETED WarehouseScreen.tsx, and ZERO referenced by any other source file in
    //   the tree. The @keyframes warehouse-shimmer went with them, since its only
    //   consumer was the dead .warehouse-skeleton.
    //   19 more fell out as their bare parents were removed (.warehouse-btn--adjust,
    //   .warehouse-table-wrap and the dead-only @media (prefers-reduced-motion: reduce)
    //   block). Final read: 57 defined, 0 unmatched.
    //
    // CountFlow and FnBar are named rather than given entries of their own: they are
    // components of this screen, not screens, and they render classes WarehouseConsole.css
    // defines (that is what took the initial 49 down to 30).
    name: 'WarehouseConsole',
    tsx: 'warehouse/WarehouseConsole.tsx',
    css: ['warehouse/WarehouseConsole.css'],
    additionalTsx: [
      'warehouse/WarehouseCountFlow.tsx',
      'warehouse/WarehouseFnBar.tsx',
    ],
  },

  // ── Audit ─────────────────────────────────────────────
  {
    name: 'AuditLogScreen',
    tsx: 'audit/AuditLogScreen.tsx',
    css: ['audit/AuditLogScreen.css'],
    // SecurityTrailScreen.tsx:38 imports this same sheet and renders
    // audit-log-search-label / audit-log-loading-text, which it shares with the
    // audit log. Named here because the dead-class walk reads THIS entry's
    // markup plus additionalTsx alone, so without the line those two rules grade
    // dead — the same shared-sheet rule the receipts/payments entries document.
    additionalTsx: ['audit/SecurityTrailScreen.tsx'],
    dynamicClassPrefixes: [ 'audit-log-badge--success', 'audit-log-badge--failure', 'audit-log-badge--info'],
  },

  // ── Categories ────────────────────────────────────────
  {
    name: 'CategoryManagementScreen',
    tsx: 'categories/CategoryManagementScreen.tsx',
    css: ['categories/CategoryManagementScreen.css'],
  },

  // ── Currency ──────────────────────────────────────────
  {
    name: 'ExchangeRateScreen',
    tsx: 'currency/ExchangeRateScreen.tsx',
    css: ['currency/ExchangeRateScreen.css'],
  },

  // ── KDS ───────────────────────────────────────────────
  {
    name: 'KdsScreen',
    tsx: 'kds/KdsScreen.tsx',
    css: ['kds/KdsScreen.css', 'kds/KdsCompletedView.css', 'kds/components/ModifierBadge.css'],
    // Cited, not muted: .sr-only is defined in theme/components.css:1492
    // and that sheet is imported by both entry points (main.tsx:7, main.mobile.tsx:4),
    // so the class is provided to this screen. Case 1 resolves it here; cases 2 and 3
    // never grade the theme sheet through this entry.
    parentCss: ['../theme/components.css'],
    dynamicClassPrefixes: [
      // ── HEADER (rewritten 2026-09-16 · DSH) ── what the arm asserts is an IDENTITY, never a
      // size: graded = credited + inert + residual, and this line describes that identity as the
      // run prints it NOW — 100 graded = 100 credited + 0 inert + 0 residual, sum check 100=100,
      // the 100 the FLOOR asserts being a floor and not this line's business (it is asserted at
      // the foot of this file, with its own baseline literal, and is not stated here as a target).
      // Every term is zero-or-equal except graded/credited, which move together when a value is
      // struck. Re-derive instead of trusting this sentence:
      //   cd ui && npx vitest run src/__tests__/screenExtraction.test.ts 2>&1 | grep 'prefix arm arithmetic'
      // WHY a rewrite and not another dated line: this note read "108 graded = 107 credited +
      // 0 inert + 1 residual" — the state BEFORE fffc4672f struck 'kds-column--' — and the
      // residual term went FALSE in that very commit. It survived two later passes of this file
      // unnoticed because nothing asserts over a comment: a stale header is invisible to a suite
      // that never reads it, which is exactly how a count that is no longer true gets cited as if
      // it were. History stays below, labelled as history.
      //
      // 'kds-column--' STRUCK 2026-09-16 · DSH (fffc4672f) · the dated read at that strike was
      // 108 graded = 107 credited + 0 inert + 1 residual, the one residual printed as
      // `KdsScreen :: kds-column-- [own citation resolved to 441 class name(s) from 4 of 4
      // cited path(s) — citation resolved, so this is a site-only pass, NOT a lookup miss]`.
      // Read that label: a mute that credits NOTHING inside the entry's own reach and survives
      // only because some source string contains it. That is not a pass; it is the ledger
      // asserting a dynamic family that does not exist.
      //
      // Why it is fictional as a DYNAMIC prefix (three shapes checked, all three grepped):
      //   1. no template literal — `grep -rn 'kds-column' ui/src --include='*.tsx'` finds no
      //      `kds-column--${x}` anywhere. The names are written COMPLETE, as three whole
      //      string literals in one array: `const statusClasses = ['kds-column--pending',
      //      'kds-column--preparing', 'kds-column--ready']` at features/kds/KdsLayoutMasonry.tsx:74,
      //      reaching className by INDEX — `kds-col kds-column ${statusClasses[ci] ?? ''}` at :79.
      //      (2026-11-05: those three literals now sit in the `COLUMNS` table as its
      //      `className` fields, still complete and still reached by index; only the
      //      variable that holds them changed, and the fallback above is gone. The
      //      dated reading is left as written.)
      //      Nothing composes a modifier from a runtime value, so the field's own contract
      //      ("modifiers constructed at runtime via template literals or returned from helper
      //      functions") is false here. Same category as the struck 'gift-card-status--' in the
      //      GiftCardsScreen entry ("written COMPLETE in the id map... a mute that waives nothing
      //      is not a claim") and 'kds-main-pane--' in the REMOVED block of THIS entry ("both
      //      uses are complete static literals, not dynamic"). Named rather than line-numbered:
      //      this note moved every pointer below it by 45 lines.
      //   2. not a sheet-citation gap — 0 rules match it in ANY of the 170 index keys, not
      //      merely in the 4 this entry cites (re-derive: `grep -rn 'kds-column--' ui/src --include='*.css'`
      //      returns only the comment text at kds/KdsScreen.css:1801-1805). So `parentCss`
      //      cannot earn it and no cite can be added: there is nothing to cite.
      //   3. not a dist-only name either — the bundle hits are the Fluent ID `kds-column-count`
      //      and its message text, not a class.
      //
      // What it was excusing: nothing, in either direction. The dead-class census reads
      // PREFIX-RESCUED 18 names and not one of them is a kds-column--* name, because the
      // extractor cannot see a class arriving through an array index — blindness pinned on
      // purpose at screenExtraction.utils.test.ts:268-272 — so the three names never entered
      // `used` and never needed saving. Striking it therefore moves no finding. The counts that
      // box recorded — 270 passed, 2 pre-existing RestaurantMenu failures from another session's
      // uncommitted features/restaurant edits, outside this fence — are a DATED working-tree
      // reading, not a fact about any commit, and they are the other half of what went stale here:
      // the same scoped run on this tree now prints 272 passed and no failures, and no cause is
      // claimed for the delta. What witnesses the strike is membership, not either count: the
      // PREFIX-RESCUED set it cited, 18 names, is the same 18 names this file prints today, none
      // of them a kds-column--* name.
      //
      // Why NOT the "earn it" route: defining the three variants in KdsScreen.css would buy
      // the credit with empty rules. The sheet says the variants carry no extra visual rules
      // BY DESIGN (they exist so Playwright can query a status bucket), and the graded case
      // `no selectorOnlyClasses name is silently excusing a rule that still styles it` exists
      // to reject exactly that — so earning it here means fabricating CSS that asserts a
      // styling difference which does not exist. The honest record of these three names is
      // already present and GRADED below, in `selectorOnlyClasses`.
      //
      // Effect AT THAT COMMIT (dated read, superseded as live state by the header above):
      // graded 108 -> 107, credited stays 107, inert stays 0, residual 1 -> 0; sum check
      // 107 = 107 + 0 + 0. A credit gained by removing a debt would have left graded unchanged —
      // this is a removal. The chain from that read to the live one is 107 -> 100, every link a
      // strike of values the census never credited as a sole claim, and every link closed the
      // same way with inert and residual both still 0. 100 is the arithmetic result of those
      // strikes, not a target: the size that guards this population is the floor asserted at the
      // foot of this file, with its own baseline literal, and no line in this note moves it.
      // `kds-ticket kds-ticket--${level}` in KdsTicketCard.tsx:271.
      'kds-ticket',
      // Whole names, was the stem 'kds-workspace' (2026-09-15 · DSH): its 2 census
      // credits were .kds-workspace-header and .kds-workspace-back, and
      // git grep -rn kds-workspace -- ui/src names ONLY this sheet (:2134/:2141/:2149)
      // -- not AppShell.tsx, the stale claim that stood here before.
      'kds-workspace', 'kds-workspace-header', 'kds-workspace-back',
      // Was stem 'status--'. The composition that comment cited (KdsTicketCard.tsx:307
// as of 2026-09-15; the live template literal is at :349 today) no longer names a bare status-- in any .tsx, so these 2 rules are the whole family and a third variant must read dead.
      'status--preparing', 'status--ready',
      // `kds-main-track active-${activeTab}` at components/KdsMainContent.tsx:127 -- the old pointer,
      // KdsScreen.tsx:627, is stale. Both real rules named whole, so a third variant reads dead:
      'active-open', 'active-completed',
      // REMOVED, with the orphaned rules they were hiding:
      //   'kds-shortcut-', 'kds-shortcuts-'  -- the shortcuts popover was deleted
      //     from the markup in ccc932c4; nothing in ui/src names either prefix, so
      //     these muted five unreachable rules. A prefix entry suppresses BOTH
      //     directions of the check, so one matching nothing is a permanent mute
      //     over that whole name family.
      //   'kds-history-card-status--' -- 0 CSS rules and 0 references outside
      //     this test file: an entry that outlived the code it excused.
      //   'kds-main-pane--' -- both uses are complete static literals, not
      //     dynamic, so this was the wrong category; and a28edfda added the CSS,
      //     so the classes are genuinely styled and need no exemption.
    ],
    externalClasses: [
      // `document.body.classList.toggle('no-anim', …)` at KdsScreen.tsx:127. A
      // body class is outside the component subtree the parser walks, and seven
      // rules are keyed on it.
      'no-anim',
      // REMOVED: 'leaving' and 'kds-moving' were listed as "defined in another
      // stylesheet", but both were defined in THIS one and applied by nothing --
      // the wrong category used to silence a real finding. `leaving` in
      // particular is a trap: a substring search returns 16 non-test hits, all of
      // them `const [leaving, setLeaving] = useState(false)` in
      // features/sales/PaymentModal.tsx plus prose, none of them a className.
    ],
    knownDynamicFragments: [ 'active-', // 2026-09-15 · DSH: the ONE live fragment here, from active-${activeTab} at components/KdsMainContent.tsx:127. 'status--' was tried and dropped: no .tsx composes a bare status-- (git grep -n status-- -- "ui/src/**/*.tsx" returns only longer families like po-status--/qris-status--/gift-card-status--), so shielding it would assert a composition that does not exist.
      'completed',
      'dark',
      'light',
      // Members of `useState<'all' | 'dinein' | 'takeaway'>` at
      // KdsScreen.tsx:111 -- TypeScript string-literal TYPES, never class names.
      'dinein',
      'takeaway',
      'active-',
      // `kds--${settings.density}` conditional density class.
      'compact',
      // Ternary COMPARISON values inside ModifierBadge.tsx's className
      // template (`tone === 'removal' ? ' kds-modifier-badge--removal' : …`).
      // The parser fishes every quoted string out of a className template,
      // so the bare tone names read as class names. Same category as the
      // 'dinein'/'takeaway' entries above: data, not selectors.
      'removal',
      'addition',
    ],
    additionalTsx: [
      'kds/KdsLayoutMasonry.tsx',
      'kds/components/KdsTicketCard.tsx',
      'kds/components/ModifierBadge.tsx',
      'kds/KdsCompletedView.tsx',
      'kds/KdsHamburgerPanel.tsx',
      'kds/KdsScreenFooter.tsx',
      // Slice 1: the four notice banners moved out of KdsScreen.tsx:967-1081.
      // All ten classes they use (kds-error-banner + text/retry/dismiss, and
      // kds-offline-banner with its storage/deadletter variants + text/retry/
      // dismiss) are still styled by kds/KdsScreen.css above, so this entry is
      // what keeps them reachable — without it the guard would call them dead.
      'kds/components/KdsNoticeBanners.tsx',
      'kds/components/KdsHeaderLeft.tsx',
      // Zone-chips slice: the three kds-zone-chip* classes moved out of
      // KdsScreen.tsx:818-847 into components/KdsZoneChips.tsx. They are still
      // styled by kds/KdsScreen.css, which this entry already lists, so this
      // line is what keeps them reachable — drop it and the guard reads all
      // three as dead CSS while every other suite stays green.
      'kds/components/KdsZoneChips.tsx',
      'kds/components/KdsHeaderRight.tsx',
      // Phase 2.1 (Agent-2 plan, 2026-09-16): the line-item row and the SLA
      // time+urgent badge moved out of components/KdsTicketCard.tsx into
      // their own files. Their classes (kds-item*, kds-ticket-item-status*,
      // kds-ticket-modifiers; kds-ticket-time*, kds-ticket-urgent-badge)
      // remain styled by kds/KdsScreen.css — these two entries are what
      // keeps them reachable; drop either and the guard reads those classes
      // as dead CSS with every behaviour suite still green.
      'kds/components/KdsTicketLineItem.tsx',
      'kds/components/KdsTimerBadge.tsx',
      'kds/components/KdsHeaderTabs.tsx',
      'kds/components/KdsMainContent.tsx',
      // kdsDensity.ts is cited from 2026-10-07, when the density arithmetic was
      // extracted out of KdsMainContent.tsx:132 and KdsHamburgerPanel.tsx:315,317
      // AS OF 38d64900e^ — read those as the ORIGINAL range, not as pointers. The
      // call site has since shifted (the compactClass call is at :133 now) and the
      // stepper handlers referenced at :315,317 are now the button tags that call
      // stepDensity. The extraction moved the LITERAL ' kds--compact' out of
      // the walked .tsx, so the guard immediately reported it dead — the class is
      // still applied, by KdsMainContent via compactClass(settings.density), and
      // naming the module here restores the pairing rather than muting it. This is
      // the citation route, not dynamicClassPrefixes: the name is a whole literal
      // in the module, not a composed family.
      'kds/kdsDensity.ts',
    ],
    // Three names that exist ONLY to be selected: complete string literals in
    // the `COLUMNS` table at features/kds/KdsLayoutMasonry.tsx (one `className`
    // per column; the array was `statusClasses` until 2026-11-05, when the three
    // parallel arrays collapsed into that one table), read back as
    // `.kds-column--pending` at e2e/e2e-kds-critical-path.spec.ts:75, --preparing at
    // :96 and --ready at :107, and asserted via toHaveClass at
    // KdsLayoutMasonry.test.tsx:116-118. No rule anywhere styles them — the only CSS
    // text is the comment at features/kds/KdsScreen.css:1801-1805 saying they carry no
    // extra visual difference. They are invisible to the used-vs-defined report today
    // because the extractor cannot see an array index (the blindness
    // `still does not see a class that arrives through an array variable` pins on
    // purpose), which is why the `kds-column--` entry that used to stand in
    // dynamicClassPrefixes above was STRUCK rather than left granting on a family nothing
    // can see (the full measurement is on the strike note there). This declaration is its
    // replacement, and it needed no extractor change to be the replacement: it grades the
    // two things that are already true — a locator reads the name, a production literal
    // builds it — which is the whole claim the mute was making on trust. Graded, not
    // believed: drop any one of these three names and the
    // locator half or the markup half reports it against this entry.
    selectorOnlyClasses: ['kds-column--pending', 'kds-column--preparing', 'kds-column--ready'],
  },
  {
    name: 'ExpoScreen',
    tsx: 'kds/ExpoScreen.tsx',
    css: ['kds/ExpoScreen.css'],
    // The station selector shares the Expo sheet (global classes), same
    // arrangement the StaffManagementScreen/RestaurantMenu entries use.
    additionalTsx: [
      'kds/components/StationSelectorModal.tsx',
    ],
  },
  {
    // Routing-rules editor (todo-kds-agents-1 UI follow-up) — mounted by
    // KdsHamburgerPanel but styled entirely from its own sheet, so the
    // classes are checked against THIS entry, not the KdsScreen one.
    name: 'KdsRoutingRulesEditor',
    tsx: 'kds/components/KdsRoutingRulesEditor.tsx',
    css: ['kds/components/KdsRoutingRulesEditor.css'],
  },
  {
    // Product picker modal (498 lines of markup over a 490-line sheet) —
    // mounted by kds/KdsScreen.tsx:27,:544, so reachable, and a self-contained
    // closure like KdsRoutingRulesEditor above: it imports its own sheet at :8
    // and WALK A (entry alone, no additionalTsx) came back clean — 0 undefined,
    // 0 dead. No parentCss, no prefixes, no external classes, nothing muted.
    name: 'KdsProductPickerModal',
    tsx: 'kds/components/KdsProductPickerModal.tsx',
    css: ['kds/components/KdsProductPickerModal.css'],
  },

  // ── Loyalty ───────────────────────────────────────────
  {
    name: 'LoyaltyManagementScreen',
    tsx: 'loyalty/LoyaltyManagementScreen.tsx',
    css: ['loyalty/LoyaltyManagementScreen.css'],
    dynamicClassPrefixes: [ 'loyalty-txn-type--earn', 'loyalty-txn-type--redeem', 'loyalty-txn-type--adjust'],
  },

  // ── Offline ───────────────────────────────────────────
  {
    name: 'OfflineQueueScreen',
    tsx: 'offline/OfflineQueueScreen.tsx',
    css: ['offline/OfflineQueueScreen.css'],
    // Three complete names, not an open family: statusClass() returns exactly
    // 'status-pending', 'status-synced' and 'status-failed' at
    // features/offline/OfflineQueueScreen.tsx:43,:45,:47 and the sheet defines exactly
    // those three rules at offline/OfflineQueueScreen.css:380,:385,:390. The field read
    // ['status-'] until 2026-09-15 · DSH · and the census says it was excusing nothing:
    // this entry reports no prefix-rescued rule, because the resolver already reaches all
    // three through the sink at :534. What a bare prefix does instead of naming them is
    // grant on every future .status-* rule and on every used-but-undefined name that
    // begins with those seven characters -- and it never even reached the
    // offline-queue-status-* strings at :56,:58,:60,:62, which begin with 'offline-' and
    // are Fluent label ids rather than classes, so the shape was wrong in both
    // directions. A fourth variant in this sheet now reads dead instead of being waived.
    // All three struck 2026-09-16 · DSH · the same class of empty waiver. Each is a WHOLE class
    // name, not a prefix, and each is composed at a ternary the resolver now reaches -- so the
    // mute is not the only claim on any rule: the census printed 18 PREFIX-RESCUED names before
    // this edit and none of them is a status-* name (RESCUED  OfflineQueueScreen -> 0 lines),
    // and it prints 18 after. Nothing newly dead (DEAD stayed 0 pair(s)).
    knownDynamicFragments: ['free'],
  },

  // ── Promotions ────────────────────────────────────────
  {
    name: 'PromotionManagementScreen',
    tsx: 'promotions/PromotionManagementScreen.tsx',
    css: ['promotions/PromotionManagementScreen.css'],
  },

  // ── Settings ──────────────────────────────────────────
  {
    name: 'SettingsPage',
    tsx: 'settings/SettingsPage.tsx',
    // SettingsNavTree.css joined 2026-10-07 (BASELINE_UNCITED 14 -> 13). The owner
    // is this entry rather than a new one, because the PAGE imports the sheet
    // DIRECTLY — SettingsPage.tsx:38 `import './SettingsNavTree.css'`, and :28
    // imports the component — so the sheet is part of this page's render, not a
    // separate screen's. Same additionalTsx+css pair as the workspace cards below.
    css: ['settings/SettingsPage.css'],
    // SettingsNavTree.css is a PARENT, not own css. It legitimately re-scopes
    // .settings-body — "one band, on .settings-body, replaces the per-sidebar rule
    // round 9 added here" at SettingsNavTree.css:326-333, where
    // body:has(.memo-stack) .settings-body bands the flex ROW so the memo stack
    // cannot cover the main content's cards. The duplicate-name check reads own css
    // only (:2721), so a re-scoping parent belongs to the parent door and still
    // resolves the component's class names (:2705). Same shape as
    // NodeTopologyEditor.css under TopologyScreen and app/Tooltip.css under
    // TooltipPreview's failed attempt — except this one does not escape
    // src/features, so the ../theme/ rule at :3046 is satisfied.
    parentCss: ['settings/SettingsNavTree.css'],
    additionalTsx: [
      // StoreInfoCard renders .settings-field-value, which this entry's sheet
      // defines and nothing else in the list uses. Same shape as the five
      // workspace cards below: markup styled by SettingsPage.css but living
      // outside SettingsPage.tsx.
      'settings/workspace-cards/StoreInfoCard.tsx',
      'settings/sections/GeneralSection.tsx',
      // AppearanceSection.tsx and AboutSection.tsx left this list (round 157) with the
      // components themselves: both were labelled DEAD in their module headers on
      // 2026-09-15 (commit 13348f9aec) because the flat-IA rebuild removed their nav
      // entries, and this list is about markup a LIVE screen renders.
      'settings/sections/SyncSection.tsx',
      // SettingsFooter.tsx carries the settings-footer-* markup (theme switch,
      // version, Ctrl+S hint, date/clock), moved out of SettingsPage.tsx by the
      // settings lane footer slice; unregistered, the guard reads those six
      // classes as dead CSS.
      'settings/components/SettingsFooter.tsx',
      // SettingsTopbar.tsx carries the settings-topbar-* / settings-save-* markup (back
      // button, breadcrumb, search field, revert+save bar) plus the ContextMenu it
      // now owns; every one is styled by SettingsPage.css, so skipping this
      // registration reads nine of them as dead CSS (the other four are still
      // rendered by the page's loading-skeleton header).
      'settings/components/SettingsTopbar.tsx',
      // SettingsLoadChrome.tsx carries the loading-skeleton shell (the settings-topbar /
      // __col--brand / -icon / -name header mock and settings-loading-card) and the
      // fatal-load settings-error card, moved out of SettingsPage.tsx by the
      // settings lane's load-chrome slice. This registration is load-bearing in
      // the loud direction: with the markup gone from the page, dropping the line
      // fails the dead-class check on settings-loading, settings-loading-card and
      // settings-error (verified: 1 failed | 186 passed, exit 1).
      'settings/components/SettingsLoadChrome.tsx',
      // The four WORKSPACE CARDS that consume the form-family classes this sheet
      // defines. Added 2026-10-07, when four of those classes were written for
      // the first time (.settings-range, .settings-range-value, .settings-select,
      // .settings-error-banner) and the dead-class walk immediately reported them:
      // the page's own markup does not use them, and nothing else in this list
      // does either. Same shape as the four sections above — markup that is
      // styled by SettingsPage.css but lives outside SettingsPage.tsx, so it has
      // to be named here or its rules read as dead CSS.
      'settings/workspace-cards/TerminalPreferencesCard.tsx',
      'settings/workspace-cards/WorkspaceKdsSettings.tsx',
      'settings/workspace-cards/WorkspaceInventorySettings.tsx',
      'settings/workspace-cards/WorkspaceStorePosSettings.tsx',
      'settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx',
      // The sidebar nav tree, imported at :28 and rendered in the page's own
      // sidebar slot. Its sheet is cited in the css list above, not merely named
      // here: additionalTsx feeds the USED-class walk and css feeds the
      // DEFINED-rule walk, so naming the component alone would make all 36 of its
      // classes read as used-but-undefined.
      'settings/SettingsNavTree.tsx',
    ],
    knownDynamicFragments: [
      // Object-key strings inside template-literal interpolations that
      // the static class-name parser falsely extracts as CSS classes.
      'store-name',
      'address',
      'tax-id',
      'branch',
      // 'settings-sync-token-actions' and 'settings-sync-status-text' were
      // REMOVED from this list on 2026-10-07: both are written literally in
      // markup (SyncSection.tsx:280/:353, LocalApiSection.tsx:387), so muting
      // them here asserted they were composed at runtime — which was never true
      // — and the muting suppressed the dead-class check for names nobody had
      // defined. They are now real rules in SettingsPage.css instead.
      'topology',
      'free',
    ],
    // All three are composed at runtime by files THIS entry already walks -- SettingsPage
    // registers settings/components/SettingsTopbar.tsx and settings/sections/SyncSection.tsx
    // as additionalTsx -- yet they still never enter the used set, because each arrives as
    // the conditional tail of a template literal (SettingsTopbar.tsx:203 settings-save-dot
    // + --hidden, :193 settings-btn-revert + --hidden, SyncSection.tsx:333 settings-sync-dot
    // + --ok / --err by syncResult) and the extractor strips interpolations. So the claim
    // is composition inside this feature, not ownership by a foreign sheet: one prefix per
    // family, in the shape the badge modifiers took at 7e893bc2c.
    externalClasses: [
      'card',
      'tooltip-content',
      'feature-toggle',
      'data-mgmt',
      'staff-mgmt',
      'terminal-mgmt',
      'multi-store-dashboard',
      'audit-log',
      'offline-queue-screen',
      'shift-mgmt',
      'tax-config',
      'exchange-rate-config',
      'promo-mgmt',
      'mobile-open',
      'visible',
      'settings-topology-container',
      // Visibility-hidden modifier classes for revert button & save-dot.
      // These are constructed via template-literal class toggling in
      // SettingsPage.tsx, so the static parser can't extract them.
      // Sync status classes used in SettingsPage.tsx
    ],
    // These three modifiers are not another component's classes -- this entry's own
    // code composes them. features/settings/sections/SyncSection.tsx:296 renders one
    // span whose className is a single template literal emitting
    // `settings-sync-expiry-badge` plus `settings-sync-expiry-badge--` and an
    // interpolated tone, tone is a closed union of exactly good/warn/critical declared
    // at :22, produced by the ternary at :40-41 with the matching literals at :31, :35
    // and :51, and the three rules are real -- SettingsPage.css:1010, :1015, :1020. So
    // they were live-by-composition while sitting in a field whose stated warrant is
    // that the name belongs to ANOTHER sheet: the device for runtime composition is
    // dynamicClassPrefixes, and one value replaces three. The verdict does not change
    // tonight -- the extractor strips the interpolation and keeps only the base, which
    // means case 1 can never see the composed name and so can never flag it, while
    // case 3 sees three defined rules with no reference and needs SOME shield; any
    // shield states the wrong thing, and this is the one that can be checked by
    // deleting it.
    // memo-stack backs this sheet's clearance band for the fixed memo stack
    // (body:has(.memo-stack) .settings-footer). MEASURED 2026-10-01 by
    // ui/e2e/memo-overlay.spec.ts: the settings route is FULLSCREEN, so no shell
    // ancestor moves the stack, and it sits on the viewport's bottom-left - exactly
    // where .settings-footer is a fixed-height bar. elementFromPoint at the
    // stack's own buttons returned the footer.
    //
    // The stack is a SIBLING of this page under #root, so its class can never
    // appear in the settings markup, and extractClassSelectors mints memo-stack
    // from the :has() selector in THIS sheet. dynamicClassPrefixes rather than
    // externalClasses for the reason the WorkspaceHome entry documents at :913 -
    // a whole-name entry is not a wildcard, so the prefix excuses exactly
    // memo-stack and nothing else.
    //
    // A second entry for one class is not duplication: WorkspaceHome.css and this
    // sheet each carry their own band, and each guard entry describes its own sheet.
    dynamicClassPrefixes: [ 'settings-sync-expiry-badge--good', 'settings-sync-expiry-badge--warn', 'settings-sync-expiry-badge--critical', 'memo-stack'],
  },

  {
    name: 'DataManagementScreen',
    tsx: 'settings/DataManagementScreen.tsx',
    css: ['settings/DataManagementScreen.css'],
    // BackupSection.tsx carries the data-mgmt-backup-* markup and its flash modifier,
    // moved out of the screen in DataManagement slice 3; unregistered, the guard
    // reads those classes as dead CSS.
    // RestoreSection.tsx (C8 slice S5b) is the same case: its data-mgmt-restore-*
    // classes are styled by this sheet but live in the section, not the screen.
    additionalTsx: ['settings/components/BackupSection.tsx', 'settings/components/ImportSection.tsx', 'settings/components/ExportSection.tsx', 'settings/components/RestoreSection.tsx'],
    // dynamicClassPrefixes: ['data-mgmt-toast--'] struck 2026-09-15 · DSH · an inert allowance, retired with evidence rather than quietly deleted: the family it muted was removed by f16c7ead5 (2026-07-09, 0 inserted / 38 deleted on settings/DataManagementScreen.css), and today 0 rules match it in 137 sheets and 0 composition sites exist in any walked source. The strings that survive as data-mgmt-toast-* in useBackupStatus.ts, useExportWizard.ts, useImportWizard.ts and settings.ftl are Fluent message IDs with ONE dash, not class names. Re-derive: git grep -n data-mgmt-toast-- -- ui/src ui/e2e (1 hit, this comment). Graded by the prefix arm at the foot of this file.
    knownDynamicFragments: [
      // Template-literal parameters inside flashRows.has() that the
      // static class-name parser falsely extracts as class names.
      'import-preview',
      'backup',
    ],
  },
  {
    name: 'FeatureToggleScreen',
    tsx: 'settings/FeatureToggleScreen.tsx',
    css: ['settings/FeatureToggleScreen.css'],
    dynamicClassPrefixes: [ 'feature-toggle-item', 'feature-toggle-item--flash-enabled', 'feature-toggle-item--flash-disabled', 'feature-toggle-checkmark--enabled', 'feature-toggle-checkmark--disabled' ], // 2026-09-15 · DSH: 'feature-toggle-item' stood here TWICE in one field -- a repeated value waives no extra rule and only made the field read wider than it is. What it hid: nothing. Both flash rules are named now (:258, :262 of FeatureToggleScreen.css), so the stem's 2 credits became 2 whole names and a third variant reads dead.
  },

  // ── Shifts ────────────────────────────────────────────
  {
    name: 'ShiftManagementScreen',
    tsx: 'shifts/ShiftManagementScreen.tsx',
    css: ['shifts/ShiftManagementScreen.css'],
    dynamicClassPrefixes: [ 'shift-mgmt-status-badge--open', 'shift-mgmt-status-badge--closed', 'shift-mgmt-close-info'],
  },

  {
    name: 'SettingsSelect',
    tsx: 'settings/SettingsSelect.tsx',
    css: ['settings/SettingsSelect.css'],
  },

  {
    name: 'DiagnosticsSection',
    tsx: 'settings/sections/DiagnosticsSection.tsx',
    css: ['settings/sections/DiagnosticsSection.css'],
    // Shape #1: this component's markup leans on the settings scaffold it renders
    // inside, and every leaner is backed. It uses 12 names, its own sheet defines 7,
    // and the 5 remaining -- settings-section-title (:90), settings-form (:94),
    // settings-hint (:95, :111) -- are defined at SettingsPage.css:638, :645 and :977
    // respectively, with settings-field and settings-field--horizontal at :714 and :720.
    // No other sheet in src/ defines any of the five, so the cite is what check (iii)
    // asks for: a complete backing, not a partial one, and no name dropped into
    // externalClasses to dodge it (that field is filtered OUT of the leaner set, so a
    // name parked there is proved by nothing). Dead-rule check walks the sheet alone:
    // all 7 of its rules are referenced here, so 0 findings. The sibling row
    // The row this entry nearly refused for the wrong reasons is registered below, and
    // two of the three reasons given at 79466dc63 were mine and were wrong: server-status is
    // not a class but the argument of triggerFlash('server-status') at LicenseSettings.tsx:156
    // and :230, read back at :423 and :473 through flashRows.has('server-status') -- the parser
    // false positive knownDynamicFragments documents -- and the four settings-license-value--tier-
    // rules are not dead but composed at :352 and :478 in a template literal, which is what
    // dynamicClassPrefixes is for. Only the first reason stood: settings-license-row--warning
    // at :526 had no rule anywhere. A cite is all-or-nothing under check (iii), so the row could
    // not land on a partial backing and the sheet could not be cited for a name no sheet defines;
    // the define and the devices now land together, which is what paid it off.
    parentCss: ['settings/SettingsPage.css'],
  },

  {
    name: 'LicenseSettings',
    tsx: 'settings/LicenseSettings.tsx',
    // OverQuotaCard.css added 2026-10-07: this screen mounts <OverQuotaCard /> at
    // :662, and that component now imports a sheet of its own. It is cited HERE
    // rather than given a SCREENS entry because OverQuotaCard is not a screen —
    // it has no route, no registerPage and no nav item; it is a card this page
    // renders, the same shape as the sections listed under SettingsPage.
    //
    // The sheet was created by the fix that defined the card's seven previously
    // undefined classes. A NEW sheet may not join BASELINE_UNCITED, so this cite
    // is the required companion to that change; the missing cite is why this
    // check reported it.
    css: ['settings/LicenseSettings.css', 'settings/OverQuotaCard.css'],
    // The card's markup, so its own sheet's rules are reachable from the entry
    // that cites it. Without this the whole quota family grades dead — the
    // dead-class walk reads markup, never the cited sheet's selector list.
    additionalTsx: ['settings/OverQuotaCard.tsx'],
    // Shape #1 again, and it is complete: the component uses 31 names, its own sheet defines
    // 30 and 26 of those are the same, leaving 5 leaners -- settings-section-title (:288, :344),
    // settings-form (:345) and settings-error, at SettingsPage.css:638, :645 and :997. No other
    // sheet defines any of the three. The two that are not classes at all go to their own fields
    // rather than being muted into nothing: server-status is a flash-row KEY passed to
    // triggerFlash at :156 and :230 and compared at :423 and :473, never a selector, and
    // settings-license-value--tier-free/pro/premium/enterprise are built at :352 and :478 as
    // `settings-license-value--tier-${payload.tier_key}`, so the prefix is cited for what it is
    // and the four rules stay graded for every other name. The fifth leaner was real CSS debt:
    // settings-license-row--warning at :526 had no rule in this repo, so the row rendered
    // unstyled; it is defined in this sheet at :194 beside its sibling --status modifier, from
    // which it takes the single-declaration shape, and the register could not have landed without
    // that define because check (iii) grades a cite all-or-nothing.
    parentCss: ['settings/SettingsPage.css'],
    dynamicClassPrefixes: [ 'settings-license-value--tier-free', 'settings-license-value--tier-pro', 'settings-license-value--tier-premium', 'settings-license-value--tier-enterprise'], // settings-license-value--tier-plus struck 2026-09-15 · DSH · 0 rules (LicenseSettings.css defines -free/-pro/-premium/-enterprise at :244/:249/:254/:259) and 0 composition sites; the name is built as settings-license-value--tier- plus payload.tier_key, so if a plus tier is ever real the missing piece is the CSS rule, not this mute. Graded by the prefix arm at the foot of this file.
    knownDynamicFragments: ['server-status'],
  },
  {
    // The review screen, registered 2026-10-07. It had NO SCREENS entry: it is
    // the 'sync-conflicts' settings route (screens/registry.ts:70 lazy-imports
    // it), and it imported only the shared placeholder sheet, so nothing graded
    // its markup and its own nine classes went unnoticed while being undefined
    // in every sheet in the tree.
    //
    // Both sheets below are NEW, and a new stylesheet may not join
    // BASELINE_UNCITED, so landing them requires this entry in the same commit.
    name: 'SyncConflictReviewScreen',
    tsx: 'sync/SyncConflictReviewScreen.tsx',
    css: [
      'settings/screens/screens-placeholder.css',
      'sync/SyncConflictReviewScreen.css',
      'sync/components/ConflictDiffViewer.css',
    ],
    // The viewer is its own component and carries the conflict-diff__* names;
    // the screen only mounts it, so its markup must be walked from here.
    additionalTsx: ['sync/components/ConflictDiffViewer.tsx'],
    // Composed at runtime from the row's own severity:
    // `conflict-diff__severity conflict-diff__severity--${conflict.severity}`
    // (ConflictDiffViewer.tsx:49). The static walk cannot see either tail, so
    // both rules graded dead. This is the genuine composed-at-runtime case the
    // field exists for — the rest of that component's names are literals and
    // stay graded.
    dynamicClassPrefixes: ['conflict-diff__severity--'],
  },
  {
    name: 'SyncConflictsPanel',
    tsx: 'settings/SyncConflictsPanel.tsx',
    css: ['settings/SyncConflictsPanel.css'],
    // Registered 2026-10-04: the sheet shipped with peer commit ce1098170 (the
    // sync payload inspector) and no entry cited it, so this check reported it
    // uncited. Shape #1, and it is COMPLETE: the panel imports its own sheet at
    // :12 and every name it composes is defined there, including
    // `sync-conflicts-table` at :40 — so no parent is owed anything. No
    // `parentCss` is carried deliberately: an earlier draft cited
    // SettingsPage.css out of habit and the vacuous-citation check rejected it,
    // which is the correct answer. The panel mounts inside the settings shell,
    // but mounting is not borrowing.
  },

  // ── Locations (moved from stores/ in the Store→Location rename) ──
  {
    name: 'MultiStoreDashboardScreen',
    tsx: 'locations/MultiStoreDashboardScreen.tsx',
    css: ['locations/MultiStoreDashboardScreen.css'],
  },
  {
    name: 'TerminalStatusPanel',
    tsx: 'locations/TerminalStatusPanel.tsx',
    css: ['locations/TerminalStatusPanel.css'],
  },

  // ── Tables ────────────────────────────────────────────
  {
    name: 'TableManagementScreen',
    tsx: 'tables/TableManagementScreen.tsx',
    css: ['tables/TableManagementScreen.css'],
    dynamicClassPrefixes: [ 'tables-table--circle', 'tables-table--square', 'tables-table--rectangle', 'tables-table--booth', 'tables-table--available', 'tables-table--occupied', 'tables-table--cleaning', 'tables-table--reserved'],
    // `btn` (added 2026-10-16). tables/TableManagementScreen.css:746 carries
    // `.tables-detail-actions .btn` -- a DESCENDANT rule whose subject is `btn`, a class
    // this screen's own TSX never spells out. The children of
    // `<div className="tables-detail-actions">` (TableManagementScreen.tsx:1335) are
    // <Button> elements, and Button.tsx:112-121 prepends `btn` to every className it
    // renders, so the rule matches live elements and is NOT dead. The base rule lives at
    // theme/components.css:9, outside this entry's own sheet, which is what the field
    // requires. The reachability walk reads this screen's TSX and cannot see a class
    // contributed by an imported component -- the limitation the resolver states and
    // tests at screenExtraction.utils.test.ts:515.
    // Round 57: the sheet now scopes `.tables .btn--primary` for the AA
    // accent-ink fill. `btn--primary` is applied by the shared Button, never
    // written literally in this TSX, so cite it too (precedent: ReceiptPreview).
    externalClasses: ['btn', 'btn--primary'],
  },

  // ── Tax ───────────────────────────────────────────────
  {
    name: 'TaxConfigurationScreen',
    tsx: 'tax/TaxConfigurationScreen.tsx',
    css: ['tax/TaxConfigurationScreen.css'],
  },

  // ── Terminals ─────────────────────────────────────────
  {
    name: 'TerminalManagementScreen',
    tsx: 'terminals/TerminalManagementScreen.tsx',
    css: ['terminals/TerminalManagementScreen.css'],
  },

  // ── Workspaces ────────────────────────────────────────
  {
    name: 'WorkspaceHome',
    tsx: 'workspaces/WorkspaceHome.tsx',
    css: ['workspaces/WorkspaceHome.css'],
    // The ToolCard/ToolsCategoryGrid extraction (agents-2, 09-13): the
    // workspace-tool-* classes moved WITH the JSX into these children —
    // the styles still live in the screen's CSS, so the reachability
    // walk must read the children to see them.
    additionalTsx: [
      'workspaces/components/ToolsCategoryGrid.tsx',
      'workspaces/components/ToolCard.tsx',
    ],
    // `memo-stack` (added 2026-09-30) backs the clearance band
    // `body:has(.memo-stack) .ws-main` at WorkspaceHome.css:270 — the picker's
    // last Tools row was unreachable while a memo bubble was pending, because
    // .memo-banner-open re-enables pointer-events on the bubble body and
    // physically covered the one card that routes into the admin workspace.
    // The stack is a SIBLING of this page under #root, so its class can never
    // appear in the picker's markup.
    //
    // dynamicClassPrefixes, not externalClasses, for the reason the
    // StaffManagementScreen entry documents (moved there 2026-09-29): the
    // ledger case at :2553 requires an externalClasses value to be defined
    // OUTSIDE the entry's own css, and `extractClassSelectors` now mints
    // `memo-stack` from the `:has()` selector in THIS sheet. A whole-name entry
    // is not a wildcard, so the prefix excuses exactly `memo-stack`.
    dynamicClassPrefixes: [ 'ws-color-admin', 'ws-color-kds', 'ws-color-restaurant-pos', 'ws-color-store-pos', 'ws-color-warehouse', 'role-badge--owner', 'role-badge--manager', 'role-badge--staff', 'role-badge--auditor', 'role-badge--custom', 'role-badge--default', 'memo-stack'],
    externalClasses: [
      'workspace-card--active',
      'workspace-card-ripple',
    ],
  },

  // ── Kiosk ─────────────────────────────────────────────
  {
    name: 'KioskScreen',
    tsx: 'kiosk/KioskScreen.tsx',
    css: ['kiosk/KioskScreen.css'],
  },

  // ── Sales (those with a single companion CSS) ─────────
  {
    name: 'SalesDashboardScreen',
    tsx: 'sales/SalesDashboardScreen.tsx',
    css: ['sales/SalesDashboardScreen.css'],
  },
  {
    name: 'SalesHistoryScreen',
    tsx: 'sales/SalesHistoryScreen.tsx',
    css: ['sales/SalesHistoryScreen.css'],
    // The Actions column header labels itself with the global visually-hidden
    // utility (.sr-only in theme/components.css) instead of an aria-label on an
    // empty <th>, which axe reports as empty-table-header. Cited as a parent
    // sheet, not muted, the same way SessionLockScreen does above.
    parentCss: ['../theme/components.css'],
    // `btn` (added 2026-12-17): the detail modal's actions are <Button>
    // elements, so the sheet's new `.sales-history-modal .btn` descendant
    // rule matches live elements even though the TSX never spells the class
    // out (Button.tsx prepends it). Same shape as TableManagementScreen's
    // `.tables-detail-actions .btn` cite above.
    externalClasses: ['btn'],
  },
  {
    name: 'VoidOrdersScreen',
    tsx: 'sales/VoidOrdersScreen.tsx',
    css: ['sales/VoidOrdersScreen.css'],
    // R3: cites the shared pager block — see the ProductManagementScreen note.
    parentCss: ['../theme/components.css'],
  },
  {
    name: 'EodReportScreen',
    tsx: 'sales/EodReportScreen.tsx',
    css: ['sales/EodReportScreen.css'],
  },
  {
    name: 'RefundModal',
    tsx: 'sales/RefundModal.tsx',
    css: ['sales/RefundModal.css'],
    // `btn` (added 2026-12-17): Cancel / Process Refund and Done are <Button>
    // elements, so the sheet's `.refund-actions .btn, .refund-done .btn`
    // floor rules match live elements the static walk cannot see.
    externalClasses: ['btn'],
  },
  {
    name: 'PriceOverrideModal',
    tsx: 'sales/PriceOverrideModal.tsx',
    css: ['sales/PriceOverrideModal.css'],
    dynamicClassPrefixes: [ 'price-override-pin-dot--filled'],
  },
  {
    // Item modifier modal — a self-contained stylesheet closure, the same
    // shape as KdsRoutingRulesEditor and PriceOverrideModal above: its sheet
    // (sales/components/ItemModifierModal.css) holds 45 rules / 36 distinct
    // class names and the ONLY consumer of any of them is this one .tsx,
    // which imports its own sheet at :7. Verified by walking every .tsx
    // under src/features: no other file names a class the sheet defines.
    // It is mounted by retail/RetailPosScreen.tsx (import :16, render :1770),
    // NOT by sales/PosScreen.tsx, whose own markup contains zero modifier-
    // literals — which is why this is its own unit and not a line inside the
    // PosScreen entry. No parentCss: all 31 className sites are modifier-*.
    // No dynamicClassPrefixes either: the six state names are complete quoted
    // literals at :293,:321 and :322, so the parser reaches them unaided.
    // It could not be registered until 0265b84b8 gave modifier-price-label
    // (:300) and modifier-price-value (:309) their base rules — an earlier
    // trial of this exact entry went red on case 1 with those two names and
    // was reverted rather than muted; see the PosScreen bullet below.
    name: 'ItemModifierModal',
    tsx: 'sales/components/ItemModifierModal.tsx',
    css: ['sales/components/ItemModifierModal.css'],
  },
  {
    // Split Bill by Item (the pre-bill / table-transfer / split-bill feature).
    // Landed with its .css and .tsx but WITHOUT this entry, so the sheet sat
    // uncited — the "a new stylesheet may not join a shrink-only list" case the
    // uncited-sheet case names. Authored here rather than added to
    // BASELINE_UNCITED, which is for a sheet nobody has read.
    name: 'SplitBillModal',
    tsx: 'sales/components/SplitBillModal.tsx',
    css: ['sales/components/SplitBillModal.css'],
  },
  {
    name: 'PosScreen',
    tsx: 'sales/PosScreen.tsx',
    // The fence of this measurement is the screen's own import block:
    // PosScreen.tsx:46-52, seven sheets, 2,562 lines of CSS, and no other
    // .css in the tree shares a single class name with them (measured: 149
    // distinct names across the seven, zero appearing in two of them).
    css: [
      'sales/PosScreen.css',
      'sales/CartPanel.css',
      'sales/CartPanelLineItem.css',
      'sales/CartPanelFooterTotals.css',
      'sales/CartPanelActions.css',
      'sales/CartPanel.brand.css',
      'sales/CartPanelCourseBar.css',
    ],
    // Each of these seven is imported by PosScreen.tsx or by CartPanel.tsx, none
    // imports a stylesheet of its own, and all are styled from the seven
    // sheets above — which is what additionalTsx exists for.
    additionalTsx: [
      'sales/components/CartPanel.tsx',
      'sales/components/CartLineItem.tsx',
      'sales/components/CartFooterTotals.tsx',
      'sales/components/CartActionBar.tsx',
      'sales/components/CourseSelectorBar.tsx',
      'sales/components/ShiftModals.tsx',
      'sales/components/OpenBillModals.tsx',
    ],
  },
  {
    name: 'PaymentModal',
    tsx: 'sales/PaymentModal.tsx',
    css: ['sales/PaymentModal.css'],
    // CARD_TENDER_PANEL: the EDC terminal selector renders `btn btn--sm
    // btn--primary/--secondary` for its terminal chips (CardTenderPanel.tsx:104)
    // and the modal shell renders `btn` on its own actions. The whole family is
    // defined once in theme/components.css, which BOTH entry points import
    // (main.tsx:7 desktop, main.mobile.tsx:4 tablet), so those four names are a
    // real global dependency rather than a rule this feature's sheet owes — the
    // same cite, for the same reason, that eight other entries already carry
    // (:266 PosScreen, :316 KdsScreen, :337 CustomerManagementScreen and
    // siblings). Case 1 resolves against css UNION parentCss, so the cite answers
    // the used-vs-defined question; cases 2 and 3 keep walking PaymentModal.css
    // alone, so the shared sheet is never graded for dead or duplicate rules
    // through this entry.
    parentCss: ['../theme/components.css'],
    dynamicClassPrefixes: [
      'payment-overlay--enter', 'payment-overlay--exit', 'payment-modal--enter', 'payment-modal--exit',
      // The tender grid composes its modifier from the method key at :1801 --
      // `payment-method-label--${m}` -- so the four literal modifiers the sheet
      // styles (--cash, --qris, --card, --credit) never appear verbatim in the
      // TSX. They are reachable at runtime; the static extractor cannot see the
      // interpolation, which is what this field is for.
      'payment-method-label--',
    ],
    // The modal renders <ReceiptPreview> at :1549, and that component applies
    // `receipt-preview` from its OWN sheet (ReceiptPreview.tsx:66 imports
    // ReceiptPreview.css). PaymentModal.css only ever SELECTS it, from the
    // `:has(.receipt-preview)` width rule at :151 -- an ancestor selector
    // reaching into a child's class, which is a real cross-component reference
    // rather than a rule this sheet owes and never uses.
    externalClasses: ['receipt-preview'],
    additionalTsx: [
      'sales/payment/CashTenderPanel.tsx',
      'sales/payment/CardTenderPanel.tsx',
      'sales/payment/QrisTenderPanel.tsx',
      'sales/payment/SplitTenderRows.tsx',
      'sales/payment/LoyaltyTenderPanel.tsx',
      // payment-customer-* markup left PaymentModal.tsx in 2b456338b. The
      // receiving file imports no sheet of its own — its own :40 comment names
      // ../PaymentModal.css, which the modal imports once for the whole
      // surface — so without this line the guard calls all six rules dead:
      // todo-refactor-kds-agents-merged.md:115 firing on a live extraction,
      // measured here as 1 failed | 211 passed before the line was added.
      'sales/components/PaymentModalCustomerBadge.tsx',
      // payment-pay-later-* left PaymentModal.tsx for its own panel component
      // afterwards, the same shape as the line above and the same guard clause
      // (todo-refactor-kds-agents-merged.md:115): the markup moved, so the
      // extraction list must name the receiving file in the same change-set.
      // PayLaterTenderPanel.tsx imports no sheet of its own — PaymentModal.tsx
      // imports ../PaymentModal.css once for the whole surface — so without this
      // line the guard calls all 19 payment-pay-later-* rules dead.
      'sales/payment/PayLaterTenderPanel.tsx',
    ],
  },
  // PaymentModal WAS deliberately NOT registered, and this note is what
  // kept that gap from being silent. Its companion sheet
  // (sales/PaymentModal.css, 1,165 lines) and its 1,912-line TSX were
  // read by NO check in this file — precisely the blind spot the header
  // describes. The entry ABOVE closes it, twelve commits later; what
  // follows stays as the record of why it could not be landed when it
  // was measured, and each finding is marked with what paid it off.
  // Attempting the entry that pass — tsx + css + the four extracted
  // tender panels (payment/CashTenderPanel, CardTenderPanel,
  // QrisTenderPanel, SplitTenderRows) — produced two findings, and
  // neither was a runtime-composed modifier that dynamicClassPrefixes
  // could excuse:
  //   1. HARD, case "every className used in PaymentModal has a CSS rule
  //      defined": payment-method-name (PaymentModal.tsx:1544,:1581),
  //      payment-qris-upgrade (payment/QrisTenderPanel.tsx:57) and
  //      payment-qris-btn--dynamic (same file,:90) were static
  //      classNames with NO rule in any .css in the repo (verified that
  //      pass:
  //      git grep '\\.(payment-method-name|payment-qris-upgrade|payment-qris-btn--dynamic)'
  //      over ui/src returned 0 css hits). Unstyled markup, not parser
  //      blindness — and dynamicClassPrefixes cannot reach this check
  //      anyway, since a prefix only suppresses the dead-class walk.
  //      PAID OFF, all three, in this same sheet: 448839397 put
  //      .payment-method-name at PaymentModal.css:180 and the checked
  //      variant at :184; 4ea4f482b put .payment-qris-upgrade at :638,
  //      .payment-qris-btn--dynamic at :681 with :697 and :707 behind it.
  //      Re-grepped before this entry landed: 6 hits, all in
  //      PaymentModal.css. Case 1 now passes with no exemption at all.
  //   2. SOFT-BUT-FAILING, case "every className defined in CSS is
  //      reachable from PaymentModal": the twelve payment-loyalty-*
  //      rules. These are NOT debt: payment/LoyaltyTenderPanel.tsx
  //      renders them (mounted at PaymentModal.tsx:36,:1703 since
  //      6ddf49f1e). They are the rule at
  //      todo-refactor-kds-agents-merged.md:115 firing exactly as
  //      designed — markup left the screen, the extraction did not
  //      append its new file to this list, so ten-plus live classes
  //      read as dead CSS.
  // Both steps are now done, and neither was taken inside a test file:
  // step 1 by the two sales commits named above, step 2 by this entry,
  // which lists all five panels in additionalTsx plus the extracted
  // customer badge (2b456338b) — including
  // payment/LoyaltyTenderPanel.tsx, whose twelve payment-loyalty-*
  // rules finding 2 named. The prefix pair the pass predicted is exactly
  // what the entry carries: 'payment-overlay--' and 'payment-modal--',
  // each covering the enter/exit pair and nothing else
  // (PaymentModal.css:17,:21,:49,:53). Nothing was swallowed to get
  // green — the two prefixes are the only exemption this entry holds.
  //
  // MEASURED, not asserted. With the entry in: 209 passed (209), exit
  // 0, from 206 — three cases, one per entry, per the CASE ARITHMETIC
  // form at the head of this file (68 entries now). Load-bearing proof
  // for the fifth panel, done the way the header asks: deleting the
  // single line 'sales/payment/LoyaltyTenderPanel.tsx' from additionalTsx
  // and re-running gave 1 failed | 208 passed (209) with 'Dead classes:
  // payment-loyalty-section, payment-loyalty-balance, payment-loyalty-
  // label, payment-loyalty-value, payment-loyalty-redeem-btn, ...' — all
  // twelve, i.e. finding 2 firing exactly as designed. Restored, 209.
  // sales/PaymentModal.css left BASELINE_UNCITED in the same commit, so
  // the array reads 48 -> 47 and the coverage case stays green.
  //
  // THREE OTHER CANDIDATES WERE MEASURED ON THAT PASS, and they have come
  // apart three different ways since: one landed, one was a FALSE finding
  // born of a scoping error, one is not reachable at all.
  //   - memo/MemosScreen.tsx — **LANDED**, at the foot of this list. What
  //     blocked it here was real and got PAID rather than muted: the
  //     registration failed case 1 on two genuinely undefined classes,
  //     bare memos-form and memos-field, which no .css defined — measured
  //     live, not by probe: 1 failed | 189 passed (190), "MemosScreen:
  //     className(s) used but not defined: memos-form, memos-field".
  //     69324986e then deleted both bare names from the markup (the form
  //     element and its onSubmit survived at MemosScreen.tsx:315; the four
  //     grid children kept the real layout name memos-field--full at
  //     :318,:379) and e9162a84 ran five memo suites green over it. The
  //     one prefix 'memos-badge--' stays load-bearing, for the four
  //     runtime-composed states at MemosScreen.css:289,:294,:299,:304.
  //     Re-measured with the entry in: 203 passed (203), zero failures.
  //   - sales/PosScreen.tsx — **LANDED**, and measured twice on a clean
  //     denominator before it did. The two numbers this bullet used to
  //     carry were both wrong: the 34 undefined modifier-* was a SCOPING
  //     ERROR (that trial appended components/ItemModifierModal.tsx to
  //     additionalTsx, a subtree with its own sheet, mounted by
  //     retail/RetailPosScreen :16,:1770 and never by PosScreen — whose
  //     markup holds zero modifier- literals, grep -c = 0), and the
  //     '55 dead + 1 undefined' it cites has NEVER reproduced: measured
  //     against the screen's own import fence (PosScreen.tsx:46-52 = seven
  //     sheets, 2,562 CSS lines, 149 distinct class names, none shared
  //     between two of the seven), walk A — PosScreen.tsx alone, 749
  //     lines, no additionalTsx — gave **0 undefined and 148 dead**, and
  //     every one of the 148 is a pos-cart-*/pos-shift-*/pos-hold-*/
  //     pos-held-*/pos-close-shift-* name belonging to a component that
  //     shares these sheets, i.e. todo-refactor-kds-agents-merged.md:115
  //     firing as designed, not debt. Walk B — the same seven sheets with
  //     those seven components in additionalTsx, each named above — gave
  //     **0 undefined, 0 dead**, 212 passed (212), exit 0. No rule was
  //     deleted and no class muted to get there; the only exemptions the
  //     entry holds are none — no parentCss, no prefixes, no external
  //     classes. Seven BASELINE_UNCITED paths left with it (47 -> 40):
  //     that is coverage, not arithmetic — case 3 grades all seven sheets
  //     on every run, so a dead rule in any of them fails this entry.
  //   - inventory/TransactionLogScreen.tsx — NOT REACHABLE: the only
  //     importers are in __tests__ (inventory/register.tsx mounts
  //     InventoryAdjustmentScreen and StockCountsFlow, never this; no
  //     route names it). Registering it would have bought a green over
  //     markup no user can reach, which is a worse outcome than the
  //     blind spot it closes. It stays out until someone shows the
  //     mount.

  // ── Reports ───────────────────────────────────────────
  {
    name: 'DashboardScreen',
    tsx: 'reports/DashboardScreen.tsx',
    css: ['reports/DashboardScreen.css'],
    // `card`/`card-body` belong to the global Card component stylesheet;
    // `dashboard-kpi-delta--` modifiers are built via template literal.
    externalClasses: ['card', 'card-body'],
    // dashboard-debt-* markup left DashboardScreen.tsx for DebtRemindersCard.tsx,
    // which DashboardScreen.tsx:632 mounts. The card imports no sheet of its own —
    // it renders inside DashboardScreen.css's surface — so without this line the
    // guard calls all 14 dashboard-debt-* rules dead. Same shape as PaymentModal's
    // payment-customer-* and payment-pay-later-* entries above.
    additionalTsx: ['reports/DebtRemindersCard.tsx'],
    dynamicClassPrefixes: [ 'dashboard-kpi-delta--down'], // dashboard-kpi-delta--up struck 2026-09-15 · DSH · 0 rules (DashboardScreen.css defines only --down at :212) and 0 composition sites; the three sites at DashboardScreen.tsx:494/:509/:516 append --down only, so an up-delta renders unstyled rather than excused. Graded by the prefix arm at the foot of this file.
  },
  {
    name: 'InventoryReportScreen',
    tsx: 'reports/InventoryReportScreen.tsx',
    css: ['reports/InventoryReportScreen.css'],
  },
  {
    name: 'SalesReportScreen',
    tsx: 'reports/SalesReportScreen.tsx',
    css: ['reports/SalesReportScreen.css'],
  },

  // ── Gift Cards ─────────────────────────────────────────
  {
    name: 'GiftCardsScreen',
    tsx: 'gift-cards/GiftCardsScreen.tsx',
    css: ['gift-cards/GiftCardsScreen.css'],
    dynamicClassPrefixes: [ 'gift-card-txn-type--issue', 'gift-card-txn-type--topup', 'gift-card-txn-type--redeem', 'gift-card-txn-type--refund' ], // 2026-09-15 · DSH: struck the stem 'gift-card-status--' -- it credited 0 pairs and excused 0 dead names, because all four variants are written COMPLETE in the id map at features/gift-cards/GiftCardsScreen.tsx:336-337 and each owns a rule (:126/:131/:136/:142). A mute that waives nothing is not a claim, and it would have waived a fifth status silently.
    // The 11 gift-cards-modal-* values lived in externalClasses as another
    // component's work, and the file that does that work is real markup in this
    // feature: IssueGiftCardModal.tsx, which named none of the 11 in the screen file
    // and was not read by this entry at all -- grep for it in this file returned zero
    // occurrences before this line. additionalTsx is the device that says what the
    // mute only assumed: the walk now includes the file, so all 11 resolve through
    // the used-vs-defined check as names actually used, with no exemption and no
    // shield, and a future deletion of that markup will be reported instead of being
    // excused by a list nobody re-tests.
    additionalTsx: ['gift-cards/IssueGiftCardModal.tsx'],
  },

  // ── Stock Counting ─────────────────────────────────────
  {
    name: 'StockCountsScreen',
    tsx: 'inventory/StockCountsScreen.tsx',
    // 2026-09-16 · DSH · the badge family moved to inventory/StockCountBadge.css and THIS entry
    // cites it in `css`, not as parentCss: it is the family's owner, and it has no static leaner to
    // earn a parent cite -- its only use of the base is the class-builder local at
    // features/inventory/StockCountsScreen.tsx:56 (`const cls = \`sc-badge sc-badge--${status}\``),
    // applied bare at :142, a shape extractUsedClassNames cannot reach, so a trial parentCss here
    // was refused RED by the citation case with "citation is vacuous -- nothing this entry uses needs
    // it". Ownership says what is true instead: the four prefixes stay credited inside this entry's
    // own reach, and the base is still seen by the dead walk -- not through externalClasses, which is
    // struck here because the rule is now IN this citation, so the mute would claim the opposite --
    // but through resolveComposedClassNames, which credits the literal on the assigning line.
    // Detail and History, whose markup really does carry 'sc-badge' statically, cite the same sheet
    // as parentCss instead of borrowing it through StockCountsFlow.tsx's static import of the list.
    css: ['inventory/StockCountsScreen.css', 'inventory/StockCountBadge.css'],
    dynamicClassPrefixes: [ 'sc-badge--draft', 'sc-badge--in_progress', 'sc-badge--completed', 'sc-badge--cancelled'],
  },
  {
    name: 'StockCountDetail',
    tsx: 'inventory/StockCountDetail.tsx',
    css: ['inventory/StockCountDetail.css'],
    // Four sc-badge--* values struck 2026-09-16 · DSH · they were a copy of the sibling
    // screen's claim, not this entry's own. Evidence, all three citation shapes tried:
    // (a) inventory/StockCountDetail.css defines .sc-badge at :14 and ZERO sc-badge--* rules
    // (grep 'sc-badge' on that sheet returns the one line), so in the dead-class walk — which
    // reads ownIndex only, :1738 — the four prefixes excused nothing and the resolveComposed
    // call at :1680 could not compose them, since it composes against own sheet keys;
    // (b) citing inventory/StockCountsScreen.css as parentCss went RED at :2053 with
    // "citation is vacuous — nothing this entry uses needs it", because every name the detail
    // uses statically resolves in its own sheet (42 used, 37 own, 0 leaners);
    // (c) citing it in css went RED twice over — .sc-badge is then defined in two cited files
    // (case 2) and 17 of that sheet's list-screen rules became dead classes of this entry.
    // And the reach the prefix claimed is not there either: StockCountDetail.tsx:22 imports
    // './StockCountDetail.css' and nothing else; the family lives in StockCountsScreen.css
    // :116-119, imported by StockCountsScreen.tsx:14, credited by THAT entry above. So these
    // four muted another screen's classes — a hole in the ledger, not a finding about the tree.
    // What survives is what this sheet actually owns: sc-add-line-item-- (x1) and sc-diff- (x2).
    // Graded moves 108 -> 104; the floor at :2421 is untouched and 104 > 100.
    // The four sc-badge--* values are BACK at 2026-09-16 · DSH, and they are back as an OWNED
    // credit rather than a borrowed mute: the family now lives in inventory/StockCountBadge.css,
    // which this entry cites, so all four resolve inside this entry's own reach (css UNION
    // parentCss) and `sc-badge` is a real static leaner on that cite at StockCountDetail.tsx:243
    // -- the vacuous-citation guard has nothing to refuse. Graded climbs 104 -> 108.
    parentCss: ['inventory/StockCountBadge.css'],
    dynamicClassPrefixes: [ 'sc-badge--draft', 'sc-badge--in_progress', 'sc-badge--completed', 'sc-badge--cancelled', 'sc-add-line-item--', 'sc-diff-'],
    knownDynamicFragments: [
      // String-interpolated fragments in the skeleton table header that
      // the static class-name parser falsely extracts as CSS classes.
      // These are template-literal substrings like 'sc-lines-col-' + suffix.
      'sc-lines-col-',
      'sku',
      'name',
      'expected',
      'counted',
      'diff',
    ],
  },
  {
    name: 'StockCountForm',
    tsx: 'inventory/StockCountForm.tsx',
    css: ['inventory/StockCountForm.css'],
    // One composed variant, named whole: the only ternary is
    // `sc-type-btn ${countType === opt.value ? 'sc-type-btn--active' : ''}` at
    // features/inventory/StockCountForm.tsx:74, and inventory/StockCountForm.css carries
    // .sc-type-btn (:38), .sc-type-btn:focus-visible (:50) and .sc-type-btn--active
    // (:55) -- no second variant, so the bare 'sc-type-btn--' struck 2026-09-15 · DSH ·
    // excused a shape rather than a name: it would have waived a --pending or --done
    // rule the day someone added one, and .sc-type-btn itself never needed it, since a
    // name does not start with a longer prefix than itself.
    dynamicClassPrefixes: ['sc-type-btn--active'],
  },
  {
    name: 'StockCountHistory',
    tsx: 'inventory/StockCountHistory.tsx',
    css: ['inventory/StockCountHistory.css'],
    // One composed variant, named whole: 'sc-hist-item--sel' is the only interpolation
    // at features/inventory/StockCountHistory.tsx:157 and the only rule under the old
    // prefix at inventory/StockCountHistory.css:52. The sheet's other three names are
    // whole literals, not children of a family: .sc-hist-item at :39 (also :111, inside
    // the media block) and -- the :active variants at :138/:143 - -number at :57, -date at :61 -- none
    // of them was ever rescued by 'sc-hist-item--', which is why replacing it with one
    // name costs nothing and struck 2026-09-15 · DSH · removes an open grant.
    // This screen paints the same family at StockCountHistory.tsx:175 and declared none of
    // it -- a silent borrower whose badges were styled only through the flow's static import of
    // the list screen. The cite makes that dependency named; 'sc-badge' is its static leaner.
    parentCss: ['inventory/StockCountBadge.css'],
    dynamicClassPrefixes: ['sc-hist-item--sel'],
  },

  // ── Stock Transfers ────────────────────────────────────
  {
    name: 'StockTransfersScreen',
    tsx: 'stock-transfers/StockTransfersScreen.tsx',
    css: ['stock-transfers/StockTransfersScreen.css'],
    dynamicClassPrefixes: [ 'stock-transfers-badge--draft', 'stock-transfers-badge--pending', 'stock-transfers-badge--in_transit', 'stock-transfers-badge--received', 'stock-transfers-badge--cancelled'],

  },

  // ── Purchasing ─────────────────────────────────────────
  {
    name: 'SuppliersScreen',
    tsx: 'purchasing/SuppliersScreen.tsx',
    css: ['purchasing/SuppliersScreen.css'],
    dynamicClassPrefixes: [ 'suppliers-badge--active', 'suppliers-badge--inactive'],
  },
  {
    name: 'PurchaseOrdersScreen',
    tsx: 'purchasing/PurchaseOrdersScreen.tsx',
    css: ['purchasing/PurchaseOrdersScreen.css'],
    // This screen mounts ReceivePoModal, whose markup and rules are that
    // component's own work (ReceivePoModal.css, registered as its own entry
    // below) — a cross-component reference, not a rule this sheet owes.
    externalClasses: [
      'receive-po-backdrop', 'receive-po-modal', 'receive-po-header',
      'receive-po-title', 'receive-po-close-btn', 'receive-po-body',
      'receive-po-summary', 'receive-po-summary-row', 'receive-po-summary-label',
      'receive-po-summary-value', 'receive-po-summary-value--amount',
      'receive-po-terms-group', 'receive-po-terms-label',
      'receive-po-terms-options', 'receive-po-term-card',
      'receive-po-term-card--selected', 'receive-po-term-title',
      'receive-po-term-desc', 'receive-po-on-account-fields',
      'receive-po-field', 'receive-po-field-label', 'receive-po-input',
      'receive-po-error', 'receive-po-footer',
    ],
    dynamicClassPrefixes: [ 'po-status--draft', 'po-status--pending', 'po-status--approved', 'po-status--received', 'po-status--cancelled'],
  },
  {
    name: 'PurchaseOrderForm',
    tsx: 'purchasing/PurchaseOrderForm.tsx',
    css: ['purchasing/PurchaseOrderForm.css'],
  },
  // The three entries below close the "uncited sheet" arm rather than joining
  // BASELINE_UNCITED, which is shrink-only and must not take a new sheet. Each
  // sheet was already live and imported by a reachable component; what they
  // lacked was an entry naming them, so no check in this file ever read them.
  {
    name: 'ReceivePoModal',
    tsx: 'purchasing/ReceivePoModal.tsx',
    css: ['purchasing/ReceivePoModal.css'],
  },
  {
    name: 'VendorBillsScreen',
    tsx: 'purchasing/VendorBillsScreen.tsx',
    css: ['purchasing/VendorBillsScreen.css'],
    // The pay/write-off dialogs reuse the ReceivePoModal input surface. The
    // used-but-not-defined case resolves against own css UNION parentCss (it
    // does not read externalClasses), so the sheet is cited as a parent — the
    // same device the shared-pager and components.css cites use.
    parentCss: ['purchasing/ReceivePoModal.css'],
    // The status modifier is built inline at :297 from p.status; the four
    // variants each own a rule in the sheet (:143-:162).
    dynamicClassPrefixes: [
      'vendor-bill-status-badge--open',
      'vendor-bill-status-badge--partial',
      'vendor-bill-status-badge--paid',
      'vendor-bill-status-badge--written_off',
    ],
  },

  // ── Restaurant ─────────────────────────────────────────
  {
    // The restaurant POS settings sub-screens landed by b3e68d5c7
    // ("feat(resto-pos): add receipts and payments configuration sub-screens",
    // 2026-09-29) with a SHARED sheet and no SCREENS entries, which is the one
    // shape the coverage case refuses: a new stylesheet may not join
    // BASELINE_UNCITED, so its css, tsx and entries have to land together.
    // Both screens are mounted from sales/PosScreen.tsx:663/:684 behind the
    // `restaurant` workspace type, so they are reachable, not dead.
    //
    // css is the SHARED sheet and both entries cite it: that is what the sheet
    // is for (its own header says so), and the two screens each own no sheet of
    // their own. Cases 2 and 3 walk that one sheet per entry, so a name only the
    // OTHER screen renders reads dead here — restaurant-rail-* and
    // restaurant-static-qr-box are the current examples, defined for the
    // payments rail and claimed by the Payments entry below rather than muted
    // in this one. Nothing is exempted in either entry.
    name: 'RestaurantReceiptsScreen',
    tsx: 'restaurant/screens/RestaurantReceiptsScreen.tsx',
    css: ['restaurant/screens/RestaurantSettingsScreens.css'],
    // The sheet is SHARED with RestaurantPaymentsScreen, and the dead-class walk
    // reads this entry's markup plus additionalTsx — so the rail, QR and loading
    // names live only in the sibling and would grade as dead from here. Listing
    // the sibling is the line-82 rule for markup that belongs to the same
    // change-set: "when markup moves OUT of a registered screen, append the
    // receiving component to that entry's additionalTsx in the same change-set".
    // Both screens landed together in b3e68d5c7 against this one sheet, and each
    // entry names the other's file rather than muting 9 rules one by one.
    // Plus the THIRD consumer of this same sheet. RestaurantSettingsScreen.tsx
    // renders .resto-settings-cards-list and .resto-settings-group-card, which no
    // other entry's markup reaches — so from here they graded dead, and this is
    // the failure that sat in the suite from 2026-10-06 until now under the label
    // "pre-existing, another agent's". It was neither: the screen was simply
    // never registered, and the two rules had no reachable owner. Same remedy as
    // the sibling cite below, which is the line-82 rule this entry already cites.
    additionalTsx: [
      'restaurant/screens/RestaurantPaymentsScreen.tsx',
      'restaurant/screens/RestaurantSettingsScreen.tsx',
    ],
    // The settings-field / settings-form / settings-toggle family is defined
    // once in settings/SettingsPage.css and imported by the settings shell this
    // screen deliberately reuses. Same cite, same reason, as the four settings
    // cards (:1385 StatutoryNumberingCard and siblings).
    //
    // `../theme/components.css` is the SECOND legal parentCss shape (:120-131) and
    // is cited here for one class: `noise-dither`, the elevated-surface grain
    // overlay. The preview card declares `box-shadow: var(--shadow-sm)`, so
    // noiseDitherCompliance requires it to carry the overlay — and that gate reads
    // CSS SELECTORS, so `.restaurant-preview-card` is named in the dither block of
    // components.css *and* the element carries the class. Citing the sheet that
    // defines the utility is what the :127-138 note calls saying what is true in a
    // field the guard can check, rather than muting the name in
    // knownDynamicFragments (which would falsely assert it is composed at runtime).
    parentCss: ['settings/SettingsPage.css', '../theme/components.css'],
    // The paper width is chosen at runtime from the operator's setting:
    // `resto-receipt-paper resto-receipt-paper--${paperWidth === 'narrow' ? '58mm' : '80mm'}`
    // (RestaurantReceiptsScreen.tsx:418). The static walk cannot see either tail,
    // so both rules graded dead. This is the genuine composed-at-runtime case the
    // field exists for — unlike `noise-dither` above, which is a literal name and
    // is therefore CITED rather than muted.
    // The Test Print status classes are composed at runtime from the result
    // type: `resto-test-print-status--${testPrintResult.type}` (:1278), so the
    // static walk cannot see `--success` / `--error` and both rules would grade
    // dead. Same composed-at-runtime case as the paper widths above.
    // `memo-stack` is a CONDITION, not a class this screen renders. The sheet's clearance rule for
    // the fixed memo stack is `body:has(.memo-stack) .restaurant-settings-main`, so the walk sees
    // the name in a :has() argument with no markup behind it and reads the rule dead.
    //
    // dynamicClassPrefixes rather than externalClasses, for the reason the staff entry gives
    // (`:335-341`): an externalClasses value must be defined OUTSIDE this entry's own css, and the
    // rule that makes the name matter here IS this sheet's. StaffManagementScreen has carried the
    // same allowance since its clearance rule landed.
    dynamicClassPrefixes: ['resto-receipt-paper--', 'resto-test-print-status--', 'memo-stack'],
  },
  {
    // See the RestaurantReceiptsScreen note above for the shared-sheet ruling.
    // This entry is the one that renders the rail rows: the markup now carries
    // restaurant-rails-list / -rail-row / -rail-info / -rail-label / -rail-code /
    // -rail-actions / -rail-remove and restaurant-static-qr-box, which is what
    // those rules were written for. Until 2026-09-29 the markup kept the same
    // design as inline style objects and used a `button button--ghost` element
    // whose class this repo does not define, so the sheet graded as eight dead
    // rules and three undefined names at once. Wiring the names up fixed both
    // directions; no exemption was needed or added.
    name: 'RestaurantPaymentsScreen',
    tsx: 'restaurant/screens/RestaurantPaymentsScreen.tsx',
    css: ['restaurant/screens/RestaurantSettingsScreens.css'],
    // The RECIPROCAL half of the cite the RestaurantReceiptsScreen entry makes
    // (:1343). Both screens render from this one sheet, and the dead-class walk
    // grades the WHOLE sheet against this entry's markup plus additionalTsx — so
    // without this line every receipt-side rule (restaurant-preview-*,
    // resto-receipt-*) grades as dead from here, which is exactly the "each entry
    // names the other's file rather than muting rules one by one" rule at :1338.
    // It went missing while the receipt preview was built out in dc7571036: the
    // Receipts side kept its cite, this side never gained one.
    // And the third consumer, for the same reason the Receipts sibling is named
    // here: RestaurantSettingsScreen's two resto-settings-* rules are reachable
    // from no other entry in this list (see the Receipts note above).
    additionalTsx: [
      'restaurant/screens/RestaurantReceiptsScreen.tsx',
      'restaurant/screens/RestaurantSettingsScreen.tsx',
    ],
    // Same runtime-composed paper widths as the Receipts entry above: this entry
    // now grades that sibling's markup, so it needs the same prefix door for the
    // `--58mm` / `--80mm` tails the static walk cannot see.
    // `memo-stack` is a CONDITION, not a class this screen renders. The sheet's clearance rule for
    // the fixed memo stack is `body:has(.memo-stack) .restaurant-settings-main`, so the walk sees
    // the name in a :has() argument with no markup behind it and reads the rule dead.
    //
    // dynamicClassPrefixes rather than externalClasses, for the reason the staff entry gives
    // (`:335-341`): an externalClasses value must be defined OUTSIDE this entry's own css, and the
    // rule that makes the name matter here IS this sheet's. StaffManagementScreen has carried the
    // same allowance since its clearance rule landed.
    dynamicClassPrefixes: ['resto-receipt-paper--', 'resto-test-print-status--', 'memo-stack'],
    // Same `noise-dither` cite as the Receipts entry: this entry grades that
    // sibling's markup through additionalTsx, and the preview card carries the
    // class, so the sheet that defines the utility must be named here too — the
    // coverage block checks that a cited sheet actually defines what it is
    // cited for, and it will not accept the citation on the Receipts entry.
    parentCss: ['settings/SettingsPage.css', '../theme/components.css'],
  },
  {
    // The restaurant cart pair, as their OWN entry rather than as additionalTsx
    // on PosScreen. Both components import a stylesheet of their own, which is
    // the line between them and PosScreen's other children: styling that travels
    // with the component is owned here. Nothing cited either sheet, and a new one
    // may not join BASELINE_UNCITED.
    //
    // Deliberately ONE entry for the pair: they are two halves of the same
    // affordance (the sheet, and the bar that opens it), both mounted together by
    // PosScreen.tsx:3623-3642, and each names the other through additionalTsx the
    // way the receipts/payments siblings do.
    name: 'RestaurantCartSheet',
    tsx: 'restaurant/components/RestaurantCartSheet.tsx',
    css: [
      'restaurant/components/RestaurantCartSheet.css',
      'restaurant/components/RestaurantFloatingCartBar.css',
    ],
    // Three cites, each for a different reason:
    //   * RestaurantFloatingCartBar.tsx — the other half of this affordance and
    //     the owner of the second sheet above.
    //   * sales/components/CartPanel.tsx — RestaurantCartSheet.css:133-152 scopes
    //     three rules under `.restaurant-cart-sheet-body` to OVERRIDE
    //     .pos-cart-panel / .pos-resize-handle / .pos-cart-header when the panel
    //     is nested inside the sheet. Those names live in CartPanel.css and are
    //     referenced from CartPanel.tsx, so without this cite the walk grades the
    //     three override rules as dead.
    additionalTsx: [
      'restaurant/components/RestaurantFloatingCartBar.tsx',
      'sales/components/CartPanel.tsx',
    ],
    // TWO parents, each for a different reason:
    //   * sales/CartPanel.css — this component's own docstring calls it the
    //     "Bottom Sheet Drawer hosting CartPanel", and it renders that panel's
    //     markup (:108), so every pos-cart-* / pos-shift-* name it carries is
    //     DEFINED there. Citing it is what makes those 45 names resolve; the
    //     sheet is a genuine parent, not a sibling borrow.
    //   * ../theme/components.css — `noise-dither`, the elevated-surface grain
    //     overlay defined once and imported by BOTH shells. The second legal
    //     parentCss shape, and the same cite the receipt/payment entries make.
    //   * sales/PosScreen.css — the shift bar. CartPanel.tsx:448 renders
    //     `pos-shift-bar-label` and its siblings, and those rules live in
    //     PosScreen.css rather than CartPanel.css, so hosting CartPanel pulls
    //     them in transitively. Third parent, third reason.
    parentCss: ['sales/CartPanel.css', 'sales/PosScreen.css', '../theme/components.css'],
    // The exit state is composed at runtime (`${...}${exiting ? ' --exiting' : ''}`),
    // so the static walk cannot see either tail.
    dynamicClassPrefixes: ['restaurant-cart-sheet-backdrop--', 'restaurant-cart-sheet-panel--'],
  },
  {
    name: 'RestaurantMenuEditorScreen',
    tsx: 'restaurant/screens/RestaurantMenuEditorScreen.tsx',
    css: ['restaurant/screens/RestaurantMenuEditorScreen.css'],
    parentCss: ['restaurant/screens/RestaurantSettingsScreens.css', '../theme/components.css'],
    // `memo-stack` is a CONDITION, not a class this screen renders. The sheet's clearance rule for
    // the fixed memo stack is `body:has(.memo-stack) .restaurant-menu-editor-rail`, so the walk
    // sees the name in a :has() argument with no markup behind it and reads the rule dead.
    //
    // dynamicClassPrefixes rather than externalClasses, for the reason the staff entry gives
    // (`:335-341`): an externalClasses value must be defined OUTSIDE this entry's own css, and the
    // rule that makes the name matter here IS this sheet's. Same allowance the receipts and
    // payments entries carry since round 248.
    dynamicClassPrefixes: ['memo-stack'],
  },
  {
    name: 'RestaurantMenu',
    tsx: 'restaurant/RestaurantMenu.tsx',
    css: ['restaurant/RestaurantMenu.css'],
    dynamicClassPrefixes: [
      'restaurant-hamburger-item--',
      'restaurant-card--added',
      'restaurant-card--disabled',
      'restaurant-card--pinned',
      // `is-resizing` moved here from externalClasses (2026-09-29), and this is
      // the ONLY list that can carry it. It is a body state applied by
      // classList.add at sales/hooks/useCartResize.ts:56, never through a
      // className sink, so the dead walk would call its rule at
      // RestaurantMenu.css:755-764 unreachable. The three mechanisms that excuse
      // a dead name do not fit:
      //   - externalClasses is out on the ledger case's own terms — that case
      //     requires the value to be defined OUTSIDE the entry's own css
      //     (:2511-2515), and this rule lives in the sheet this entry owns;
      //   - knownDynamicFragments excuses only the used-but-undefined direction
      //     (:2069), never the dead one, which is why a fragment attempt printed
      //     "Dead classes: is-resizing";
      //   - `used` and `composed` are what the walk wants, and neither can see a
      //     class the component never spells.
      // A whole-name entry is not a wildcard: the census credits p === cls only
      // through this list, so it excuses exactly `is-resizing` and nothing else.
      // The rule stays because deleting it would un-freeze this screen's cards
      // under the sales divider's drag, which is the entire point of the pairing.
      'is-resizing',
    ],
    // Trusted child component, named whole: the pin badge's Tooltip renders
    // `tooltip-wrapper` + `tooltip-wrapper--inline` (Tooltip.tsx:225), defined
    // by app/Tooltip.css:3,12 — OUTSIDE the grammar parentCss
    // allows (only ../theme/ escapes src/features, :120-123), so
    // this is the externalClasses shape, not a sheet cite. A bare `tooltip-`
    // prefix would excuse any future Tooltip class; the two whole names keep
    // a third one reading dead. (Folded with the Agent-3-era 'restaurant-card'
    // above into one list rather than a duplicate key — duplicate keys are
    // legal JS but the second silently wins, which would have dropped the
    // original.)
    externalClasses: [
      'restaurant-card',
      'tooltip-wrapper',
      'tooltip-wrapper--inline',
      // (Folded with the Agent-3-era 'restaurant-card' above into one list
      // rather than a duplicate key — duplicate keys are legal JS but the second
      // silently wins, which would have dropped the original.)
    ],
    // The Agent 3 extraction moved the tile/tab-strip/grid/overlay JSX into
    // components/*.tsx; they share the screen's stylesheet (global classes).
    additionalTsx: [
      'restaurant/components/MenuItemTile.tsx',
      'restaurant/components/MenuCategoryTabBar.tsx',
      'restaurant/components/MenuItemGrid.tsx',
      'restaurant/components/MenuItemContextMenu.tsx',
      'restaurant/components/MenuPreferencesMenu.tsx',
      'restaurant/components/RestaurantSidebar.tsx',
      'restaurant/components/MenuSearchBar.tsx',
      // The shortcut-help panel (round 93). The sidebar OWNS the sheet's rules for it
      // and renders only the wrapper `restaurant-shortcuts-help`; the six inner
      // names are spelled in this child, which is where they actually live. Without
      // this cite the walk grades them dead — the classes are reachable, the walker
      // simply never opens the file that spells them. Cited rather than prefix-excused
      // so a genuinely unused one still reads dead.
      'restaurant/components/RestaurantShortcutsHelp.tsx',
    ],
    // Cited, not muted: the sr-only span the menu card's "Add" label moved into
    // is styled by theme/components.css:1492, which both entry points
    // import (main.tsx:7, main.mobile.tsx:4) — so the name is global, not
    // runtime-composed, and the cite is checkable by the coverage block.
    parentCss: ['../theme/components.css'],
  },

  // ── Appearance Settings ────────────────────────────────
  {
    name: 'AppearanceSettings',
    tsx: 'settings/AppearanceSettings.tsx',
    // Its OWN sheet only. SettingsPage.css was listed here as css, which put a
    // 1,090-line shared sheet into this entry's dead-class walk -- and 94 of its 98
    // selectors were then reachable only because 13 prefixes excused them. As parentCss
    // the same sheet still answers the used-vs-defined question (that check resolves
    // against css UNION parentCss) and stops being graded for deadness here at all,
    // which is what the field is for and what the four settings cards already do.
    // Verified value by value, not by count: none of the 13 matches a SINGLE one of
    // this entry's own 18 selectors -- zero of those 18 even begin with settings- --
    // so every one of them existed to excuse the parent and all 13 go with the move.
    // tooltip-content was worse than that: it matched nothing here, nothing in the
    // parent, and nothing in the markup, a grant for a name no sheet defines.
    css: ['settings/AppearanceSettings.css'],
    // theme/components.css joined this list on 2026-10-27 (round 41) for the three
    // card classes below. They were in knownDynamicFragments, which asserts a name
    // is COMPOSED AT RUNTIME by a template literal -- false for all three: the
    // markup at AppearanceSettings.tsx:489, :500 and :511 spells them out literally
    // ("card card--padding-md card--shadow-sm"), and components.css defines them at
    // :1030, :1034 and :1038. The file's own field doc calls knownDynamicFragments
    // "taken on the author's word", and a muted name is never reported dead by case
    // 3 either, so the wrong field was hiding two checks rather than one. parentCss
    // states what is true and is checkable.
    parentCss: ['settings/SettingsPage.css', '../theme/components.css'],
    externalClasses: [
      'card',
      'collapsed',
      'mobile-open',
      'visible',
      'section-loading',
    ],
  },

  // ── Settings cards ─────────────────────────────────────────
  // Four real settings surfaces (1,486 lines of markup between them) that
  // grew under settings/screens/ while the scaffolds below stayed blank.
  // Each owns its own sheet and borrows exactly ONE name from the settings
  // scaffold — settings-section-title, defined only at
  // settings/SettingsPage.css:638 — which is what parentCss is for: case 1
  // resolves it through css UNION parentCss, while cases 2 and 3 keep
  // walking the card's own sheet alone. Listing SettingsPage.css in css:
  // instead would grade its whole class inventory against one card and make
  // the entry unsatisfiable, the way the 13 placeholder entries are not.
  // Every one of these four paths was removed from BASELINE_UNCITED as it
  // was cited here: the array went 54 -> 50, four lines, one per entry.
  {
    name: 'ReceiptFormatSettingsCard',
    tsx: 'settings/screens/ReceiptFormatSettingsCard.tsx',
    css: ['settings/screens/ReceiptFormatSettingsCard.css'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // 13 classes, audited clean at 9836cf960: fiscalnum-overview-title keeps
    // living as an id=/aria-labelledby= pair (StatutoryNumberingCard.tsx:345,
    // :347), not as a className token, and fiscalnum-error is rendered by the
    // card's own markup as well as asserted by the SettingsPage.test marker
    // list — so this entry grades both without any exemption.
    name: 'StatutoryNumberingCard',
    tsx: 'settings/screens/StatutoryNumberingCard.tsx',
    css: ['settings/screens/StatutoryNumberingCard.css'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // 12 classes, audited at zero orphans; regional-settings-empty is both the
    // card's rendered empty state and a SettingsPage.test.tsx marker, and the
    // markup carries no className={{ expression for the parser to trip over.
    name: 'RegionalSettingsCard',
    tsx: 'settings/screens/RegionalSettingsCard.tsx',
    css: ['settings/screens/RegionalSettingsCard.css'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // 19 classes, audited at zero orphans, and the largest of the four by
    // borrowed-name risk: settings-section-title at :165 is the only name in
    // its markup that its own sheet does not define.
    name: 'LocalPaymentSettingsCard',
    tsx: 'settings/screens/LocalPaymentSettingsCard.tsx',
    // SettingsScopeTag.css joins the css list, not just additionalTsx: the header
    // contract at :6-8 is that additionalTsx feeds the USED-class walk and css feeds
    // the DEFINED-rule walk. Citing only the component left settings-scope-tag
    // reported as used-but-undefined, because its own sheet was still unclaimed.
    css: [
      'settings/screens/LocalPaymentSettingsCard.css',
      'settings/SettingsScopeTag.css',
    ],
    // The component itself is mounted at :167 (imported :18). An additionalTsx line
    // rather than an entry of its own is the right shape: SettingsScopeTag is a
    // component, not a screen — no route, no registerPage, no nav item — the same
    // relationship the settings sections and the four workspace cards have to
    // SettingsPage. It sat in BASELINE_UNCITED until now, so neither half of this
    // suite graded it in either direction.
    additionalTsx: ['settings/SettingsScopeTag.tsx'],
    // The five scope modifiers are composed from the prop:
    // `settings-scope-tag settings-scope-tag--${scope}` (SettingsScopeTag.tsx:45),
    // so the static walk reaches the base and none of the tails. This is the
    // genuine composed-at-runtime case, and SettingsScopeTag.test.tsx:23 asserts
    // the composed name directly — the prefix covers exactly the five variants the
    // sheet defines and no more.
    dynamicClassPrefixes: ['settings-scope-tag--'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // F24 (2026-10-10): the store-credit card. Registered here rather than in
    // BASELINE_UNCITED because it is cited by its owner — the rule this suite
    // exists to enforce. Same shape as its LocalPaymentSettingsCard sibling,
    // including the reason SettingsScopeTag.css joins the `css` list rather
    // than only additionalTsx: `additionalTsx` feeds the USED-class walk and
    // `css` feeds the DEFINED-rule walk, so citing only the component would
    // leave settings-scope-tag reported as used-but-undefined.
    name: 'CreditFacilityCard',
    tsx: 'settings/screens/CreditFacilityCard.tsx',
    css: [
      'settings/screens/CreditFacilityCard.css',
      'settings/SettingsScopeTag.css',
    ],
    additionalTsx: ['settings/SettingsScopeTag.tsx'],
    // The five scope modifiers are composed from the prop
    // (`settings-scope-tag settings-scope-tag--${scope}`); the static walk
    // reaches the base and none of the tails, exactly as the sibling records.
    dynamicClassPrefixes: ['settings-scope-tag--'],
    parentCss: ['settings/SettingsPage.css'],
  },


  // ── Settings screen scaffolds (rebuild) ────────────────────
  // Blank placeholders under features/settings/screens/, one file per screen.
  // They share screens-placeholder.css, so each entry lists that single
  // companion sheet. The duplicate-class check is scoped to the css list of
  // one entry, so sharing one stylesheet across entries stays clean.
  // Each scaffold is swapped for the migrated screen during the settings
  // campaign, at which point its entry points at that screen's own sheet.
  {
    // Migrated 2026-10-06: composes the real sections/GeneralSection as its
    // body, driven by hooks/useStoreDraft (the eleven props the section takes
    // are supplied by that hook, not spelled here). The walker reads this file's
    // markup alone and does NOT follow the composed import, so the
    // settings-* classes the section renders from SettingsPage.css are declared
    // external here. That section keeps its own ledger entry; these names are
    // reached through composition, not spelled in this file. The scaffold still
    // renders settings-screen-placeholder + -note.
    name: 'GeneralScreen',
    tsx: 'settings/screens/GeneralScreen.tsx',
    // Two own sheets: the family placeholder sheet for the scaffold chrome, and
    // GeneralScreen.css for the save rule. The latter is deliberately NOT in the
    // shared sheet — a General-only class there made the dead-class walker
    // report it against all thirteen sibling scaffolds that cite the family
    // sheet.
    css: ['settings/screens/screens-placeholder.css', 'settings/screens/GeneralScreen.css'],
    // The composed section renders the settings-family form classes, which are
    // DEFINED in settings/SettingsPage.css — so this entry CITES that sheet as a
    // parent rather than muting the names. The section keeps its own ledger
    // entry; the form markup moved here only in the sense that this screen is
    // what renders it now.
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    name: 'LicenseSubscriptionScreen',
    tsx: 'settings/screens/LicenseSubscriptionScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
  },
  {
    // General Ledger (ledger foundation): a real screen in the scaffold
    // shell, with its own sheet beside the placeholder sheet. The btn
    // family it writes is defined by the global theme sheet, cited as a
    // parent rather than muted.
    name: 'GeneralLedgerScreen',
    tsx: 'settings/screens/GeneralLedgerScreen.tsx',
    css: [
      'settings/screens/screens-placeholder.css',
      'settings/screens/GeneralLedgerScreen.css',
    ],
    parentCss: ['../theme/components.css'],
  },
  {
    // MIGRATED from the scaffold set (2026-09-29): the screen now composes the
    // real EdcTerminalsCard as its body, the same way SystemDiagnosticsScreen
    // composes DiagnosticsSection. It keeps the scaffold shell — heading, the
    // migration note, and `section.settings-screen-placeholder` — because
    // SettingsPage.test.tsx:420 requires every settings body to BE that section,
    // so the wrapper is NOT dropped and the placeholder sheet stays cited.
    //
    // A `settings-screen` div used to sit here instead. No sheet defined that
    // class: the div carried its own inline padding and a hardcoded maxWidth,
    // and it made the scaffold's own title and note unreachable. The class was
    // reported as used-but-undefined and its three placeholder siblings as dead
    // — one wrong wrapper, two findings.
    //
    // additionalTsx, not a borrowed cite: the screen renders no edc-terminals-*
    // markup of its own, so the walk has to read the card's file to see the
    // names it really uses. Without it, citing EdcTerminalsCard.css grades that
    // sheet's whole inventory (26 names) as dead.
    name: 'DevicesConnectivityScreen',
    tsx: 'settings/screens/DevicesConnectivityScreen.tsx',
    css: ['settings/screens/screens-placeholder.css', 'settings/components/EdcTerminalsCard.css'],
    additionalTsx: ['settings/components/EdcTerminalsCard.tsx'],
    // The card builds its state chips by interpolation — `edc-badge--${t.connectionType}`
    // and `edc-badge--${isActive ? 'active' : 'inactive'}` at
    // EdcTerminalsCard.tsx:271/:276, and `edc-status-indicator--${currentStatus}`
    // at :290. The static parser sees only the base, so the modifier rules in
    // EdcTerminalsCard.css read dead without the prefixes. Named individually
    // rather than as a bare `edc-badge--` / `edc-status-indicator--` prefix: the
    // sheet defines exactly these, and a family prefix would excuse any future
    // modifier nobody renders.
    dynamicClassPrefixes: [
      'edc-badge--wired',
      'edc-badge--wireless',
      'edc-badge--active',
      'edc-badge--inactive',
      'edc-status-indicator--ready',
      'edc-status-indicator--busy',
      'edc-status-indicator--offline',
      'edc-status-indicator--error',
    ],
    // The active/inactive badge reads `edc-badge--${t.isActive ? 'active' : 'inactive'}`
    // (EdcTerminalsCard.tsx:276). The template head yields the base
    // `edc-badge--` and the ternary's two string literals are lifted as BARE
    // class names, so the parser reports `active` and `inactive` as undefined
    // while the composite actually rendered is `edc-badge--active` /
    // `edc-badge--inactive`. BOTH halves are needed and neither is redundant:
    // the two prefixes above keep the sheet's real rules from grading dead, and
    // these two fragments stop the ternary's literals being read as class names
    // the sheet must define. Measured, not assumed — dropping the prefixes
    // prints "Dead classes: edc-badge--active, edc-badge--inactive" and dropping
    // the fragments prints them as used-but-undefined.
    knownDynamicFragments: ['active', 'inactive'],
    // The card reuses the settings form vocabulary — settings-field,
    // -label, -input, -toggle and its -switch/-slider, plus settings-form — all
    // defined once in SettingsPage.css, which the settings shell imports. The
    // same cite the four settings cards and both restaurant screens carry.
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    name: 'BusinessDefaultsScreen',
    tsx: 'settings/screens/BusinessDefaultsScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
  },
  {
    // Migrated 2026-10-06: composes the real settings/FeatureToggleScreen as its
    // body, the same way the ExchangeRatesScreen / DataManagementScreen /
    // TaxConfigurationScreen scaffolds compose theirs. The walker reads this
    // file's markup alone and does NOT follow the composed import, so that
    // screen's own feature-toggle-* classes (styled by
    // settings/FeatureToggleScreen.css, which the composed screen imports) are
    // declared external here. The screen keeps its own ledger entry; these names
    // are reached through composition, not spelled in this file. The scaffold
    // still renders settings-screen-placeholder + -note, so no scaffold name
    // goes dead.
    name: 'FeaturesModulesScreen',
    tsx: 'settings/screens/FeaturesModulesScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
    externalClasses: [
      'feature-toggle',
      'feature-toggle-header',
      'feature-toggle-title',
      'feature-toggle-subtitle',
      'feature-toggle-loading-skeleton',
      'feature-toggle-skeleton-search',
      'feature-toggle-error',
      'feature-toggle-search',
      'feature-toggle-search-icon',
      'feature-toggle-search-input',
      'feature-toggle-search-clear',
      'feature-toggle-group',
      'feature-toggle-group-header',
      'feature-toggle-group-title',
      'feature-toggle-bulk-actions',
      'feature-toggle-list',
      'feature-toggle-item',
      'feature-toggle-item-info',
    ],
  },
  {
    // Migrated 2026-10-06: the last scaffold, and the only greenfield one — its
    // provenance named no source section, so the content was chosen from what the
    // app already has and does not expose on the tablet (the shared RoleBadge,
    // whose only production import was the DESKTOP shell's AppLayout). RoleBadge
    // and Card are imported components that render their own classes
    // (`role-badge*`, `card`) from their own sheets — declared external so
    // neither is read as this screen's dead rule. `settings-hint` is defined in
    // settings/SettingsPage.css and cited as a parent.
    name: 'SecurityAccountScreen',
    tsx: 'settings/screens/SecurityAccountScreen.tsx',
    css: ['settings/screens/screens-placeholder.css', 'settings/screens/SecurityAccountScreen.css'],
    parentCss: ['settings/SettingsPage.css'],
    externalClasses: [
      'role-badge',
      'role-badge-avatar',
      'role-badge-info',
      'role-badge-name',
      'role-badge-role',
      'role-badge-role-icon',
      'role-badge-logout',
    ],
  },
  {
    // Migrated 2026-10-06: composes the real sections/SyncSection as its body,
    // driven by hooks/useDataSyncDraft (the page-owned share of that section's
    // thirty-four props; the rest is this screen's own interaction state). The
    // walker reads this file's markup alone and does NOT follow the composed
    // import, so the settings-sync-* classes — all DEFINED in
    // settings/SettingsPage.css — are cited as a parent sheet rather than
    // muted. `settings-data-sync-save-btn` is this screen's OWN class and lives
    // in DataSyncScreen.css, which case 3 walks.
    name: 'DataSyncScreen',
    tsx: 'settings/screens/DataSyncScreen.tsx',
    css: ['settings/screens/screens-placeholder.css', 'settings/screens/DataSyncScreen.css'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // Migrated 2026-10-06: composes the real settings/DataManagementScreen as
    // its body, the same way system-diagnostics composes DiagnosticsSection and
    // its ExchangeRatesScreen sibling composes the currency screen. The walker
    // reads this file's markup alone and does NOT follow the composed import,
    // so the data-mgmt-* classes (styled by settings/DataManagementScreen.css,
    // which the composed screen imports) are declared external here. That
    // screen keeps its own ledger entry; these names are reached through
    // composition, not spelled in this file. The scaffold still renders
    // settings-screen-placeholder + -note, so no scaffold name goes dead.
    name: 'DataManagementScreen (placeholder)',
    tsx: 'settings/screens/DataManagementScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
    externalClasses: [
      'data-mgmt',
      'data-mgmt-header',
      'data-mgmt-title',
      'data-mgmt-tabs',
      'data-mgmt-tab-icon',
    ],
  },
  {
    // Migrated 2026-10-06: renders the sync-status half of SyncSection as its
    // body, sharing hooks/useDataSyncDraft with Data Sync. The walker reads this
    // file's markup alone and does NOT follow the composed section — here the
    // markup was MOVED here rather than imported, so the settings-sync-* classes
    // are spelled in this file and resolve against the parent sheet that DEFINES
    // them (settings/SettingsPage.css). `sync-status-configured` is this
    // screen's own class and lives in SyncStatusScreen.css.
    name: 'SyncStatusScreen',
    tsx: 'settings/screens/SyncStatusScreen.tsx',
    css: ['settings/screens/screens-placeholder.css', 'settings/screens/SyncStatusScreen.css'],
    parentCss: ['settings/SettingsPage.css'],
  },
  {
    // Migrated 2026-10-06: composes the real features/offline screen as its
    // body, with `embedded` suppressing that screen's duplicate <h1> — its title
    // reads "Offline Queue", the same accessible name as this scaffold's
    // heading, so the two would otherwise be ambiguous. The walker reads this
    // file's markup alone and does NOT follow the composed import, so the
    // offline-queue-* classes (styled by offline/OfflineQueueScreen.css, which
    // the composed screen imports) are declared external here. That screen keeps
    // its own ledger entry above.
    name: 'OfflineQueueScreen',
    tsx: 'settings/screens/OfflineQueueScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
    externalClasses: [
      'offline-queue-screen',
      'offline-queue-header',
      'offline-queue-title-row',
      'offline-queue-title',
      'offline-queue-badge',
      'offline-queue-plan-label',
      'offline-queue-plan-badge',
      'offline-queue-plan-upgrade-hint',
      'offline-queue-plan-required-title',
      'offline-queue-plan-required-hint',
      'offline-queue-summary',
      'offline-queue-summary-grid',
      'offline-queue-summary-item',
      'offline-queue-summary-meta',
      'offline-queue-summary-time',
      'offline-queue-stale',
      'offline-queue-stale-time',
      'offline-queue-loading-skeleton',
      'offline-queue-skeleton-header',
      'offline-queue-error',
      'offline-queue-empty',
      'offline-queue-table-wrap',
      'offline-queue-table',
      'offline-queue-cell-created',
      'offline-queue-cell-synced',
      'offline-queue-cell-retries',
      'offline-queue-cell-error',
      'offline-queue-cell-none',
      'offline-queue-cell-actions',
      'offline-queue-cell-action',
      'offline-queue-action-btn',
      'offline-queue-sync-result',
      'offline-queue-quarantine',
      'offline-queue-quarantine-header',
      'offline-queue-quarantine-title',
      'offline-queue-quarantine-description',
      'offline-queue-quarantine-empty',
      'offline-queue-pull-indicator',
      'offline-queue-refresh-spinner',
      'offline-queue-refreshing',
    ],
  },
  {
    // Migrated 2026-10-06: composes the real features/tax screen as its body,
    // the same way its ExchangeRatesScreen / DataManagementScreen siblings
    // compose theirs. The walker reads this file's markup alone and does NOT
    // follow the composed import, so the tax screen's own tax-config-* classes
    // (styled by tax/TaxConfigurationScreen.css, which the composed screen
    // imports) are declared external here. That screen keeps its own ledger
    // entry above; these names are reached through composition, not spelled in
    // this file. The scaffold still renders settings-screen-placeholder + -note,
    // so no scaffold name goes dead.
    name: 'TaxConfigurationScreen',
    tsx: 'settings/screens/TaxConfigurationScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
    externalClasses: [
      'tax-config',
      'tax-config-header',
      'tax-config-title',
      'tax-config-load-error',
      'tax-config-loading-skeleton',
      'tax-config-table-wrap',
      'tax-config-table',
      'tax-config-cell-actions',
      'tax-config-empty',
      'tax-config-action-btn',
      'tax-config-action-btn--danger',
      'tax-config-section',
      'tax-config-section-title',
      'tax-config-section-desc',
      'tax-config-loading',
      'tax-config-cat-name',
      'tax-config-cat-swatch',
      'tax-config-cat-badges',
      'tax-config-muted',
      'tax-config-field',
      'tax-config-field--horizontal',
      'tax-config-label',
    ],
  },
  {
    // Migrated 2026-10-06: the screen composes the real
    // features/currency/ExchangeRateScreen as its body, the same way
    // system-diagnostics composes DiagnosticsSection. The walker reads this
    // file's markup alone and does NOT follow the composed import, so the
    // currency screen's own exchange-rate-* classes (defined in
    // features/currency/ExchangeRateScreen.css) are declared external here.
    // That feature keeps its own ledger entry; these names are reached through
    // composition, not spelled in this file. The scaffold still renders
    // settings-screen-placeholder + -note, so no scaffold name goes dead.
    name: 'ExchangeRatesScreen',
    tsx: 'settings/screens/ExchangeRatesScreen.tsx',
    css: ['settings/screens/screens-placeholder.css'],
    externalClasses: [
      'exchange-rate-config',
      'exchange-rate-header',
      'exchange-rate-title',
      'exchange-rate-autosync',
      'exchange-rate-autosync-text',
      'exchange-rate-autosync-label',
      'exchange-rate-autosync-hint',
      'exchange-rate-switch',
      'exchange-rate-switch-slider',
      'exchange-rate-loading-skeleton',
      'exchange-rate-table-wrap',
      'exchange-rate-table',
      'exchange-rate-error',
      'exchange-rate-empty',
      'exchange-rate-cell-actions',
      'exchange-rate-action-btn',
      'exchange-rate-action-btn--danger',
      'exchange-rate-field',
      'exchange-rate-field--horizontal',
      'exchange-rate-label',
    ],
  },
  {
    // First scaffold filled in (2026-09-19): the screen composes the real
    // DiagnosticsSection as its body. The walker reads this file's markup alone
    // and does NOT follow the nested <DiagnosticsSection /> import, so the
    // section's own settings-diagnostics-* classes (defined in
    // sections/DiagnosticsSection.css, which the screen imports transitively via
    // the section) are declared external here — the DiagnosticsSection entry
    // (:763) already grades that sheet against its own markup, and these names are
    // reached through composition, not spelled in this file. The screen's markup
    // keeps settings-screen-placeholder + -title and now also -note (the migrating
    // line it still renders), so no scaffold name is left dead by this entry.
    name: 'SystemDiagnosticsScreen',
    tsx: 'settings/screens/SystemDiagnosticsScreen.tsx',
    // The updater cards' sheets. UpdateSettingsCard.css joined 2026-10-07: the
    // screen imports and mounts <UpdateSettingsCard />, which brings a stylesheet
    // of its own; nothing cited that sheet, and a new one may not join
    // BASELINE_UNCITED, so the cite is the fix — the card is styled by the screen
    // that renders it, not by the scaffold sheet beside it. DesktopUpdateCard.css
    // joined 2026-12-14 with the desktop card: the two are the two arms of ONE
    // isTabletShell() gate, so both are reachable from this screen and the walker
    // reads both cites from this file.
    css: [
      'settings/screens/screens-placeholder.css',
      'settings/screens/UpdateSettingsCard.css',
      'settings/screens/DiagnosticExportCard.css',
      // The DESKTOP updater card's sheet. The screen mounts it in the other
      // branch of the same shell gate, and a new sheet may not join
      // BASELINE_UNCITED, so the cite belongs here with its siblings.
      'settings/screens/DesktopUpdateCard.css',
    ],
    // The card's markup, so its own sheet's rules are reachable from the entry
    // that cites it — the dead-class walk reads markup, never the cited sheet's
    // selector list.
    additionalTsx: [
      'settings/screens/UpdateSettingsCard.tsx',
      'settings/screens/DiagnosticExportCard.tsx',
      'settings/screens/DesktopUpdateCard.tsx',
    ],
    externalClasses: [
      'settings-diagnostics-list',
      'settings-diagnostics-row',
      'settings-diagnostics-feature',
      'settings-diagnostics-result',
      'settings-diagnostics-badge',
      'settings-diagnostics-badge--ok',
      'settings-diagnostics-detail',
    ],
  },

  // ── Memo ───────────────────────────────────────────────
  {
    // Migrated memo manager, reachable at route 'memos' (memo/register.tsx:
    // lazy import + registerPage + registerNavItem). Its one dynamic family
    // is the status badge: MemosScreen.tsx:47-50 returns each complete name
    // from a helper and :513 interpolates the RESULT, so no quoted token
    // survives at the className site and the four rules at
    // MemosScreen.css:289,:294,:299,:304 read as dead without the prefix.
    // ONE prefix, not four names: it covers exactly the four states and
    // nothing else. The two bare classNames this entry used to fail on
    // (memos-form, memos-field) were deleted from the markup at 69324986e.
    // Citing memo/MemosScreen.css here also retires its BASELINE_UNCITED line:
    // the array went 50 -> 49, which is all the array is for.
    name: 'MemosScreen',
    tsx: 'memo/MemosScreen.tsx',
    css: ['memo/MemosScreen.css'],
    dynamicClassPrefixes: [ 'memos-badge--draft', 'memos-badge--published', 'memos-badge--muted', 'memos-badge--stopped'],
  },

  // ── Landed from the array: each entry below is one sheet that no check
  // read, registered only after its own walk came back 0 undefined / 0 dead.
  {
    // memo/MemoBanner.css, landed 2026-10-07 (BASELINE_UNCITED 22 -> 21).
    // MemoBanner is a COMPONENT, not a screen: it has no route, no registerPage
    // and no nav item, and it is mounted from the shells rather than any one page
    // (AppLayout.tsx:388, AppShell.tsx:646/683/711/726/741/759/774/790 and
    // TabletAppLayout.tsx:127, TabletAppShell.tsx:553/584/598/611/625/638/651). None of
    // those hosts is itself registered, so the entry is the component's own —
    // the same shape 34 other non-Screen entries already use (StockCountDetail,
    // TerminalStatusPanel, SalesHistoryScreen's siblings, …).
    name: 'MemoBanner',
    tsx: 'memo/MemoBanner.tsx',
    css: ['memo/MemoBanner.css'],
    // Three names reach className through a LOCAL, not through JSX:
    //   const itemClass = ['memo-stack-item', mounted ? 'is-mounted' : '',
    //                      exit.exiting ? 'is-exiting' : ''].filter(Boolean).join(' ')
    // at :198-200, applied as className={itemClass} at :204. The static walk sees
    // the identifier, never the three literals, so all three rules graded dead.
    // dynamicClassPrefixes, NOT externalClasses: this sheet defines all three names
    // itself, and the ledger case at :3011 requires an externalClasses value to be
    // defined OUTSIDE the declaring entry's own css. A whole name is not a wildcard,
    // so these three prefixes excuse exactly the three rules and nothing else — the
    // same reasoning the WorkspaceHome entry records at :1013 for memo-stack.
    dynamicClassPrefixes: ['memo-stack-item', 'is-mounted', 'is-exiting'],
  },
  {
    // 673-line screen over a 350-line sheet; lazy-registered page, so the
    // mount is proven by reports/register.tsx:8 and the registerPage route
    // 'menu-engineering' at :45. Owns its sheet (:33) and no other .tsx in
    // the tree references a name from it, so the entry needs no parentCss,
    // no prefix, no externalClasses.
    name: 'MenuEngineeringScreen',
    tsx: 'reports/MenuEngineeringScreen.tsx',
    css: ['reports/MenuEngineeringScreen.css'],
  },
  {
    // 280-line preview over a 292-line sheet, own import at :5. Mounted by the
    // already-registered PaymentModal: sales/PaymentModal.tsx:26, JSX at :1376.
    // Round 56: ReceiptPreview.css now scopes the shared Button classes in its
    // action bar (.receipt-preview-actions .btn / .btn--primary) for the 44px
    // floor and the accent-ink contrast fill. Both class names are applied by
    // the Button component, not written literally in the TSX, so the static
    // walk cannot see them: cite them as externalClasses (precedent:
    // SalesHistoryScreen/RefundModal 'btn', TableManagementScreen).
    name: 'ReceiptPreview',
    tsx: 'sales/ReceiptPreview.tsx',
    css: ['sales/ReceiptPreview.css'],
    externalClasses: ['btn', 'btn--primary'],
  },
  {
    // 509-line dialog over a 313-line sheet, own import at :8. Same host as the
    // preview above - sales/PaymentModal.tsx:25, JSX at :1256 - and zero consumers
    // outside the file, which is why nothing was appended to additionalTsx here.
    name: 'StockShortfallDialog',
    tsx: 'sales/StockShortfallDialog.tsx',
    css: ['sales/StockShortfallDialog.css'],
  },
  {
    // 447-line picker over a 221-line sheet, own import at :10. Two hosts, both
    // registered already - products/ProductManagementScreen.tsx:32 (JSX :336) and
    // warehouse/WarehouseConsole.tsx:32 - and neither references a name from this
    // sheet, so each stays in its own entry and no name is graded twice.
    name: 'LocationPicker',
    tsx: 'inventory/LocationPicker.tsx',
    css: ['inventory/LocationPicker.css'],
  },
  {
    // 491-line modal over its own 334-line sheet (import at :12), mounted by
    // kds/KdsScreen.tsx:29 and rendered at :586. This is the entry that was blocked
    // all evening by two names: kds-enrollment-station-input-wrap, which a rules lane
    // wrote, and kds-enrollment-success-icon, deleted by 6c33ae7c24. Its variant
    // classes are complete quoted strings inside the className template, which
    // extractUsedClassNames sees, so NO prefix was needed.
    name: 'KdsEnrollmentModal',
    tsx: 'kds/components/KdsEnrollmentModal.tsx',
    css: ['kds/components/KdsEnrollmentModal.css'],
  },
  {
    // 193-line indicator over a 127-line sheet (import :10), mounted by
    // kds/components/KdsHeaderRight.tsx:39, JSX :115. Case 1 is clean unaided:
    // case 3 was red on kds-device-status--connected/--disconnected/--stale, which
    // are literals in the table at :49/:53/:57 but reach the DOM only through the
    // interpolated local at :143, so the sheet-level prefix below is the honest
    // shape - it is NOT the PromotionsModal case, where a value in a comparison
    // position never becomes a class at all and needs knownDynamicFragments instead.
    name: 'KdsDeviceStatusIndicator',
    tsx: 'kds/components/KdsDeviceStatusIndicator.tsx',
    css: ['kds/components/KdsDeviceStatusIndicator.css'],
    dynamicClassPrefixes: [ 'kds-device-status--connected', 'kds-device-status--disconnected', 'kds-device-status--stale'],
  },
  {
    // Locations apply-confirmation panel; imports its own sheet at :30. Mounted
    // by locations/NodeTopologyEditor.tsx:2465 (import :13) — and that parent's
    // reachability is a HASH DEEP LINK, not a route: nothing in ui/src binds
    // `route: 'topology'` and there is no register.tsx entry, so the only way in
    // is MultiStoreDashboardScreen.tsx:149/:156 pushing `#/settings/topology?…`.
    // Registered because its markup renders, not because a page is routed; no
    // claim here that a registered page exists.
    //
    // Walk A came back 0 undefined / 0 dead UNAAIDED, so this entry carries NO
    // parentCss: a trial cite of ../theme/components.css was refused RED
    // by the citation case as vacuous (nothing this sheet's markup uses is missing
    // from it). The dossier's `--selected` orphan is not in the tree any more —
    // case-insensitive `selected` is 0 hits in both files at a8bc36269.
    name: 'TopologyApplyConfirm',
    tsx: 'locations/TopologyApplyConfirm.tsx',
    css: ['locations/TopologyApplyConfirm.css'],
  },
  {
    // The topology trio, landed 2026-10-07 (BASELINE_UNCITED 21 -> 18). All three
    // sheets are cited by this ONE entry because the walk's contract (:6-8) is that
    // additionalTsx feeds the USED-class walk and css feeds the DEFINED-rule walk —
    // so naming a child in additionalTsx without also citing its sheet makes every
    // class that child renders read as used-but-undefined (measured: 40+ on the
    // first attempt, which is what forced this shape).
    //
    // Reached by HASH DEEP LINK, not a route: register.tsx:6 lazy-imports
    // TopologyScreen but nothing binds the route from outside — MultiStoreDashboard
    // Screen pushes #/settings/topology?… . Registered because the markup renders,
    // not because a page is routed.
    name: 'TopologyScreen',
    tsx: 'locations/TopologyScreen.tsx',
    css: [
      'locations/TopologyScreen.css',
      'locations/TopologyRevisionBrowser.css',
    ],
    // The two children TopologyScreen renders (imported :12-13, mounted in the body).
    additionalTsx: [
      'locations/TopologyRevisionBrowser.tsx',
      'locations/NodeTopologyEditor.tsx',
    ],
    // TopologyRevisionBrowser is reached only through this one, so its composed
    // tail is credited here: change-kind composed with c.kind at
    // TopologyRevisionBrowser.tsx:413.
    dynamicClassPrefixes: ['topology-rev-browser-change-kind--'],
    // Three names in the children's markup are defined outside the three sheets
    // above. The used-but-undefined case resolves against own css UNION parentCss
    // (:2599), so they are cited as parents — externalClasses does NOT feed this
    // case, it only widens the dead-class door:
    //   ../theme/components.css     -> noise-dither (:346), sr-only (:1803)
    //   settings/SettingsPage.css   -> settings-topology-container (:629), the
    //     cross-consumer borrow the SettingsPage entry already ledgers at :2801
    //     (it is SettingsPage's class that this screen reads, not the reverse).
    // NodeTopologyEditor.css is a PARENT, not own css: the duplicate check reads own
    // css only (:2615), and NodeTopologyEditor.css legitimately RE-SCOPES
    // .topology-branch-toolbar under .node-topology-header (:29 — flex-shrink: 1,
    // padding: 0, background: transparent, border-bottom: none) when the toolbar sits
    // inside the editor header. That is a deliberate context override, not a second
    // definition, so it belongs to the parent door. It still resolves the children's
    // class names, because used-but-undefined reads own css UNION parentCss (:2599).
    parentCss: [
      'locations/NodeTopologyEditor.css',
      '../theme/components.css',
      'settings/SettingsPage.css',
    ],
  },
  {
    // Gate screen, strong mount: AppShell.tsx:27 imports it and renders it BEFORE
    // routing (features/index.ts:43 names the class of thing — "gate screens
    // rendered before page routing"), opened by the user-count check at
    // AppShell.tsx:112/:200. It imports its own sheet at :7 and resolves against
    // it unaided — all eight base names (create-pin-container / -card / -header /
    // -form-group / -input / -submit-btn / -error-banner and spinner) live in
    // this entry's own sheet — so it carries NO parentCss either: a trial
    // cite of ../theme/components.css came back RED from the citation case
    // as vacuous. The new assertion refused a cite the queue had assumed.
    name: 'CreatePinScreen',
    tsx: 'auth/CreatePinScreen.tsx',
    css: ['auth/CreatePinScreen.css'],
  },
  {
    // Second auth gate screen, strong mount and the same shape as CreatePinScreen:
    // AppShell.tsx:26 imports it and renders it at :758, before any route exists,
    // and features/index.ts:42 files it with the auth gates. It imports its own
    // sheet at :13 and resolves against it UNAAIDED — walk A came back 0 undefined
    // and 0 dead with no parentCss, no prefix and no fragment, so none was added:
    // the citation case would refuse a theme cite here as vacuous exactly as it
    // refused two tonight already. Its own claim re-derived rather than accepted:
    // 17 distinct class names spread over 30 selector rules (grep the leading
    // \.. tokens, sort -u), so "17 of 17" was true of this sheet and the run
    // agrees with it — 0 undefined, 0 dead.
    // 2026-09-23: the desktop-link email view added two more class names
    // (license-email-view, license-email-step-title), so this sheet and its TSX
    // now both carry 38 distinct class names over 38 bare-class rules and walk A
    // still reports 0 undefined / 0 dead. The 17/30 figure above measures an
    // earlier revision; it was already stale before this change and is left as
    // written rather than restated in a different counting method.
    name: 'LicenseActivationScreen',
    tsx: 'auth/LicenseActivationScreen.tsx',
    css: ['auth/LicenseActivationScreen.css'],
    // RevokedScreen.tsx:27 imports this sheet by design ("reuse the auth-screen
    // layout tokens") and renders license-activation-form / license-form-title /
    // license-submit-button from it. The dead-class walk reads this entry's
    // markup plus additionalTsx alone, so the three rules grade dead without the
    // cite. Shared-sheet rule as above.
    additionalTsx: ['auth/RevokedScreen.tsx'],
  },
  {
    // Routed reports screen, strong mount, all three surfaces checked rather than
    // inferred from one import grep: reports/register.tsx:9 lazy-imports it, :57
    // registerPage binds route 'custom-report' (label 'Custom Report',
    // requiredRole 'manager', requiredPermission 'reports:view'), :59/:63
    // registerNavItem carries i18nKey 'nav-custom-report' — and the third grep, every
    // `route: 'custom-report'` in ui/src, returns those two lines and NO workspace
    // card, so it is nav-linked and not carded. Own sheet imported at :13.
    // Walk A is clean with NO exemption at all, which is the dossier's claim and now
    // the run's: 0 undefined / 0 dead over 35 distinct class names in 46 selector
    // rules, no prefix line, no fragment line, and a trial parentCss of
    // ../theme/components.css refused RED by the citation case as vacuous.
    // Note `.custom-report-col-item--selected` is both defined and used here — the
    // --selected name TopologyApplyConfirm's dossier called an orphan belongs to THIS
    // sheet, where it is honest, and 0 case-insensitive `selected` hits remain there.
    name: 'CustomReportScreen',
    tsx: 'reports/CustomReportScreen.tsx',
    css: ['reports/CustomReportScreen.css'],
  },
  {
    // Promotion-picker modal. Mount evidence is a JSX site, not a route: it imports
    // its own sheet at :9 and is rendered by sales/PosScreen.tsx:42 (import) at
    // :677. It claims NO page of its own — the route 'promotions' bound at
    // promotions/register.tsx:8/:10 belongs to PromotionManagementScreen, and the two
    // cards naming that route (setup/components/LiveSetupPreview.tsx:84,
  // ui/src/features/workspaces/tools.tsx:164) are that screen's, so nothing here says a registered
    // page exists for the modal.
    //
    // Its seventh name is a decision, not a coverage win: promo-picker-item is a real
    // single-token class on the li at :151, and 8db5d0900 gave it an EMPTY rule on the
    // argument that .promo-picker-list owns the list-style/margin/padding/gap and the
    // row's box is drawn by .promo-picker-item-btn — the author refused the available
    // min-width: 0 because shrinking the li does not wrap the span that overflows. The
    // class is declared and styled-by-inheritance; case 3 keeps it honest.
    //
    // knownDynamicFragments carries exactly ONE string, MEASURED not inherited: walk A
    // without it came back red, `PromotionsModal: className(s) used but not defined:
    // eligible`, so extractUsedClassNames does put that token in this entry's used set.
    // It is a comparison right-hand side inside an interpolation at :154
    // (`promo-picker-item-btn${kind === 'eligible' ? …}`), never a class on an element
    // — the same value appears again at :155 as `disabled={kind !== 'eligible'}`, which
    // is not a className at all. dynamicClassPrefixes would be the wrong field here:
    // there is no composed name, only a harvested literal.
    // Falsifiable in both directions, so the exemption can be contradicted: if the
    // interpolation harvest at screenExtraction.utils.ts:170-176 is narrowed to skip
    // comparison operands, `eligible` leaves the used set and this line becomes vacuous
    // — deleting it must then keep the run green. If instead someone puts eligible ON an
    // element, removing this line makes case 1 red again and a real rule is owed.
    name: 'PromotionsModal',
    tsx: 'sales/PromotionsModal.tsx',
    css: ['sales/PromotionsModal.css'],
    knownDynamicFragments: ['eligible'],
    // NO parentCss: the nine names components.css re-defines (sr-only, spinner, card,
    // btn, badge, status-indicator, kds-workspace, shift-status-active,
    // settings-footer-shortcut) occur 0 times as a rule in this sheet (measured by
    // grep -cE over the seven-name alternation), and case 1 is clean against the own
    // sheet alone, so a theme cite here would be both vacuous and unresolvable.
  },
  {
    // Scale readout chip. MOUNTED and deep in a live path, but NOT a routed page:
    // retail/RetailProductGrid.tsx:9 imports it and renders it at :603-604 under
    // isScaleEnabled, which is retail/RetailPosScreen.tsx:1552's
    // isEnabled(FEATURES.USB_SCALE) — a flag a manager can light in a shipped build
    // from the Hardware group of settings/FeatureToggleScreen.tsx. There is no route
    // to claim here: features/retail has no register.tsx at all, and RetailPosScreen
    // reaches both shells through app/AppShell.tsx and
    // app/tablet/TabletAppShell.tsx. The sheet is imported by its own
    // component at :2, which is what makes it loadable at all.
    //
    // CITED BECAUSE THE MARKUP IS LIVE, NOT BECAUSE THE FEATURE WORKS — the styled
    // surface is real and the data is not: crates/kasirmu-hal/src/drivers/scale.rs:57 says
    // HidWeightScale::read_weight reports Unsupported deliberately (it used to say
    // NotFound, which told an operator to check a cable on a driver that was never
    // written), registry.rs:4 records that no caller invokes register_scale() — the
    // three textual hits are that sentence, the pub fn at :116 and a comment in this
    // sheet — and bootstrap.rs:4 states the wiring is blocked on the driver. So
    // read_scale_weight_scoped resolves a missing scale to Ok(None): the chip re-polls
    // every 2000 ms (ScaleIndicator.tsx:40) and parks in scale-indicator--idle, which
    // is the only one of its four state classes (--idle / --stable / --unstable /
    // --error) a shipped build can currently reach. 19 rules over 17 names, so a few
    // rules style states no device can produce today; that is a driver gap, and this
    // entry neither hides it nor certifies the feature.
    //
    // NO parentCss: grep over the nine names theme/components.css re-defines
    // (sr-only, spinner, card, btn, badge, status-indicator, kds-workspace,
    // shift-status-active, settings-footer-shortcut) returns 0 rules here, and case 1
    // resolves all 17 names against this sheet alone — no exemption of any kind added.
    // ScaleIndicator.test.tsx queries .scale-indicator--idle/--error/--stable/--unstable
    // and -clear-btn, but jsdom applies no CSS, so that suite is not evidence about this
    // sheet and this entry does not lean on it.
    name: 'ScaleIndicator',
    tsx: 'retail/ScaleIndicator.tsx',
    css: ['retail/ScaleIndicator.css'],
  },
];

// ── The selector-only contract's two evidence sources ─────────────
// Both maps are read from disk on every run, so a claim cannot age quietly:
// `locatorReadNames` walks the specs as TEXT (a spec is not imported and not
// executed here — Playwright never runs in this suite), and `classBuildingSites`
// walks production files in ONE feature dir, tests excluded, because a test that
// asserts a class is not proof that production builds it.
const E2E_DIR = path.resolve(process.cwd(), 'e2e');

function locatorReadNames(): Map<string, string[]> {
  const hits = new Map<string, string[]>();
  if (!fs.existsSync(E2E_DIR)) return hits;
  for (const f of fs.readdirSync(E2E_DIR)) {
    if (!f.endsWith('.spec.ts')) continue;
    const lines = fs.readFileSync(path.join(E2E_DIR, f), 'utf8').split('\n');
    lines.forEach((line, i) => {
      if (!/(page\.locator|\.locator\(|querySelector\(|getByTestId\()/.test(line)) return;
      for (const m of line.matchAll(/\.([a-zA-Z][a-zA-Z0-9_-]*)/g)) {
        const cls = m[1];
        if (!cls) continue; // noUncheckedIndexedAccess: a match group is string | undefined
        hits.set(cls, [...(hits.get(cls) ?? []), `${f}:${i + 1}`]);
      }
    });
  }
  return hits;
}

function classBuildingSites(featureDir: string): Map<string, string[]> {
  const hits = new Map<string, string[]>();
  const root = path.join(FEATURES_DIR, featureDir);
  if (!fs.existsSync(root)) return hits;
  const walk = (dir: string): void => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, e.name);
      if (e.isDirectory()) { walk(full); continue; }
      if (!e.name.endsWith('.tsx') && !e.name.endsWith('.ts')) continue;
      if (e.name.endsWith('.test.tsx') || e.name.endsWith('.spec.ts')) continue;
      const lines = fs.readFileSync(full, 'utf8').split('\n');
      lines.forEach((line, i) => {
        for (const m of line.matchAll(/['"`]([a-z][a-z0-9_-]*(?:--[a-z0-9-]+)?)['"`]/g)) {
          const cls = m[1];
          if (!cls) continue;
          const rel = path.relative(FEATURES_DIR, full).split(path.sep).join('/');
          hits.set(cls, [...(hits.get(cls) ?? []), `${rel}:${i + 1}`]);
        }
      });
    }
  };
  walk(root);
  return hits;
}

function featureDirOf(tsx: string): string {
  // src/features/<dir>/... — the one feature dir a selector-only claim may be built
  // in. Written as a slice, not as split('/')[0], because noUncheckedIndexedAccess
  // makes that expression string | undefined and tsc refuses it.
  const i = tsx.indexOf('/');
  return i > 0 ? tsx.slice(0, i) : tsx;
}

function ownSheetSelectors(entry: ScreenEntry): Set<string> {
  const out = new Set<string>();
  for (const c of entry.css) {
    const file = c.startsWith('../')
      ? path.resolve(FEATURES_DIR, c)
      : path.join(FEATURES_DIR, c);
    if (!fs.existsSync(file)) continue;
    for (const cls of extractClassSelectors(fs.readFileSync(file, 'utf8'))) out.add(cls);
  }
  return out;
}

// ── Tests ─────────────────────────────────────────────────────────

// The per-entry cases below compute their findings but PRINT them only when
// they fail, so a green tip printed nothing at all: the dead count quoted in
// the ledger came from a throwaway script that reconstructed this population,
// and nobody running the suite tomorrow can reproduce it. This accumulator
// turns it into a print. Module-level on purpose -- Vitest gives one file one
// worker and runs every case against one module instance, so a finding is
// recorded once per run; a setup that sharded a file across workers would
// double it, which is why the census prints how many entries it saw.
// UNIT: NAME-AND-ENTRY PAIRS, not names. One class defined in two registered
// screens' own css is two rows here, because each entry grades only its own
// sheet; the distinct-name count is printed beside it so a pair count can
// never be read as a population, or the other way round, without a comment.
const CENSUS: {
  dead: Array<[string, string]>;
  credit: Array<[string, string, string]>;
  /** Names the WIDENING excuses, counted apart from prefix credits (RULED 2026-10-14). */
  widened: Array<[string, string]>;
  undefined: Array<[string, string]>;
  seen: Set<string>;
  runs: number;
} = { dead: [], credit: [], widened: [], undefined: [], seen: new Set(), runs: 0 };

function recordDeadClassCredits(
  name: string,
  ownIndex: Map<string, string[]>,
  used: Set<string>,
  composed: Set<string>,
  prefixes: string[],
  external: Set<string>,
): void {
  // The other half of the number, and the half the suite cannot fail on:
  // names for which a PREFIX is the only claim that they are used. These
  // are not findings today -- a dynamicClassPrefixes entry is a legal
  // claim -- but they are precisely what the guard stopped calling dead,
  // and no deletion is defensible while they stay invisible. A whole-name
  // entry (p === cls) is not a credit here: it is graded by name in the
  // externalClasses/ledger cases instead. UNIT: name-and-entry pairs.
  for (const [cls] of ownIndex) {
    // THE WIDENING'S OWN BILL, counted here rather than argued (RULED 2026-10-14,
    // ruling 3 of todo-open-debt-program.md box 3: "THE WIDENING IS PERMISSIVE, SAY IT
    // IN THE SAME BREATH AS THE DROP"). resolveComposedClassNames is a PERMISSIVE
    // change -- it can only remove a dead-class finding, never create one -- so every
    // name it rescues is coverage the guard no longer exercises. Counted SEPARATELY
    // from the prefix credits because they are different claims: a prefix credit rests
    // on a legal dynamicClassPrefixes entry; a widened credit on a template literal
    // with no rule behind it. Before this the only record was prose in
    // screenExtraction.utils.ts:301-303.
    if (composed.has(cls) && !used.has(cls) && !external.has(cls)) {
      CENSUS.widened.push([name, cls]);
    }
    if (used.has(cls) || composed.has(cls) || external.has(cls)) continue;
    const by = prefixes.find((p) => p !== cls && cls.startsWith(p));
    if (by) CENSUS.credit.push([name, cls, by]);
  }
}

function collectDeadClasses(
  name: string,
  ownIndex: Map<string, string[]>,
  used: Set<string>,
  composed: Set<string>,
  prefixes: string[],
  external: Set<string>,
): string[] {
  const dead: string[] = [];
  // Own css ONLY — grading this over the union would make every shared
  // parent sheet unsatisfiable. See the two maps above.
  //
  // `composed` joins the excusal list here and nowhere else. Before it, a name
  // like role-badge--owner survived only because the prefix `role-badge--`
  // covered it -- a whole family excused by a string prefix, which is the same
  // shape as the file-wide reduced-motion amnesty. After it, the name survives
  // because a literal in this file reaches a className sink. Nothing is added to
  // `used`, so a name the resolver cannot see stays exactly as dead as it was.
  for (const [cls] of ownIndex) {
    if (
      !used.has(cls) &&
      !composed.has(cls) &&
      !external.has(cls) &&
      !prefixes.some((p) => cls.startsWith(p))
    ) {
      dead.push(cls);
    }
  }
  // Soft in NAME only. `expect.soft` does NOT "log a warning
  // rather than hard-fail" — it records a real failed assertion and
  // the run exits non-zero, so a dead class here fails the suite as
  // surely as cases 1 and 2 do. What soft actually buys is
  // sequencing: it lets this case report every dead class (and lets
  // the other two cases in this entry still run) instead of
  // aborting the file on the first one. The `console.warn` below is
  // the informative half; this line is the gate. Do not read the
  // word "soft", or that warn, as "advisory".
  CENSUS.seen.add(name);
  CENSUS.runs += 1;
  for (const cls of dead) CENSUS.dead.push([name, cls]);
  recordDeadClassCredits(name, ownIndex, used, composed, prefixes, external);
  return dead;
}

describe.each(SCREENS)(
  'CSS class integrity — $name',
  ({ name, tsx, css, parentCss, dynamicClassPrefixes, externalClasses, knownDynamicFragments, additionalTsx, selectorOnlyClasses }: ScreenEntry) => {
    const tsxPath = path.join(FEATURES_DIR, tsx);
    let tsxContent = fs.readFileSync(tsxPath, 'utf8');

    // Also scan additional TSX files (e.g. extracted section components)
    if (additionalTsx) {
      for (const extraTsx of additionalTsx) {
        const extraPath = path.join(FEATURES_DIR, extraTsx);
        tsxContent += fs.readFileSync(extraPath, 'utf8');
      }
    }

    const used = extractUsedClassNames(tsxContent);

    // ── Two reverse maps (className -> [file, ...]), split by DIRECTION ──
    //
    // The asymmetry IS the mechanism, so it gets stated rather than guessed:
    //
    //   case 1 (used -> defined)  walks own css UNION parentCss
    //   cases 2 and 3            walk own css ONLY
    //
    // Case 1 asks "can this class resolve at all?", and a shared parent sheet
    // really does provide it to this screen, so resolving short of the parent
    // would invent a missing-class failure for markup that renders fine.
    //
    // Cases 2 and 3 ask "is THIS ENTRY's sheet honest?", and answering them
    // over a union breaks. Grading case 3 (dead classes) against the union is
    // precisely what makes a shared sheet unsatisfiable: a parent's classes
    // are consumed across the whole family of children, never necessarily by
    // one of them, so every child would report the siblings' classes dead.
    // The mirror is measured, not hypothetical — screens-placeholder.css is
    // cited by 13 entries and all 13 screens use all 3 of its classes, which
    // is why those 13 case-3 bodies are provably empty today: scoped to the
    // citing entry's own css, that sheet has nothing left to call dead.
    // Scoping is also what keeps case 2 meaningful — see the note above the
    // scaffold entries.
    const ownIndex = new Map<string, string[]>();
    const definedIndex = new Map<string, string[]>();

    // Track unique files to avoid counting the same path twice
    // when the same class appears in the same file via compound selectors.
    const cssPaths = css.map((c) => path.join(FEATURES_DIR, c));
    // `css` resolves inside src/features, always. A `parentCss` path may
    // escape it only under ../theme/ — see the field's
    // docstring — and the coverage block refuses anything else, so this
    // branch cannot be reached by a sibling feature sheet posing as a
    // parent. Anything else stays joined as before.
    const parentPaths = (parentCss ?? []).map((c) =>
      c.startsWith('../theme/') ? path.resolve(FEATURES_DIR, c) : path.join(FEATURES_DIR, c),
    );

    const index = (target: Map<string, string[]>, cssPath: string) => {
      for (const cls of extractClassSelectors(fs.readFileSync(cssPath, 'utf8'))) {
        if (!target.has(cls)) {
          target.set(cls, []);
        }
        target.get(cls)!.push(cssPath);
      }
    };
    for (const cssPath of cssPaths) {
      index(ownIndex, cssPath);
      index(definedIndex, cssPath);
    }
    for (const cssPath of parentPaths) {
      index(definedIndex, cssPath);
    }

    // Class names the two readers cannot see because the value is composed first
    // and applied second -- an accumulator local, a conditional in a template held
    // in a local, a function returning literals, a map indexed in a template. Its
    // predicate is THIS entry's own sheet, never the parent union, and the result
    // is deliberately kept out of `used` below: a name only this resolver reaches
    // must not be able to satisfy the used-but-not-defined case. That confines the
    // widening to the dead-class case, where it can only REMOVE a finding. It is
    // still a permissive change, and the count it moves is in this commit body.
    const composed = resolveComposedClassNames(tsxContent, new Set(ownIndex.keys()));

    it(`every className used in ${name} has a CSS rule defined`, () => {
      const fragments = new Set(knownDynamicFragments ?? []);
      // The selector-only contract withholds a name from THIS report only when both
      // proofs hold; an unproven claim stays in `missing` like any other undefined
      // name, and nothing here is added to `used`. It is never a rescue from case 3.
      const provenSelectorOnly = new Set(
        (selectorOnlyClasses ?? []).filter(
          (n) => locatorReadNames().has(n) && classBuildingSites(featureDirOf(tsx)).has(n),
        ),
      );
      const missing: string[] = [];
      for (const cls of used) {
        // Resolves against own css UNION parentCss — see the two maps above.
        if (!definedIndex.has(cls) && !fragments.has(cls) && !provenSelectorOnly.has(cls)) {
          missing.push(cls);
        }
      }
      CENSUS.undefined.push(...missing.map((cls) => [name, cls] as [string, string]));
      expect(
        missing,
        `${name}: className(s) used but not defined: ${missing.join(', ')}`,
      ).toEqual([]);
    });

    it(`no className is defined in more than one CSS file for ${name}`, () => {
      const duplicates: string[] = [];
      // Own css ONLY: a parent sheet is shared, so a duplicate inside it is
      // the parent's owner's finding, not this entry's.
      for (const [cls, files] of ownIndex) {
        // Only flag if the class appears in multiple unique files
        const uniqueFiles = [...new Set(files)];
        if (uniqueFiles.length > 1 && used.has(cls)) {
          duplicates.push(
            `${cls} -> ${uniqueFiles.map((f) => path.basename(f)).join(', ')}`,
          );
        }
      }
      expect(
        duplicates,
        `${name}: className(s) duplicated across files:\n${duplicates.join('\n')}`,
      ).toEqual([]);
    });

    it(`every className defined in CSS is reachable from ${name} (no dead classes)`, () => {
      const prefixes = dynamicClassPrefixes ?? [];
      const external = new Set(externalClasses ?? []);
      const dead = collectDeadClasses(name, ownIndex, used, composed, prefixes, external);
      if (dead.length > 0) {
        console.warn(
          `[WARN] ${name}: className(s) defined in CSS but never referenced ` +
            `(consider removing if unused elsewhere):\n  ${dead.join('\n  ')}`,
        );
        expect.soft(dead, `Dead classes: ${dead.join(', ')}`).toEqual([]);
      }
    });
  },
);

// Declared after the describe.each above, so Vitest's declaration order runs
// it last and the accumulator is complete.
it('dead-class census: what the guard calls dead, and what a prefix rescues', () => {
  // Printed on the GREEN path. A count that only appears when the suite is
  // already red cannot license a deletion, which is the whole use of it.
  // The floor is why a zero may be believed: an entry that never ran and an
  // entry with nothing dead look identical otherwise.
  expect(
    CENSUS.runs,
    `dead-class census ran ${CENSUS.runs} of ${SCREENS.length} entries (over ${CENSUS.seen.size} distinct names -- two entries share a name) -- so the count below is not a blank`,
  ).toBe(SCREENS.length);
  const distinct = new Set(CENSUS.dead.map(([, cls]) => cls));
  const rescued = new Set(CENSUS.credit.map(([, cls]) => cls));
  
  for (const [entry, cls] of CENSUS.dead) console.log(`  DEAD  ${entry}: ${cls}`);
  const widened = new Set(CENSUS.widened.map(([, cls]) => cls));
  console.log(
    `dead-class census (${CENSUS.runs} graded entries / ${CENSUS.seen.size} distinct names): ` +
      `DEAD ${CENSUS.dead.length} pair(s) / ${distinct.size} distinct name(s); ` +
      `PREFIX-RESCUED ${CENSUS.credit.length} pair(s) / ${rescued.size} distinct name(s); ` +
      `WIDENING-RESCUED ${CENSUS.widened.length} pair(s) / ${widened.size} distinct name(s); ` +
      `USED-BUT-NOT-DEFINED ${CENSUS.undefined.length} pair(s)`,
  );
  for (const [entry, cls, by] of CENSUS.credit)
    console.log(`  RESCUED  ${entry}: ${cls} (only claim: prefix '${by}')`);
  for (const [entry, cls] of CENSUS.widened)
    console.log(`  WIDENING  ${entry}: ${cls} (only claim: resolveComposedClassNames -- a permissive rescue with no rule behind it)`);
  // The widening's bill is ASSERTED, not merely printed (RULING 3, 2026-10-14).
  // Two properties, both one-directional: the bucket must not be silent (a permissive
  // arm that stops rescuing anything has stopped working or been wired out from under
  // its census -- both need a re-rule, not a quiet zero), and it must stay DISJOINT from
  // the prefix bucket (merging them would hide 38 permissive rescues inside 65 rule-backed
  // credits, which is exactly the quiet loss of coverage box 3 was written to prevent).
  expect(
    CENSUS.widened.length,
    `the permissive widening rescued nothing, so its bill reads zero. Measured 38 of 152 graded pairs at 2026-10-14, across 37 distinct names (StaffManagementScreen, PaymentModal, GiftCardsScreen, RestaurantMenu, WorkspaceHome, MemosScreen, MemoBanner, KdsScreen, OfflineQueueScreen, ProductLookupScreen, StockCountsScreen, StaffLoginScreen). A zero here is not a clean tree.`,
  ).toBeGreaterThan(0);
  for (const [entry, cls] of CENSUS.widened) {
    expect(
      CENSUS.credit.some(([e, c]) => e === entry && c === cls),
      `${entry}: ${cls} is counted as BOTH a widening rescue and a prefix rescue -- the two buckets are different claims and must stay disjoint, or the widening's cost hides inside the prefix arm's.`,
    ).toBe(false);
  }
  for (const [entry, cls] of CENSUS.undefined)
    console.log(`  UNDEFINED  ${entry}: ${cls}`);
});


// ── Stylesheet coverage ──────────────────────────────────────────
//
// The three per-entry cases above only read what an entry NAMES, so the
// guard cannot see a stylesheet nobody cited. This one case auto-walks
// src/features/**/*.css and asks the single whole-tree question a
// registration guard can answer honestly: is every sheet claimed?
//
// BASELINE_UNCITED is a BASELINE, not a MUTE, and the difference is the
// whole point. `knownDynamicFragments` excuses a FINDING — the extractor
// read real markup on a registered screen and produced a claim about it,
// and this list says that claim is wrong. A path here postpones a CLAIM
// about a file nobody has read yet: nothing in it is asserted false, and
// every one of its 23 entries is a named path, not a prefix, not a
// pattern, not a directory. So the array can only shrink — registering a
// sheet (slice 2) or deleting one removes a line, and NOTHING here is a
// place to put a new one: not a rename, not a sheet that "will be
// registered next sprint", not the 28th line a lane adds because the
// coverage case turned red on its file. A NEW stylesheet has exactly one
// legal landing — its css, its tsx and its SCREENS entry in the SAME
// commit — and there is no third state, because a state a lane can fall
// into is the mute-shaped hole in another shape. The sequence that bought
// this sentence: 604ff27ad added retail/ScaleIndicator.css with its import
// line and no entry, and HEAD stayed red on the coverage case until
// c06450022 registered it — the gap between those two SHAs is a broken
// tree that reads as somebody else's fault, which is the whole reason the
// rule is written here rather than remembered.
//
// The other half of that law was prose-only, and the prose was the WRONG
// sentence: it called a paid-off line "inert" and its deletion "the
// courtesy, not the requirement". A cited sheet left listed is not inert —
// it goes back to ungraded the day its entry is removed, with no red to say
// so — and a listed path whose file is gone is a line that can never shrink,
// which makes the length of this array a lie about remaining debt either
// way. So both directions are now asserted, as the third check inside the
// coverage case below. The reason this half moved rather than the sibling's:
// themeTokenCompliance.test.ts:940-944 already enforces both directions of
// its own list and describes THIS array as the model for the phrase
// "shrink-only naming" — the analogy was being paid to a file that only
// policed one of them. Where the two lists genuinely differ, it is in what
// a stale line means there (a name whose miss was fixed, so the debt is
// paid) and here (a rename or a vanished file, so the claim was never about
// this tree) — and both readings still say the line must go.
//
// Why a baseline instead of asserting the whole tree today: the repo
// already chose this shape for the same problem. `verify-ftl-orphans.py`
// runs `--staged-only` as a HARD gate and `--census` as informational,
// because a whole-tree blocker is unusable — 93 honest candidates, of
// which an unknown fraction are detection gaps, means the first red run
// gets the gate disabled rather than the debt paid. Same here: blocking
// on 54 unread sheets would buy nothing, so the list was frozen at 54 —
// it has shrunk to 23 since, one line per sheet a landed entry cited, and
// every NEW sheet fails loud with its own filename.
// Every stylesheet under src, keyed the way SCREENS names it: a feature sheet loses its
// features/ prefix, anything else keeps its path from src (theme/components.css
// and friends). This is the universe the externalClasses case grades against, because a
// mute makes a claim about a sheet and a sheet outside the entry can only be found by
// walking sheets rather than by believing the list.
// Keys, not files: every sheet outside src/features sits in the map TWICE (bare key and
// parent-relative key), so any print that says "N sheets" must say which of the two it means.
function indexFileCount(index: Map<string, Set<string>>): number {
  let n = 0;
  for (const key of index.keys()) if (!key.startsWith('../')) n += 1;
  return n;
}

function allSheetIndex(): Map<string, Set<string>> {
  const out = new Map<string, Set<string>>();
  const root = path.resolve(process.cwd(), 'src');
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name === '__tests__' || ent.name === 'node_modules') continue;
        walk(full);
      } else if (ent.name.endsWith('.css')) {
        const rel = path.relative(root, full).replace(/\\/g, '/');
        const key = rel.startsWith('features/') ? rel.slice('features/'.length) : rel;
        const classes = new Set(extractClassSelectors(fs.readFileSync(full, 'utf8')));
        out.set(key, classes);
        // SAME FILE, BOTH SPELLINGS, ONE SET OBJECT. A cite for a sheet outside src/features is
        // written '../theme/<sheet>.css' — the grammar the citation case resolves at
        // :1653 and :2050 — while the key above is 'theme/<sheet>.css'. Two grammars
        // naming one file, and an equality lookup could only ever see one of them, so the prefix
        // arm graded those entries WITHOUT the shared sheet they had cited. Rewriting the DATA is
        // not safe: probeB proved the bare form throws ENOENT in the extractor case. So the index
        // resolves both, and the drift case at the foot of this file holds the two identical.
        if (!rel.startsWith('features/')) out.set('../' + rel, classes);
      }
    }
  };
  walk(root);
  return out;
}

// An exemption ledger, not a mute list: every externalClasses value the structural case
// below finds defined only inside its declaring entry must appear here WITH ITS REASON,
// and a member whose violation has gone away fails the case itself, so the ledger shrinks
// when the tree does rather than accreting decoration. Seeded from measurement, each
// citation re-read from source. The three names the last two boxes called candidate dead
// rules are deliberately NOT listed: staff-login-connection-group
// (auth/StaffLoginScreen.css), restaurant-pill-dot (restaurant/RestaurantMenu.css) and
// workspace-home-user (workspaces/WorkspaceHome.css) were each tested for a composition
// site and have none, so they are either live-and-unspeakable or dead rules, and both
// answers are a stylesheet question rather than an exemption this file may grant.
// 2026-09-15 ANSWERED -- all three were proven dead and deleted, each as ONE change (rule +
// entry value + open-question member together, because the staleness check below grades both
// lists in both directions). The list is now empty and the 5-member ledger below is the whole
// exemption surface. Dead proofs, five shapes each, all failing to exist outside the rule: JSX
// className, imperative/classList (the shape that saved workspace-card-ripple and restaurant-card
// here), template stem (a prefix cannot cover a shorter base, which is why the bare
// workspace-home-user died while -profile/-avatar/-avatar-inner/-info/-name/-role live at
// WorkspaceHome.tsx:239-247), string selector in any sheet or test, and ui/e2e locator (0 hits
// for all three). Relatives that look like references are Fluent message IDs, not classes:
// staff.ftl:146-150 and shared.ftl:344. restaurant-pill-dot had a second rule naming it, the
// compound .restaurant-category-pill--active .restaurant-pill-dot, which went in the same edit:
// a descendant selector for a class nothing can carry is the same dead rule, not a live site.
const EXTERNAL_CLASS_OPEN_QUESTIONS: { entry: string; value: string; question: string }[] = [
];

const EXTERNAL_CLASS_LEDGER: { entry: string; value: string; reason: string }[] = [
  // REMOVED 2026-10-19: `RestaurantMenu: restaurant-card`. It was a correct mute
  // for a real walk limitation -- MenuItemTile.tsx:211 composes the base in a local
  // (`let cardClass = 'restaurant-card'`), so the extractor never sees the literal.
  // It is gone because noise-ditherCompliance now requires `.restaurant-card::after`
  // in ui/src/theme/components.css (the card carries --shadow-md at
  // RestaurantMenu.css:898), and definedElsewhere() below indexes every sheet EXCEPT
  // this entry's own -- so that shared entry makes the value resolve elsewhere and
  // the violation this mute was paired with no longer fires. Keeping the member
  // would mean keeping a mute for a finding that cannot occur; the assertion's own
  // rule is that a healed value cannot stay. The dither requirement is the stronger
  // of the two (a real paint defect vs. a walk limitation), so it won. If the
  // overlay ever leaves components.css, this mute must come BACK.
  {
    entry: 'SettingsPage',
    value: 'settings-topology-container',
    reason: 'cross-consumer: defined at settings/SettingsPage.css:501, read by a literal className at features/locations/TopologyScreen.tsx:716; the only device pointing at a consumer, additionalTsx, was measured to cost 13 new used-but-undefined findings',
  },
  {
    entry: 'WorkspaceHome',
    value: 'workspace-card-ripple',
    reason: 'non-JSX: assigned imperatively at features/workspaces/WorkspaceHome.tsx:488, so it never enters the used set; removing its mute printed Dead classes and the value was restored',
  },
  {
    entry: 'KdsScreen',
    value: 'no-anim',
    reason: 'non-JSX: applied to document.body by classList.toggle at features/kds/KdsScreen.tsx:93-94, outside every component JSX and every prefix shape',
  },
];

// HOW A LINE LEAVES THIS LIST — two different routes, and only one is a citation.
//
// (a) BY REGISTRATION. The sheet's component (or the component that mounts it) is
//     reachable in production, so an entry can cite the sheet and the line is
//     deleted. Rounds 58-62 of this thread cleared five this way — SettingsScope
//     Tag.css (via LocalPaymentSettingsCard's additionalTsx), MemoBanner.css,
//     TopologyScreen.css, TopologyRevisionBrowser.css and NodeTopologyEditor.css —
//     taking the list 23 -> 18. This is the majority case.
//
// (b) ONLY BY DELETION, or by deciding a never-rendered component should mount.
//     Four sheets BELOW have no mount at all (it was five until round 192 deleted
//     inventory/TransitAuditScreen.css along with its screen): their component is
//     referenced by nothing but its own file and its own test, and every other
//     "reference" in the tree is prose inside a CSS comment. They are
//     inventory/ShiftBar.css, inventory/ThresholdConfigScreen.css,
//     inventory/TransactionLogScreen.css and (elsewhere) WeightScaleWidget.
//     Registering one of these would buy a green over markup no user can reach.
//
// This split is not new here — it is recorded in
// .agents/planning/manager-journal-pos-screen-refactor-23-part-3.md:1147 ("THE NINE
// NO-MOUNT SHEETS ... Possible dead CSS, not a missing registration") and :4425
// ("roughly 20 of the 28 leave by registration, and the other 8 leave only by
// deletion or by deciding a never-rendered component should mount"), where a prior
// pass already REFUSED to register TransactionLogScreen for exactly this reason.
// The note is repeated at the list because that is where a reader stands when the
// question comes up.
//
// Three more in the list cannot be cleared by citing the obvious owner either:
//   - sales/widgets/widgets.css: OWNED AND IMPORTED (SalesDashboardScreen.tsx:7), but
//     blocked on a PRODUCT DECISION, not on measurement. It collides with the screen's
//     own sheet: reporting-dashboard and reporting-dashboard-grid are defined in BOTH
//     widgets.css and SalesDashboardScreen.css, and the two grids disagree —
//     widgets.css uses auto-fill with grid-column spans, SalesDashboardScreen.css uses
//     repeat(2, 1fr). Which one is intended is a design question; import order is NOT a
//     tiebreak (auto-fill creates real columns and honours spans, so neither grid is
//     provably inert — a claim I made once and had to retract). Until an owner picks,
//     no entry can cite it without asserting an answer nobody made.
//   - design/brand-tokens.css: imported by no file BY DESIGN, and this one is NOT a
//     gap. It is auto-generated by scripts/release/sync-branding.ps1:364 ("DO NOT EDIT BY
//     HAND") and holds five --brand-* tokens for tenant overrides. The runtime theme
//     path is JS, not CSS — ThemeProvider.tsx:121-122 calls deriveAccentPalette() and
//     applyAccentPalette() against the database primary_colour setting — so the sheet
//     is a build-time reference that nothing needs to load. The ADR that owns it says
//     so in as many words: docs/decisions/2026-07-15-whitelabel-branding-system.md:392
//     "Brand CSS is reference-only ... This is a documented gap that could be addressed
//     in the future". It stays listed until that future arrives; it is not work.
//     (design/DesignSystem.css WAS a real gap of this shape and is now fixed and cited:
//     the page wrote 28 ds-* classes and imported no CSS at all.)
//   - settings/WorkspaceSettingsModal.module.css: a CSS MODULE, whose class names
//     are hashed at build; the guard may be structurally unable to grade it.
const BASELINE_UNCITED: string[] = [
  'analytics/AnalyticsScreen.css',
  'design/TooltipPreview.css',
  'design/brand-tokens.css',
  'inventory/ShiftBar.css',
  'inventory/ThresholdConfigScreen.css',
  'inventory/TransactionLogScreen.css',
  'marketplace/AddonsMarketplace.css',
  'sales/widgets/widgets.css',
  'settings/WorkspaceSettingsModal.module.css',
];

function parentDefinedClasses(
  entry: ScreenEntry,
  parents: string[],
  findings: string[],
): Set<string> {
  const parentDefined = new Set<string>();
  for (const p of parents) {
    const file = p.startsWith('../theme/')
      ? path.resolve(FEATURES_DIR, p)
      : path.join(FEATURES_DIR, p);
    if (!fs.existsSync(file)) {
      findings.push(`${entry.name}: parentCss names a sheet that does not exist: ${p}`);
      continue;
    }
    for (const cls of extractClassSelectors(fs.readFileSync(file, 'utf8'))) {
      parentDefined.add(cls);
    }
  }
  return parentDefined;
}

function entryLeanerClasses(entry: ScreenEntry): string[] {
  let source = fs.readFileSync(path.join(FEATURES_DIR, entry.tsx), 'utf8');
  for (const extraTsx of entry.additionalTsx ?? []) {
    source += fs.readFileSync(path.join(FEATURES_DIR, extraTsx), 'utf8');
  }
  const ownDefined = new Set<string>();
  for (const c of entry.css) {
    for (const cls of extractClassSelectors(fs.readFileSync(path.join(FEATURES_DIR, c), 'utf8'))) {
      ownDefined.add(cls);
    }
  }
  const fragments = new Set(entry.knownDynamicFragments ?? []);
  const external = new Set(entry.externalClasses ?? []);
  const prefixes = entry.dynamicClassPrefixes ?? [];
  const leaners = [...extractUsedClassNames(source)].filter(
    (u) =>
      !ownDefined.has(u) &&
      !fragments.has(u) &&
      !external.has(u) &&
      !prefixes.some((pre) => u.startsWith(pre)),
  );
  return leaners;
}

function parentCssFindings(entry: ScreenEntry): string[] {
  // A citation is a claim about provenance, so it has to be checkable
  // rather than declarative: the named sheet must exist, and every name
  // the entry leans on it for must actually be defined in it. "Leans on
  // it for" = used by this entry's markup, NOT defined by the entry's own
  // css, and not already excused by that entry's own declared exemptions
  // (a muted or prefixed name is not being attributed to the parent).
  const parents = entry.parentCss ?? [];
  if (parents.length === 0) return [];
  const findings: string[] = [];
  const parentDefined = parentDefinedClasses(entry, parents, findings);
  const leaners = entryLeanerClasses(entry);
  const unbacked = leaners.filter((u) => !parentDefined.has(u)).sort();
  if (unbacked.length > 0) {
    findings.push(
      `${entry.name}: cited parent sheet(s) (${parents.join(', ')}) do not define: ${unbacked.join(', ')}`,
    );
  }
  if (leaners.length === 0) {
    findings.push(
      `${entry.name}: parentCss citation ${parents.join(', ')} is vacuous — nothing this entry uses needs it, so it teaches nothing and hides a stale cite`,
    );
  }
  return findings;
}

describe('stylesheet coverage', () => {
  it('every .css under src/features is cited by an entry, or listed in BASELINE_UNCITED', () => {
    const cited = new Set<string>();
    for (const entry of SCREENS) {
      for (const c of entry.css) cited.add(c);
      for (const c of entry.parentCss ?? []) cited.add(c);
    }

    const found: string[] = [];
    const walk = (dir: string) => {
      for (const dirent of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, dirent.name);
        if (dirent.isDirectory()) walk(p);
        else if (dirent.name.endsWith('.css')) {
          found.push(path.relative(FEATURES_DIR, p).split(path.sep).join('/'));
        }
      }
    };
    walk(FEATURES_DIR);

    const offenders = found
      .filter((sheet) => !cited.has(sheet) && !BASELINE_UNCITED.includes(sheet))
      .sort();

    expect(
      offenders,
      `uncited: ${offenders.length} (baseline ${BASELINE_UNCITED.length}) — sheet(s) no entry cites via css or parentCss and no line of BASELINE_UNCITED names: ${offenders.join(', ')} — if this is a NEW sheet, author its entry: a new stylesheet may not join a shrink-only list, so land its css, its tsx and its SCREENS entry in the same commit. Only an existing sheet nobody has read belongs in BASELINE_UNCITED (see the block above).`,
    ).toEqual([]);

    // Second structural check in this same case: WHERE a parent may live.
    // `css` is always inside src/features; `parentCss` may escape it only
    // under the one theme prefix the field's docstring allows. This cannot
    // be derived from imports because the guard reads no import edge at all
    // — it opens the paths the entry itself names — so an escaping path is
    // either a theme sheet or unverifiable prose. `../sales/PaymentModal.css`
    // would resolve, would satisfy case 1, and would still be a lie about
    // who owns the name: a sibling's sheet is not this screen's parent.
    const escaping = SCREENS.flatMap((entry) =>
      (entry.parentCss ?? [])
        .filter((p) => p.split('/').includes('..') && !p.startsWith('../theme/'))
        .map((p) => `${entry.name}: ${p}`),
    ).sort();
    expect(
      escaping,
      `parentCss: ${escaping.length} citation(s) leave src/features without naming a theme sheet — the only prefix allowed is ../theme/: ${escaping.join(', ')}`,
    ).toEqual([]);

    // Third structural check in this same case, and the reason the block
    // above can now say "shrink-only" about BOTH directions instead of one:
    // a listed path that an entry already cites is paid-off debt still being
    // counted, and a listed path with no file behind it is a ghost that can
    // never be cleared. Neither is an offender in the first check — a sheet
    // in both sets is by construction not uncited — so the list could rot in
    // either direction while this case stayed green.
    const walked = new Set(found);
    const stale: string[] = [];
    for (const sheet of BASELINE_UNCITED) {
      if (cited.has(sheet)) {
        stale.push(`paid-off: ${sheet} is already cited by an entry — delete the line, the debt is cleared`);
      } else if (!walked.has(sheet)) {
        stale.push(`ghost: ${sheet} is not a stylesheet under src/features anymore — the line can never shrink`);
      }
    }
    const seen = new Set<string>();
    for (const sheet of BASELINE_UNCITED) {
      if (seen.has(sheet)) stale.push(`duplicated: ${sheet} is listed twice`);
      seen.add(sheet);
    }
    stale.sort();
    expect(
      stale,
      `BASELINE_UNCITED: ${stale.length} dishonest line(s) (baseline ${BASELINE_UNCITED.length}) — the list is shrink-only in BOTH directions: a path an entry already cites must be deleted, and a path with no file behind it is a ghost. A NEW sheet never joins this list; author its entry instead. ${stale.join(' | ')}`,
    ).toEqual([]);
  });

  it('every parentCss citation names a sheet that defines what it is cited for', () => {
    const findings = SCREENS.flatMap((entry) => parentCssFindings(entry));
    expect(
      findings,
      `parentCss citation(s) not earning their place: ${findings.length} — ${findings.join(' | ')}`,
    ).toEqual([]);
  });
});

// ── The extractor itself ─────────────────────────────────────────
//
// Everything above tests the SCREENS against the extractor, so a bug in the extractor
// shows up as a false finding about a screen rather than as a failure here. That is how
// the interpolation strip went unnoticed: `body.replace(/\$\{[^}]*\}/g, '')` stopped at
// the first `}` even when that brace belonged to something nested, and KdsHamburgerPanel
// :415 embeds `/^#[0-9a-f]{6}$/i` -- a quantifier brace -- inside `${...}`. The residue
// glued itself to the preceding class name, so `kds-hex-input` was reported DEAD while
// genuinely in use. These cases pin the behaviour directly, so a future regression fails
// here with a message about the extractor instead of a misleading one about a screen.

  it('every externalClasses value names a rule defined outside its declaring entry', () => {
    // The entry's OWN css only: a sheet this entry cites as parentCss counts as OUTSIDE
    // it, because the claim a mute makes is that the rule lives beyond the css this entry
    // owns, and a parent-cited shared sheet satisfies that (ruling one). Written the other
    // way round first, the case went red on AppearanceSettings: section-loading, a value
    // defined in the parent -- an inverted ruling caught by the assertion, not by reading.
    const index = allSheetIndex();
    const definedElsewhere = (entry: ScreenEntry, cls: string) => {
      const own = new Set(entry.css);
      for (const [sheet, classes] of index) {
        if (!own.has(sheet) && classes.has(cls)) return true;
      }
      return false;
    };
    const violations = SCREENS.flatMap((entry) =>
      (entry.externalClasses ?? [])
        .filter((cls) => !definedElsewhere(entry, cls))
        .map((cls) => `${entry.name}: ${cls}`),
    );
    const ledger = new Set(EXTERNAL_CLASS_LEDGER.map((m) => `${m.entry}: ${m.value}`));
    // Count assertion BEFORE any expectation: a case over an empty population reads
    // exactly like a clean tree, which is how three devices in this session landed as a
    // comment without data or as a census of zero.
    const graded = SCREENS.reduce((n, e) => n + (e.externalClasses?.length ?? 0), 0);
    console.log(
      `externalClasses ledger case: ${indexFileCount(index)} sheet files indexed (${index.size} keys), ${graded} values graded, ${violations.length} violation(s), ${EXTERNAL_CLASS_LEDGER.length} ledger member(s)`,
    );
    expect(index.size).toBeGreaterThan(100);
    expect(graded).toBeGreaterThan(0);
    const asked = new Set(EXTERNAL_CLASS_OPEN_QUESTIONS.map((m) => `${m.entry}: ${m.value}`));
    // Graded, not waived: an open question is listed so the check neither agrees with the
    // mute nor turns the tree red for a stylesheet owner's decision, and every member of
    // BOTH lists is still required to have a live violation below, so a resolved question
    // fails the case until it is struck here too.
    console.log(
      `  of which ledgered=${[...ledger].filter((m) => violations.includes(m)).length} open-question=${[...asked].filter((m) => violations.includes(m)).length}`,
    );
    expect(violations.filter((v) => !ledger.has(v) && !asked.has(v))).toEqual([]);
    // No exempt member without a matching violation, so a healed value cannot stay.
    expect([...ledger].filter((m) => !violations.includes(m))).toEqual([]);
    expect([...asked].filter((m) => !violations.includes(m))).toEqual([]);
  });

describe('selector-only class claims', () => {
  // Three structural whole-tree cases, one per half of the contract plus the
  // anti-rescue clause. They grade the DECLARATION, so a wrong claim is a finding
  // against the entry that made it — the property none of the three believed arrays
  // has. Entries and the uncited baseline are untouched by them: the contract adds
  // cases without adding coverage, and that asymmetry is the point.
  const claims = SCREENS.filter((e) => (e.selectorOnlyClasses ?? []).length > 0);

  it('every selectorOnlyClasses name is read by a ui/e2e locator', () => {
    const read = locatorReadNames();
    const findings: string[] = [];
    for (const entry of claims) {
      for (const cls of entry.selectorOnlyClasses ?? []) {
        if (!read.has(cls)) {
          findings.push(`${entry.name}: ${cls} — declared selector-only, no locator in ui/e2e reads it`);
        }
      }
    }
    expect(findings, `Unproven selector-only claims (locator half).\n${findings.join('\n')}`).toEqual([]);
  });

  it('every selectorOnlyClasses name is built by production code in its own feature dir', () => {
    const findings: string[] = [];
    for (const entry of claims) {
      const built = classBuildingSites(featureDirOf(entry.tsx));
      for (const cls of entry.selectorOnlyClasses ?? []) {
        if (!built.has(cls)) {
          findings.push(
            `${entry.name}: ${cls} — declared selector-only, no production file under ` +
              `src/features/${featureDirOf(entry.tsx)}/ names it`,
          );
        }
      }
    }
    expect(findings, `Unproven selector-only claims (markup half).\n${findings.join('\n')}`).toEqual([]);
  });

  it('no selectorOnlyClasses name is silently excusing a rule that still styles it', () => {
    const findings: string[] = [];
    for (const entry of claims) {
      const defined = ownSheetSelectors(entry);
      for (const cls of entry.selectorOnlyClasses ?? []) {
        if (defined.has(cls)) {
          findings.push(
            `${entry.name}: ${cls} — declared selector-only but a rule in its own sheet ` +
              `still styles it; a rule whose only consumer is a locator is delete-candidate debt`,
          );
        }
      }
    }
    expect(findings, `Selector-only claims contradicted by a real rule.\n${findings.join('\n')}`).toEqual([]);
  });
});

describe('extractUsedClassNames', () => {
  it('reads a plain static className', () => {
    expect(extractUsedClassNames('<div className="a b" />')).toEqual(new Set(['a', 'b']));
  });

  it('keeps the base class when an interpolation contains a regex quantifier', () => {
    // The exact shape from KdsHamburgerPanel.tsx:415.
    const src = 'className={`kds-hex-input${hexDraft?.key === key && !/^#[0-9a-f]{6}$/i.test(hexDraft.value) ? \' kds-hex-input--invalid\' : \'\'}`}';
    const got = extractUsedClassNames(src);
    expect(got.has('kds-hex-input')).toBe(true);
    expect(got.has('kds-hex-input--invalid')).toBe(true);
    // The failure mode was residue, so assert the absence explicitly rather than only
    // that "something" was found.
    expect([...got].some((c) => c.includes('0-9a-f'))).toBe(false);
  });

  it('keeps the base class through nested braces and template-in-interpolation', () => {
    const src = 'className={`pos-cart-line-wrap${items.map((i) => ` col-${i.n}`)} x`}';
    const got = extractUsedClassNames(src);
    expect(got.has('pos-cart-line-wrap')).toBe(true);
    expect(got.has('x')).toBe(true);
  });

  it('handles an interpolation that ends the template', () => {
    const got = extractUsedClassNames('className={`a${cond}`}');
    expect(got.has('a')).toBe(true);
  });
});

// -- The allowlist grades itself -----------------------------------
//
// Every case above asks what a declared prefix EXCUSES. None asked whether the
// prefix itself still reaches anything, and that is the door this arm closes: an
// allowance matching no rule in any sheet and no site in any walked source is a
// mute over a name family that no longer exists, and it fails quietly forever --
// 'data-mgmt-toast--' sat here for 68 days after f16c7ead5 (2026-07-09, remove
// stale toast CSS; 0 inserted / 38 deleted on settings/DataManagementScreen.css)
// took away the .data-mgmt-toast family it was written to cover, and not one
// printed number in this file moved: 137 sheets, 37 values graded, 4 violations,
// 4 ledger members, 22 prefix-rescued -- all read the same with it or without it.
//
// FAILURE, not a printed count with a floor, on purpose. The census already prints
// how many names a prefix SAVES, so a prefix that saves nothing adds zero to that
// print and hides inside a healthy-looking number; that is the exact shape these
// lines survived in. And the graded population is curated inside this file, so a
// shrinking universe IS the symptom -- a floor over it would be scored by the same
// list it is meant to police.
//
// Both halves are read over the whole walked tree rather than over the declaring
// entry, so the arm cannot call a live stem inert merely because a screen failed to
// register the file that writes it: 'kds-column--' matches no rule in any sheet
// (its three names are carried by selectorOnlyClasses and located from ui/e2e
// instead) and still PASSES here, because features/kds/KdsLayoutMasonry.tsx
// composes the stem. That is the line between inert and out-of-scope, and it is why
// the code half exists at all.
//
// This case sits outside the header formula at :53, which already under-counts
// (3 x 86 entries + 4 extractor + 2 coverage = 264 against the 269 that ran at
// af4b27238). It adds one.
function walkedSourceText(): string {
  const root = path.resolve(process.cwd(), 'src');
  const parts: string[] = [];
  const walk = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name === '__tests__' || ent.name === 'node_modules') continue;
        walk(full);
      } else if (/\.tsx?$/.test(ent.name)) {
        parts.push(fs.readFileSync(full, 'utf8'));
      }
    }
  };
  walk(root);
  return parts.join('|');
}

// Exact-or-boundary coverage, the convention scripts/verify/verify-ftl-orphans.py:410
// encodes (`n == p or n.startswith(p + '-')`), lifted to class names. A bare
// startsWith lets a WHOLE NAME prefix its own longer siblings, so the ledger
// entry 'sc-badge--draft' would be credited by 'sc-badge--drafting' -- a name
// that was never an allowance -- and the entry would pay no debt while looking
// live. The third clause is not new slack: a prefix that already ends in a
// delimiter (the BEM '--' forms here) has no character left to demand, so its
// boundary IS the prefix.
function prefixCovers(name: string, p: string): boolean {
  if (name === p) return true;
  if (name.startsWith(p + '-')) return true;
  return p.endsWith('-') && name.startsWith(p) && name.length > p.length;
}

interface PrefixArmAccumulator {
  inert: string[];
  noSheets: string[];
  credited: Map<string, string[]>;
  parentOnly: string[];
  uncreditedLive: string[];
  graded: number;
}

interface PrefixArmResult extends PrefixArmAccumulator {
  index: Map<string, Set<string>>;
  names: string[];
}

interface OwnSheetReach {
  own: Set<string>;
  ownClasses: string[];
  ownCssClasses: Set<string>;
  parentSheetOf: Map<string, string>;
  sheetsIndexed: number;
}

function ownSheetReach(entry: ScreenEntry, index: Map<string, Set<string>>): OwnSheetReach {
  // OWNED sheets only -- the same scoping the dead-class census already uses
  // (:1738 iterates ownIndex, and ruling one at :2116 counts a parent-cited
  // shared sheet as owned). A prefix credited by a class some other screen
  // defined is collecting credit for a family this entry does not own.
  const own = new Set([...entry.css, ...(entry.parentCss ?? [])]);
  const ownClasses: string[] = [];
  // The two halves of that same citation, recorded SIDE BY SIDE and never merged. This exists
  // only for the split print below: `ownClasses` keeps feeding `credited` / `inert` /
  // `residual` / `graded` exactly as before, and no value is re-classified by it.
  // `prefix credit` counts a value that credits any class in css ∪ parentCss; the dead-class
  // walk iterates `ownIndex`, which is fed from `cssPaths` alone at :1794-1797 while
  // `parentPaths` reach only `definedIndex` (:1798-1800) -- the field doc's own sentence at
  // :115-118. Those are two
  // different questions and the file has been answering them in two different ways, so a value
  // can be credited to one half and invisible to the other IN THE SAME RUN. Which half is
  // authoritative is an open question in the plan doc and is NOT ruled here -- the line below
  // just makes the size of the disagreement print itself every run instead of being argued.
  const ownCssPaths = new Set(entry.css);
  const ownCssClasses = new Set<string>();
  const parentSheetOf = new Map<string, string>();
  let sheetsIndexed = 0;
  for (const [sheet, classes] of index) {
    if (!own.has(sheet)) continue;
    sheetsIndexed += 1;
    for (const cls of classes) ownClasses.push(cls);
    if (ownCssPaths.has(sheet)) { for (const cls of classes) ownCssClasses.add(cls); }
    else { for (const cls of classes) if (!parentSheetOf.has(cls)) parentSheetOf.set(cls, sheet); }
  }
  return { own, ownClasses, ownCssClasses, parentSheetOf, sheetsIndexed };
}

function noSheetsFinding(entry: ScreenEntry, reach: OwnSheetReach): string | null {
  const declared = entry.dynamicClassPrefixes ?? [];
  const { own, sheetsIndexed, ownClasses } = reach;
  if (declared.length > 0 && (own.size === 0 || sheetsIndexed === 0 || ownClasses.length === 0)) {
    return (
      entry.name + ': declares ' + declared.length + ' dynamicClassPrefixes value(s) but reads 0 class names from its own citation (' + own.size + ' path(s) cited, ' + sheetsIndexed + ' indexed, ' + ownClasses.length + ' class names read; cited: ' + ([...own].join(', ') || 'none') + ') — its prefixes cannot be graded on the rule side at all, so they are reported HERE rather than as inert allowances'
    );
  }
  return null;
}

function parentOnlyCredit(
  entry: ScreenEntry,
  prefix: string,
  hits: string[],
  reach: OwnSheetReach,
): string | null {
  const { ownCssClasses, parentSheetOf } = reach;
  // The split, read off the SAME `hits` -- no second lookup, no re-classification. A value
  // lands here when every class it credits sits in a sheet the entry cites as `parentCss`:
  // credited under this arm's rule, unreachable by the dead walk's. Named in the census's
  // own shape (RESCUED <entry>: <cls> (only claim: prefix 'x')), because a count of this
  // without the membership beside it is exactly the kind of number that gets re-baselined.
  if (hits.length > 0 && !hits.some((cls) => ownCssClasses.has(cls))) {
    const uniq = [...new Set(hits)];
    const via = [...new Set(uniq.map((cls) => parentSheetOf.get(cls) ?? 'unresolved sheet'))].sort();
    return (entry.name + ': ' + prefix + ' (only credit: parentCss ' + via.join('+') + ' x' + uniq.length + ': ' + uniq.join(', ') + ')');
  }
  return null;
}

function residualFinding(
  entry: ScreenEntry,
  prefix: string,
  hits: string[],
  hasSite: boolean,
  reach: OwnSheetReach,
): string | null {
  const { own, ownClasses, sheetsIndexed } = reach;
  // Annotated with the entry's OWN reach, so the residual is distinguishable from a lookup
  // miss without re-running anything: an entry that reads 0 class names from its own
  // citation is a LEDGER HOLE and is labelled one, never left to read like a clean pass.
  if (hits.length === 0 && hasSite) {
    return (
      entry.name + ' :: ' + prefix + ' [own citation resolved to ' + ownClasses.length + ' class name(s) from ' + sheetsIndexed + ' of ' + own.size + ' cited path(s)' + (sheetsIndexed === 0 ? ' — LEDGER HOLE: this entry cites nothing resolvable, so its pass rests on a composition site alone' : ' — citation resolved, so this is a site-only pass, NOT a lookup miss') + ']'
    );
  }
  return null;
}

function inertFinding(
  entry: ScreenEntry,
  prefix: string,
  index: Map<string, Set<string>>,
  reach: OwnSheetReach,
): string {
  const { own, ownClasses, sheetsIndexed } = reach;
  // The message has to be true about the population this arm actually graded. The old
  // wording — "0 rules in 137 sheets" — was FALSE AS PRINTED for the four standing
  // StockCountDetail findings: those four rules exist, in
  // ui/src/features/inventory/StockCountsScreen.css, one of the 137. It told a reader to
  // edit a stylesheet when the gap is a citation in this ledger. So: report the count
  // inside the sheets THIS entry owns, and name the sibling sheet when the family is
  // found there. Same push condition; the population it described is gone. That message
  // stood for exactly four findings, all of them the StockCountDetail sc-badge--* copy of
  // StockCountsScreen's family, and all four were STRUCK AT THE SOURCE 2026-09-16 · DSH —
  // the ledger entry, not the tree (see the note at :1025: 0 rules in this entry's own
  // sheet, a parentCss cite refused as vacuous at :2070, a css cite refused as duplicate+
  // 17 dead). Graded fell 108 -> 104 with this branch now printing 0, which is the point:
  // a mute that credits nothing in the citing entry's own reach is a hole, not a finding.
  const elsewhere: string[] = [];
  for (const [sheet, classes] of index) {
    // Canonical spelling only: since 5cdfcd601 every shared sheet is in the map twice
    // (bare key and ../-key, same Set object), and naming a file twice would read as two
    // places to look. The alias can never hold a name the bare key lacks — one object.
    if (own.has(sheet) || sheet.startsWith('../')) continue;
    let n = 0;
    for (const cls of classes) if (prefixCovers(cls, prefix)) n += 1;
    if (n > 0) elsewhere.push(sheet + ' x' + n);
  }
  return (
    entry.name + ': ' + prefix + ' — 0 of ' + ownClasses.length + ' class name(s) read from this entry\'s ' + sheetsIndexed + ' cited sheet(s) are covered by the prefix, and 0 composition sites in any walked source' + (elsewhere.length > 0 ? '; the family IS defined elsewhere (' + elsewhere.join(', ') + '), outside this citation — so the fix is the ledger cite or the entry, NOT a stylesheet' : '; the prefix matches no rule in any of the ' + index.size + ' indexed sheets')
  );
}

function gradePrefix(
  entry: ScreenEntry,
  prefix: string,
  index: Map<string, Set<string>>,
  sources: string,
  reach: OwnSheetReach,
  acc: PrefixArmAccumulator,
): void {
  acc.graded += 1;
  const hits = reach.ownClasses.filter((cls) => prefixCovers(cls, prefix)).sort();
  if (hits.length > 0) acc.credited.set(entry.name + ' :: ' + prefix, hits);
  const parentOnly = parentOnlyCredit(entry, prefix, hits, reach);
  if (parentOnly) acc.parentOnly.push(parentOnly);
  if (reach.ownClasses.length === 0) return; // ledger hole: one noSheets finding per entry, not N manufactured inert ones
  const hasRule = hits.length > 0;
  const hasSite = sources.includes(prefix);
  const residual = residualFinding(entry, prefix, hits, hasSite, reach);
  if (residual) acc.uncreditedLive.push(residual);
  if (!hasRule && !hasSite) acc.inert.push(inertFinding(entry, prefix, index, reach));
}

function gradeEntryPrefixes(
  entry: ScreenEntry,
  index: Map<string, Set<string>>,
  sources: string,
  acc: PrefixArmAccumulator,
): void {
  const reach = ownSheetReach(entry, index);
  const hole = noSheetsFinding(entry, reach);
  if (hole) acc.noSheets.push(hole);
  for (const prefix of entry.dynamicClassPrefixes ?? []) {
    gradePrefix(entry, prefix, index, sources, reach, acc);
  }
}

function runPrefixArm(): PrefixArmResult {
  const index = allSheetIndex();
  const defined = new Set<string>();
  for (const classes of index.values()) for (const cls of classes) defined.add(cls);
  const names = [...defined];
  const sources = walkedSourceText();
  // A LEDGER HOLE, kept in its own list on purpose: an entry that cites no sheet whose
  // classes are indexed can never produce a hit, so every prefix it declares would land in
  // `inert` looking exactly like a real unowned allowance. A guard that cannot tell missing
  // data from bad data gets blamed on the data, so the hole is named per entry instead.
  // Graded values whose EVERY credit lives in a parent-cited sheet -- see the split print below.
  // A LIST AND A LINE, nothing more: it feeds no assertion, so it cannot decide which reading of
  // the citation is authoritative. Unit: values, named per value (the census's unit is names).
  // Graded values that passed ONLY because some source string contains the prefix, with no
  // class of their own inside the entry's cited sheets. Printed by name: the identity this
  // line exists to keep auditable is graded = credited + inert + residual, and every term
  // of it is named. Three dated reads of the same identity, each closed: 108 = 103 + 4 + 1
  // while the four StockCountDetail sc-badge--* mutes stood unearned; 104 = 103 + 0 + 1
  // once they were struck at the ledger; 107 = 107 + 0 + 0 once the badge family was hoisted
  // into its own imported sheet and the mutes became credit. This box reads 100 = 100 + 0 + 0
  // -- seven whole-name mutes that the census never credited as a sole claim removed, with
  // inert and residual both still zero, so the shrink is the ledger getting thinner, not a
  // term going missing.
  const acc: PrefixArmAccumulator = {
    inert: [],
    noSheets: [],
    credited: new Map<string, string[]>(),
    parentOnly: [],
    uncreditedLive: [],
    graded: 0,
  };
  for (const entry of SCREENS) gradeEntryPrefixes(entry, index, sources, acc);
  return { ...acc, index, names };
}

it('no dynamicClassPrefixes value is an inert allowance (the prefix arm)', () => {
  const { index, names, inert, noSheets, credited, parentOnly, uncreditedLive, graded } =
    runPrefixArm();
  console.log(
    'inert-prefix arm: ' + graded + ' dynamicClassPrefixes values graded against ' + names.length + ' defined class names over ' + indexFileCount(index) + ' sheet FILES (' + index.size + ' index keys: shared sheets are spelled two ways on purpose); ' + inert.length + ' inert; ' + noSheets.length + ' entries cite no indexed sheet; floor 100 of baseline 108',
  );
  // Extended, not replaced: the arm already printed graded/inert; it now also
  // prints how many of those graded values are rescued by a credit, and WHICH
  // prefix and names did the rescuing, so an entry that credits nothing is
  // distinguishable from one that credits a family it does not own.
  console.log(
    'prefix credit: ' + credited.size + ' of ' + graded + ' graded values credit at least one class defined inside the sheets their own entry cites',
  );
  // The split, printed beside the number it splits. `prefix credit` counts css ∪ parentCss; the
  // dead-class walk above takes own `css` alone (`ownIndex` at :1794-1797, `parentPaths` only
  // into `definedIndex` at :1798-1800), so a value can be credited to one reading and invisible
  // to the other in the same run, and until now the only way to find that out was to read both
  // implementations and reason about it -- which is how it became an argument in a plan doc.
  // Measured rather than assumed before this line was written: a probe over today's ledger found
  // exactly 4 such values, all four the StockCountDetail copy of the badge family
  // (sc-badge--draft / --in_progress / --completed / --cancelled), each crediting ONE class, in
  // inventory/StockCountBadge.css, the sheet 960d00568 hoisted out of StockCountsScreen.css;
  // 0 of them in StockCountDetail.css. It also found two values NOT counted here because they
  // credit both halves -- KdsScreen :: kds-ticket (own 40, parent 3) and :: kds-workspace
  // (own 3, parent 1) -- and it did NOT find sc-add-line-item-- (1 own) or sc-diff- (2 own).
  // Neither half is made authoritative: no expect() reads this list, nothing in graded /
  // credited / inert / residual moves, and the number is a print, not a ruling.
  console.log(
    'prefix credit split: PARENT-ONLY-CREDITED ' + parentOnly.length + ' of ' + graded + ' graded value(s) credit a class that exists ONLY in a sheet their entry cites as parentCss — 0 credit in the entry\'s own css, so the dead-class walk never sees them and this arm counts them as credit; neither reading is overruled and both are printed || the other half of the split is ' + (credited.size - parentOnly.length) + ' of ' + graded + ' with at least one own-css class, sum check ' + parentOnly.length + ' + ' + (credited.size - parentOnly.length) + ' = ' + credited.size + ' credited',
  );
  // Named one per line, in the census's own shape (RESCUED <entry>: <cls> (only claim: ...)),
  // because a count of this without the membership beside it is a number somebody will re-take.
  for (const v of parentOnly.slice().sort()) console.log('  PARENT-ONLY  ' + v);
  console.log(
    'prefix arm arithmetic: ' + graded + ' graded = ' + credited.size + ' credited + ' + inert.length + ' inert + ' + uncreditedLive.length + ' residual [site-only pass, no class of their own in the entry\'s own sheets] — ' + (uncreditedLive.join(' ; ') || 'none') + ' || residual=' + uncreditedLive.length + ', of which citing nothing resolvable=' + uncreditedLive.filter((u) => u.includes('LEDGER HOLE')).length + ', sum check ' + (credited.size + inert.length + uncreditedLive.length) + '=' + graded,
  );
  for (const [site, hits] of [...credited.entries()].sort()) {
    console.log('  credit ' + site + ' x' + hits.length + (hits.length <= 6 ? ': ' + hits.join(', ') : ''));
  }
  // Floors, so no green can come from an empty walk or a shrunk population.
  expect(index.size).toBeGreaterThan(100);
  expect(names.length).toBeGreaterThan(100);
  // MAGNITUDE floor, not an existence floor. An existence floor (`> 50`) let a ledger whose
  // arrays were emptied one entry at a time stay green while grading almost nothing, and the
  // arm's own verdict is `inert` toEqual `[]` — an empty against an empty passes on NOTHING,
  // so the failure this arm exists to catch would have read as a clean tree. Headroom is named
  // from the measured value, not invented: `graded` read **108** on 2026-09-15 at tip
  // `766fed704` (`cd ui && npx vitest run src/__tests__/screenExtraction.test.ts` prints it),
  // so 100 is ~7% of slack for a struck inert prefix (this box's own kind of edit struck 0) and
  // fires long before the arm loses the power to disagree with anything.
  expect(graded, 'inert-prefix arm graded only ' + graded + ' dynamicClassPrefixes values against a baseline of 108 (measured 2026-09-15 at 766fed704; floor is 100 with that headroom named in this message) — the population shrank, so a green here would be a toEqual of an empty against an empty grading nothing. Re-take the baseline with the same scoped run and change this number ON PURPOSE.').toBeGreaterThanOrEqual(100);
  // Missing data first, bad data second: a ledger hole is not an allowance, and an entry that
  // cites no sheet must never be allowed to speak for the tree.
  expect(noSheets, noSheets.length + ' dynamicClassPrefixes entr(ies) read 0 class names from their own citation, so their prefixes were NOT graded on the rule side at all (fix the citation, do not strike the prefixes): ' + noSheets.join(' | ')).toEqual([]);
  expect(inert, 'inert dynamicClassPrefixes allowances (each mutes a family nothing can reach; a ledger hole is reported separately above, never here): ' + inert.join(' | ')).toEqual([]);
  // The arithmetic the two prints advertise has to close, or the prints are approximately
  // right and one graded value vanished through a branch nobody named.
  expect(
    credited.size + inert.length + uncreditedLive.length,
    'prefix arm arithmetic does not close: ' + credited.size + ' credited + ' + inert.length + ' inert + ' + uncreditedLive.length + ' site-only = ' + (credited.size + inert.length + uncreditedLive.length) + ' against ' + graded + ' graded — a graded value sits in none of the three lists (or one entry declares the same prefix twice, which the credit Map keys away), so the print is not auditable.',
  ).toBe(graded);
});

// ── Citation resolution for the prefix arm ───────────────────────
//
// allSheetIndex() strips a leading `features/` from every key it writes (:1878), so
// `theme/components.css` IS a key and `../theme/components.css` — the
// form this ledger's own parentCss contract at :123 permits — can NEVER be one. The citation
// case resolves that form by hand (:1653, :2050); the prefix arm compares cited paths against
// index keys, so for such an entry the shared sheet is silently absent from ownClasses. A
// wholly-empty set was caught by noSheets; one real sheet plus one unresolvable cite was not,
// and a credit lost that way leaves no trace in any print. This is the check that names it.
it('every sheet a ledger entry cites is an allSheetIndex key the prefix arm can read', () => {
  const index = allSheetIndex();
  const unresolvable: string[] = [];
  let cited = 0;
  for (const entry of SCREENS) {
    for (const p of [...entry.css, ...(entry.parentCss ?? [])]) {
      cited += 1;
      if (index.has(p)) continue;
      const stripped = p.replace(/^(\.\.\/)+/, ''); // ../ is what parentCss may legitimately carry; the key never does
      unresolvable.push(
        entry.name + ': cites ' + p + ' — not a key among the ' + index.size + ' indexed sheets' + (index.has(stripped) ? ' (the same sheet IS indexed as ' + stripped + ', so nothing about the family is missing: only the lookup misses)' : ' (no sheet of that name is indexed at all)') + '; the prefix arm therefore graded this entry WITHOUT that shared sheet in ownClasses. Rewrite the string to the bare key form is NOT the fix — the citation case at :1653/:2050 joins cites onto FEATURES_DIR and special-cases only the ../theme/ grammar, so the bare key throws ENOENT there. Make the arm resolve a cite the way those two do (or index it under both), and do not strike the prefix.'
      );
    }
  }
  console.log(
    'cited-key arm: ' + SCREENS.length + ' entries, ' + cited + ' cited sheet path(s), ' + unresolvable.length + ' that never match an index key (over ' + indexFileCount(index) + ' sheet files / ' + index.size + ' keys)',
  );
  for (const u of unresolvable) console.log('  uncited ' + u);
  expect(unresolvable, unresolvable.length + ' ledger citation(s) cannot be graded by the prefix arm because the path is not an allSheetIndex key: ' + unresolvable.join(' | ')).toEqual([]);
});

// ── Anti-drift for the two spellings ─────────────────────────────
//
// The citation finding above was closed by making the INDEX resolvable from both spellings,
// not by rewriting the ledger — the data is a cite grammar two other cases depend on, and
// probeB showed the bare form dies on ENOENT in the extractor case. A fix that lives in one
// function is a fix one refactor can undo: dropping the alias line takes the citation case
// back to green-with-4-ungradeable-entries and moves nothing else. So this case derives the
// shared-sheet population from DISK, independently of allSheetIndex, and requires every one of
// them to be present under BOTH keys carrying the SAME class names, plus the same distinct-name
// population whichever spelling a reader walks. 32 shared sheets is the measured count at
// 2026-09-15 (`find src -name '*.css' | grep -vc '^src/features/'` from ui/), so the floor is
// 20 with headroom named from that.
it('every shared sheet is indexed under both its bare key and its parent-relative key', () => {
  const index = allSheetIndex();
  const root = path.resolve(process.cwd(), 'src');
  const shared: string[] = [];
  const collect = (dir: string) => {
    for (const ent of fs.readdirSync(dir, { withFileTypes: true })) {
      const full = path.join(dir, ent.name);
      if (ent.isDirectory()) {
        if (ent.name === '__tests__' || ent.name === 'node_modules') continue;
        collect(full);
      } else if (ent.name.endsWith('.css')) {
        const rel = path.relative(root, full).replace(/\\/g, '/');
        if (!rel.startsWith('features/')) shared.push(rel);
      }
    }
  };
  collect(root);
  const missing: string[] = [];
  const drifted: string[] = [];
  const bareNames = new Set<string>();
  const parentNames = new Set<string>();
  for (const rel of shared) {
    const bare = index.get(rel);
    const parent = index.get('../' + rel);
    if (!bare || !parent) {
      missing.push(rel + ' (bare key ' + (bare ? 'present x' + bare.size : 'ABSENT') + ', parent key ' + (parent ? 'present x' + parent.size : 'ABSENT') + ')');
      continue;
    }
    for (const n of bare) bareNames.add(n);
    for (const n of parent) parentNames.add(n);
    if (bare !== parent) {
      const x = [...bare].sort().join(',');
      const y = [...parent].sort().join(',');
      if (x !== y) drifted.push(rel + ' (' + bare.size + ' names via bare key vs ' + parent.size + ' via parent key)');
    }
  }
  console.log(
    'dual-spelling arm: ' + shared.length + ' sheet(s) outside src/features indexed under both spellings, ' + missing.length + ' missing one, ' + drifted.length + ' whose two keys disagree; population ' + bareNames.size + ' distinct class names via bare keys = ' + parentNames.size + ' via parent keys',
  );
  expect(shared.length, 'only ' + shared.length + ' shared sheets found on disk — the walk that defines this population changed, so a two-spelling index cannot be graded against it (baseline 32, floor 20)').toBeGreaterThanOrEqual(20);
  expect(missing, missing.length + ' shared sheet(s) indexed under only ONE spelling, so a cite written the other way resolves to nothing: ' + missing.join(' | ')).toEqual([]);
  expect(drifted, drifted.length + ' shared sheet(s) whose bare and parent keys carry DIFFERENT class names: ' + drifted.join(' | ')).toEqual([]);
  expect(parentNames.size, 'the same sheets read through the two spellings gave different distinct-name populations (bare ' + bareNames.size + ' vs parent ' + parentNames.size + ')').toBe(bareNames.size);
});

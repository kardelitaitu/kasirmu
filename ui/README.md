<!- - Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor, the count that rots) · Re-audit of the 2026-10-11 pass, whose evidence is kept verbatim after the FIXED block below. · MINOR: the `.test.*` corpus under ui/src has moved from the 672/749 pair this page carried to **821** (`find ui/src -name '*.test.*' | wc -l`, 396 `.ts` + 425 `.tsx`, re-measured 2026-10-19). Discriminated against the trap the page itself documents: at the 2026-10-11 commit (`2eb6cc697`) `git ls-tree -r --name-only <sha> -- ui/src` filtered on `.test.` returns **714**, so the 672 the page printed was already a globstar-off undercount of a 714-file tree, and 821 is 107 new files in eight days, not a definition change. The three live count sites (the Scripts block, the Structure tree's `__tests__/` line, and Testing) now read 821 with the `find` form; the old numbers survive only as dated history inside the Testing paragraph, which is where this page deliberately keeps them. · SAME LINE, SECOND DEFECT: the tree's `__tests__/` note said "616 entries … including one .json fixture". Today `ui/src/__tests__/` holds **813** files and every one is `.test.ts`/`.test.tsx` — there is no `.json` fixture in it — so that clause was dropped rather than carried forward. · VERIFIED AND LEFT ALONE at HEAD: every `npm run` script the page lists exists in `ui/package.json` with the body the page gives (`dev` = vite, `check:all` = node ../scripts/checks/check-ui.mjs, `typecheck` = tsc --noEmit, `lint` = eslint ., `test` = vitest run, `build` = tsc -b && vite build, `e2e`/`e2e:headed`/`e2e:api`/`e2e:ui` = node ../scripts/run-e2e.mjs); `allowScripts` in package.json holds exactly the two entries the page names (`esbuild@0.25.12`, `msw@2.15.0`); `ui/src/api/` still 56 `.ts`; `shared-ui/locales/` still 54 `.ftl`; `ui/src/frontend/` and `ui/src/locales/` both still absent; `dev:mobile` and `build:mobile` exist and the two `devUrl` ports (1420 desktop, 1422 mobile) match both tauri.conf.json files; `test:a11y` exists and appears in no live workflow; `scripts/verify/verify-no-hardcoded-money-format.py`'s `ROOTS` still excludes `ui`. · NOT re-measured: the runtime observations ("~6700 tests, ~14s"), the Note 2 / Note 3 dated counts at `71596fb7b`, and the a11y rule mix at 2026-09-16 — each declares itself a dated observation in its own text. · Prior evidence, verbatim: resh full audit; the prior stamp is 2026-08-29/09-09-26 and its evidence is merged at the bottom. · FINDING 1 (test count, and the reason it kept drifting): the page said 607 `.test.*` files under `ui/src`. Re-derived 2026-10-11: `ls ui/src/**/*.test.* | wc -l` → **672** with bash globstar OFF and **749** with it ON, and `find ui/src -name '*.test.*' | wc -l` → **749**. So the page's own printed command is globstar-dependent and UNDER-reports by 77 files when run the way a non-interactive shell runs it — `**` collapses to a single `*` and every nested `features/<x>/<Screen>.test.tsx` is skipped. That is the real finding: not "the number moved", but "the command printed beside the number cannot be trusted at face value". Repaired to 672 in the two inline script/structure lines (the reading a reader gets from the printed command) and to 749-as-truth in the Testing section, with the globstar trap written out so the next auditor does not re-derive a third number. The old 607 is consistent with a globstar-off count of the 2026-09-23 tree, so the growth is partly measurement, not entirely new files. · FINDING 2: `ui/src/api/*.ts` is 56, not the 53 the structure block carried (the 2026-09-23 reading). Repaired, and the running tally in that block now records four readings of one directory (40 → 51 → 53 → 56) across three documents rather than pretending the last correction settled it. · VERIFIED STILL TRUE, and left alone: both ghost-directory claims — `ls ui/src/frontend` and `ls ui/src/locales` each return "No such file or directory", so the moves to `ui/src/theme/` and `shared-ui/locales/` hold; `ls shared-ui/locales/*.ftl | wc -l` → 54 (page says 54, correct); `ui/src/registries/` holds page/menu/widget registries and `icon.tsx`; `ui/src/test-utils.tsx` is a file and `ui/src/__tests__/**/*` → 616 entries including the one `.json` fixture; every npm script the page names exists in `ui/package.json` and `test:a11y` is still `vitest run --reporter=verbose src/__tests__/a11y/`; the two-shell port pair (1420 desktop / 1422 mobile) matches both `tauri.conf.json` `devUrl` values. · NOT re-measured: the three Notes (they quote their own dated commands and pinned SHAs deliberately, and re-running them was not this pass's scope), and the "~6700 tests / ~14s" runtime figures, which the page already labels a dated observation of one run. · The 2026-08-29 stamp and its 2026-09-09 re-audit extension are retained as original evidence below. -->
<!-- Audit stamp: 2026-08-29 · docs-auditor · status: ACCURATE (counts refreshed) · F1: test counts 228 files/3476 tests -> 400 files/~6700 tests · F2: api/ 34 -> 40 .ts files · F3: locales 48 -> 50 .ftl files (en + id variants) · verified accurate: shared-ui/locales per-feature bundles; ui/src/theme/ (reset.css/tokens.css/components.css/responsive.css); Vite ^6.0.0 in ui/package.json; React 18 + @fluent/react + @tauri-apps/api 2 + Vitest + eslint-plugin-jsx-a11y; api/pos.ts sole invoke() (AGENTS.md rule); formatMoney in types/domain.ts; no hardcoded colors rule  RE-AUDITED 2026-09-09 by DSH (docs-auditor): the file-count claim was stale. `npm run test` was described twice as 400 files / ~6700 tests; re-counted as 532 test/spec files under ui/src (dedup glob; vitest at ui/vite.config.ts:107 excludes only e2e/** and sets no narrower include, so the file layout IS the test universe and the comparison is apples-to-apples). The ~6700 tests / ~14s figures were NOT touched - they are a runtime measurement nothing here re-derives, so they are relabelled a dated observation of one run rather than deleted. Added what the page never said: two shells, dev:mobile/build:mobile on 1422 (ui/vite.mobile.config.ts) vs desktop 1420, both confirmed against devUrl in the two tauri.conf.json files. All ten npm scripts the page names exist and do what its one-liners say (build = tsc -b && vite build, check:all = scripts/checks/check-ui.mjs, e2e = scripts/run-e2e.mjs, typecheck = tsc --noEmit). Stamp extended, not stacked. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded body kept verbatim:
Audit stamp: 2026-08-29 · docs-auditor · status: ACCURATE (counts refreshed) · F1: test counts 228 files/3476 tests -> 400 files/~6700 tests · F2: api/ 34 -> 40 .ts files · F3: locales 48 -> 50 .ftl files (en + id variants) · verified accurate: shared-ui/locales per-feature bundles; ui/src/theme/ (reset.css/tokens.css/components.css/responsive.css); Vite ^6.0.0 in ui/package.json; React 18 + @fluent/react + @tauri-apps/api 2 + Vitest + eslint-plugin-jsx-a11y; api/pos.ts sole invoke() (AGENTS.md rule); formatMoney in types/domain.ts; no hardcoded colors rule  RE-AUDITED 2026-09-09 by DSH (docs-auditor): the file-count claim was stale. `npm run test` was described twice as 400 files / ~6700 tests; re-counted as 532 test/spec files under ui/src (dedup glob; vitest at ui/vite.config.ts:107 excludes only e2e/** and sets no narrower include, so the file layout IS the test universe and the comparison is apples-to-apples). The ~6700 tests / ~14s figures were NOT touched - they are a runtime measurement nothing here re-derives, so they are relabelled a dated observation of one run rather than deleted. Added what the page never said: two shells, dev:mobile/build:mobile on 1422 (ui/vite.mobile.config.ts) vs desktop 1420, both confirmed against devUrl in the two tauri.conf.json files. All ten npm scripts the page names exist and do what its one-liners say (build = tsc -b && vite build, check:all = scripts/checks/check-ui.mjs, e2e = scripts/run-e2e.mjs, typecheck = tsc --noEmit). Stamp extended, not stacked.
-->


# `ui/` — kasir.mu Frontend

React 19 + TypeScript + Vite 8 + Tauri v2 webview.

## Stack

- **React 19** + react-dom
- **Vite 6** (dev server + bundler)
- **TypeScript 5** (strict: `exactOptionalPropertyTypes`, `noUncheckedIndexedAccess`)
- **@fluent/react** (i18n via `.ftl` files)
- **@tauri-apps/api 2** (IPC bridge)
- **Vitest** + **@testing-library/react** (tests)
- **ESLint** + `eslint-plugin-jsx-a11y` (its recommended rules are wired and `npm run lint`
  runs in CI, which is enforcement for 31 lint rules — not for "accessibility"; see Note 1 under Conventions)

## Scripts

```bash
npm install            # one-time
npm run dev            # vite dev server on http://localhost:1420
npm run check:all      # chained validation: lint → typecheck → test → i18n → E2E*
npm run typecheck      # tsc -b (builds the referenced tsconfig.node project first)
npm run lint           # eslint .
npm run test           # vitest run (1020 .test.* files under ui/src — re-measured 2026-12-28 with
                       #   `find ui/src -name '*.test.*'`; the 672/749 pair below was a 2026-10-11 reading — see Testing)
npm run build          # tsc -b && vite build
npm run e2e            # Full E2E suite: Docker → Vite → Playwright → cleanup
npm run e2e:headed     # E2E with browser visible
npm run e2e:api        # API integration tests only
npm run e2e:ui         # All UI E2E tests (excl. API)

# * E2E requires Docker; check:all skips it gracefully if Docker is unavailable
#   See e2e/README.md for full E2E documentation
```

## Install script approvals

The UI pins install-script approvals in `package.json` (`allowScripts`) so that `npm ci` does not prompt for every package with a postinstall script. This requires **npm 11+**; upgrade if `npm approve-scripts` is not recognised. When you add or update a dependency that has a postinstall script (for example, a new native-binary package), you must explicitly approve it before `npm ci` will run its install script locally:

```bash
# Approve the package for the currently installed version (recommended)
npm approve-scripts <package>

# Approve without version pinning (allows updates, less secure)
npm approve-scripts --no-allow-scripts-pin <package>
```

Only approve packages you trust and understand. The approval is written to `package.json` (`allowScripts`) and must be committed with the dependency change. The authoritative list is always in [`package.json`](./package.json); the examples below may become stale:

- (none currently — Vite 8/Rolldown dropped esbuild and msw 3 ships no
  install script, so `allowScripts` is empty; `npm approve-scripts
  --allow-scripts-pending` reports nothing pending)

CI skips postinstall scripts entirely via `npm ci --ignore-scripts`, so these local approvals only affect development environments.

`npm run dev` is what `cargo tauri dev` (from `apps/desktop-tauri/`) launches.

> The tablet shell has its own pair: `npm run dev:mobile` serves **1422** and
> `npm run build:mobile` builds it (`ui/vite.mobile.config.ts`); desktop stays on 1420.
> Both match the `devUrl` keys in `apps/desktop-tauri/tauri.conf.json:8` and
> `apps/mobile-tauri/tauri.conf.json:8`. This page named only the desktop half until
> 09-09-26, which is how a two-surface repo reads as a one-surface repo to whoever
> follows it.

## Structure

```
ui/src/
├── api/
│   └── (56 .ts files)   # Typed invoke() wrappers — no invoke() in components
│                        #   re-derive: `ls ui/src/api/*.ts | wc -l` (measured 2026-10-11; this
│                        #   block said 40 on 2026-08-29, 51 in README.md and 53 on 2026-09-23 —
│                        #   four readings of one directory across three documents. That is the
│                        #   drift this file warns about, demonstrated on itself.)
├── components/
│   ├── AppLayout.tsx    # Sidebar navigation, route definitions, feature gates
│   ├── Badge.tsx        # status/role badges
│   ├── Button.tsx
│   ├── Card.tsx
│   ├── RoleBadge.tsx
│   ├── ThemeProvider.tsx
│   ├── ThemeToggle.tsx
│   ├── Toast.tsx        # + ToastProvider + useToast hook
│   ├── UpdateBanner.tsx
│   └── ...              # EmptyState, ErrorState, Skeleton, Spinner
├── contexts/
│   └── AuthContext.tsx   # Staff login session state
├── features/
│   ├── audit/           # AuditLogScreen (paginated, searchable)
│   ├── auth/            # StaffLoginScreen
│   ├── categories/      # CategoryManagementScreen
│   ├── currency/        # ExchangeRateScreen (CRUD)
│   ├── customers/       # CustomerManagementScreen (WIP)
│   ├── design/          # DesignSystem showcase
│   ├── inventory/       # InventoryAdjustmentScreen
│   ├── products/        # ProductLookupScreen, ProductManagementScreen
│   ├── sales/           # PosScreen, SalesHistoryScreen, SalesDashboardScreen,
│   │                    # VoidOrdersScreen, EodReportScreen, PaymentModal
│   ├── settings/        # SettingsPage, FeatureToggleScreen, DataManagementScreen
│   ├── staff/           # StaffManagementScreen
│   ├── setup/           # SetupWizard
│   └── tax/             # TaxConfigurationScreen
├── hooks/
│   └── useFeatures.ts   # Feature flag hook for route gating
├── theme/               # ← was frontend/themes/. `ui/src/frontend/` NO LONGER EXISTS
│   ├── reset.css        #   (verify: `ls ui/src/frontend` → No such file or directory).
│   ├── tokens.css       #   This block described the ghost directory until 2026-09-23.
│   ├── components.css   #   CSS custom properties (colors, spacing, typography)
│   └── responsive.css
├── registries/          # page / menu / widget registry + icon.tsx
├── test-utils.tsx       # a FILE, not a directory — see the note below this block
│                        #   (`ls ui/src/test-utils*` → ui/src/test-utils.tsx only)
├── types/
│   └── domain.ts        # Money, CartId, Sku, LineId, Product, formatMoney
├── __tests__/           # Per-screen test files (1020 .test.* files under ui/src —
├── App.tsx              #   re-measured 2026-12-28 with `find`; 997 entries under this
├── main.tsx             #   directory: 977 test files + 20 helpers/fixtures (incl. 1 .json);
└── main.mobile.tsx      # Entry for the tablet shell (index.mobile.html)
```

> **The locale bundles are NOT in this directory any more.** They moved to
> `shared-ui/locales/` (P9a of the folder restructure) — the `.ftl` corpus serves any UI
> toolkit, so it does not belong to this one. Re-derive:
> `ls shared-ui/locales/*.ftl | wc -l` → 54 (measured 2026-09-23);
> `ls ui/src/locales` → No such file or directory. The prose below this block was
> updated in the same pass; if you find a remaining `src/locales/` reference, it is stale.

## IPC Rules

- **No `invoke()` in components** — every Tauri command has a typed wrapper in `ui/src/api/` (per-domain files)
- Components call per-domain api functions (e.g. `sales.ts`, `products.ts`); the api layer owns the `invoke()` calls
- All args/results are statically typed via exported interfaces

## i18n

- User-visible strings live in per-feature Fluent bundles under **`shared-ui/locales/`** (e.g.
  `shared.ftl`, `sales.ftl`, `sales.id.ftl`) — 54 `.ftl` files, `ls shared-ui/locales/*.ftl | wc -l`.
  They were moved out of `ui/src/locales/` (P9a) because the corpus serves any UI toolkit; the <!-- dead-ref: ok: names the former location; the corpus now lives at shared-ui/locales/ -->
  directory no longer exists (`ls ui/src/locales` → No such file or directory).
- Bundles are loaded and merged by the loader under `ui/src/i18n/` — this line said
  `src/locales/index.ts` until 2026-09-23, naming a file in a directory that no longer exists.
- Referenced via `<Localized id="...">` from `@fluent/react`
- A Fluent key that resolves in neither the `en .ftl` nor the `id .ftl` bundle IS a build failure: pre-commit step 2 (bundle parity, eight checked surfaces) and CI's `i18n` job (`bash scripts/dev/lint-i18n.sh`, leg 3 → `python3 scripts/verify/verify-bundle-parity.py --full-census`) both fail closed on it.
- Hardcoded English where a localization call belongs is NOT — it is forbidden (`.agents/AGENTS.md` → *Tauri & UI Standards* → **Localization**) but policed by code review only, because every extraction pattern in `verify-bundle-parity.py` is keyed off a localization *call site* and no gate scans visible text. The form that escapes them all today is `addToast({ message: '<English>' })`; re-count it with `grep -rn "addToast({ message: '" ui/src --include=*.tsx --include=*.ts | wc -l` (13 at `2c03ae152`, 2026-09-16 — trust the command, not the number).
- Locale negotiation order: stored per-user choice (`localStorage` key `kasirmu-locale`; legacy `oz-pos-locale` migrated verbatim only when no `kasirmu-locale` value exists) → org/entity default (pushed in at runtime, never persisted) → browser language → built-in `id`. Every input is narrowed by BCP-47 primary subtag (trimmed, lowercased, exact `en`/`id` match), so a stored full tag such as `en-US` counts as an explicit choice and beats the org default; an unsupported stored value counts as no choice.
- Add a new locale: create the matching `.<code>.ftl` files for each bundle, then register the locale in `src/i18n/` and `src/main.tsx`

## Testing

- **Vitest** + `@testing-library/react`
- Each feature screen has a `__tests__/<Screen>.test.tsx` file
- IPC is mocked via `vi.hoisted()` → `vi.mock('@tauri-apps/api/core')`
- jsdom suites run against an in-memory `localStorage`/`sessionStorage`
  installed by `src/test-setup.ts`, so storage-failure injection
  (`vi.spyOn(localStorage, …)`) is spyable on every Node/jsdom pairing;
  node-environment files only get the fallback when storage is missing or
  methodless.
- Fluent strings are provided inline via `FluentBundle` + `FluentResource`
- Run: `npm run test` (**1020** `.test.*` files under `ui/src` — re-measured 2026-12-28 with
  `find ui/src -name '*.test.*' | wc -l`; the tree held 714 at the 2026-10-11 commit, when the
  page's globstar-off `ls` reported 672 and its globstar-on run 749). The count depends on whether
  the shell expands `**`, which is why this figure has been wrong in both directions: the command
  the page used to print was `ls ui/src/**/*.test.* | wc -l`, and with bash `globstar` **off** (the
  default in a non-interactive bash) `**` behaves as a single `*`, so
  `ui/src/features/sales/PaymentModal.test.tsx` is missed and it under-reports. The 2026-09-23
  reading of 607 was a globstar-off count of a smaller tree, not a different definition — do not
  read any of these rises as a new-file count without re-deriving with `find`. There are 0 `.spec.*` files, so the two-glob form this line
  used to carry counted the same set twice. Vitest excludes only `e2e/**`, so the file layout IS
  the test universe. The earlier "~6700 tests, ~14s" figures are a runtime measurement of one run
  rather than a file count — kept as a dated observation, because nothing in this repo re-derives
  them and a number nobody can reproduce is a claim, not a measurement.

## Conventions

| Rule | Enforcement |
|------|-------------|
| No `any` or `// @ts-ignore` without `// FIXME` | TypeScript strict mode |
| ARIA labels on all interactive elements | Partly ESLint jsx-a11y — the rule that would demand a label on every interactive control is switched **off**; rest is code review (Note 1) |
| No hardcoded colors/sizes | CSS custom property tokens only |
| Presentational components, hooks own behavior | Code review |
| Every screen has a test file | Code review — **no runner computes this** (Note 2) |
| Money displayed via `formatMoney()` | Code review — the money-format gate does not scan `ui/` (Note 3); the import is from `types/domain.ts` |
| Unparseable timestamps shown raw, never `Invalid Date` | Code review + screen test (`TerminalStatusPanel` prints raw `lastSeenAt` and counts the terminal offline; same rule on the terminal management table) |

### Note 1 — what a build refuses about a11y, and what a human has to notice

The plugin **is** wired and lint **is** in CI, so the old one-liner was not fiction — it was one
suite short. Refused by a build: the 31 rules `jsx-a11y` ships at `error` in its recommended set
(`grep -n 'jsxA11yPlugin' ui/eslint.config.js` shows the wiring at `rules: jsxA11yPlugin.configs.recommended.rules`;
re-read the mix with `cd ui && node -e "const r=require('eslint-plugin-jsx-a11y').configs.recommended.rules;const c={};for(const k in r){const s=Array.isArray(r[k])?r[k][0]:r[k];c[s]=(c[s]||0)+1}console.log(JSON.stringify(c))"`
→ `{"error":31,"off":3}`, 2026-09-16), because `npm run lint` is a step of dev-ci.yml's
`UI Tests (Vitest)` job. Left to a reader: (a) **an ARIA label on every interactive element** — the rule
that would require exactly that, `jsx-a11y/control-has-associated-label`, is `off` in the set this repo
wires, as is `label-has-for` (`cd ui && node -e "const r=require('eslint-plugin-jsx-a11y').configs.recommended.rules;for(const k of Object.keys(r))if(/label/.test(k))console.log(k,'=',Array.isArray(r[k])?r[k][0]:r[k])"`);
what `error` does cover is `label-has-associated-control`, `alt-text`, `aria-role`,
`interactive-supports-focus` and friends. (b) `npm run lint` is `eslint .` with no
`--max-warnings 0`, so warn-severity findings exit 0 — dev-ci.yml says as much in its own comment
above the `Exhaustive-deps ratchet` step, which exists only because lint cannot fail on warnings.
(c) The behavioural suite is not run anywhere a build can see: `npm run test:a11y`
(`ui/package.json`, 11 files under `ui/src/__tests__/a11y/` — `ls ui/src/__tests__/a11y | wc -l`)
appears in **no live workflow** — `grep -rn 'test:a11y' .github/workflows/` names only the inert
`ci.yml.bak` — and locally the leg named `ui a11y (advisory)` in `scripts/check.sh`
(re-find it with `grep -n 'ui a11y' scripts/check.sh`) prints
`WARN (a11y regressions exist — non-blocking, and NOT checked in CI)` rather than failing the matrix;
`scripts/gates.json` records it as `a11y-advisory`, status `advisory`. A green CI is therefore not
evidence the a11y suite ran.

### Note 2 — "every screen has a test file" is a review rule; nothing computes it

No runner maps screens to test files. The near-miss candidate, `scripts/verify/verify-test-shadow-copies.py`,
grades something adjacent: a test file that redeclares a production function and asserts against its
private copy. Run `python3 scripts/verify/verify-test-shadow-copies.py --self-test` — it prints its cases,
including `empty corpus reports examined=0 (visible, not silently clean)`, and exits 0 — and none of
them compares a screen list to a test list. `scripts/check.sh`'s front-end legs (step `"ui test"`,
`grep -n '"ui test"' scripts/check.sh`) just run `npm run test`. So the audit is a human one, and the
command a human should run is this — screen components under `ui/src/features` with no test file named
for them:

```bash
comm -23 <(find ui/src/features -name '*Screen.tsx' -not -path '*/__tests__/*' -exec basename {} .tsx \; | tr 'A-Z' 'a-z' | sort -u) \
         <(find ui/src -name '*.test.tsx' -exec basename {} .test.tsx \; | tr 'A-Z' 'a-z' | sort -u) | wc -l
```

Dated observation, not a fact about the repo: 10 at `71596fb7b` (2026-09-16), of which 2 are the
name-match false-positive kind (`ExchangeRatesScreen` → `__tests__/ExchangeRateScreen.test.tsx`,
`GeneralScreen` → `__tests__/GeneralSection.test.tsx`), so 8 screens have no test named for them.
Trust the command, not the number. This row said "`__tests__/` audit" as if a tool performed it; it
does not, and "most screens have tests" would be the same error in a nicer dress.

### Note 3 — the money-format gate cannot see this directory

`scripts/verify/verify-no-hardcoded-money-format.py` is a real, CI-enforced gate: a step of
`scripts/check.sh` (step name `no-hardcoded-money-format`, `grep -n 'no-hardcoded-money-format' scripts/check.sh`),
a dev-ci.yml step, and a pre-push task named `verify-no-hardcoded-money`. It grades **Rust** — its own
docstring opens "Verify no hardcoded exp-2 money formatting appears in production Rust code" — and its
scan set is the constant `ROOTS`: `grep -n '^ROOTS' scripts/verify/verify-no-hardcoded-money-format.py` →
`ROOTS = ["crates", "apps", "platform", "modules", "foundation"]`. **No `ui`.** So crediting
`formatMoney()` with enforcement on a UI page was claiming coverage from a tool whose scan set excludes
this tree entirely, and the row named no runner at all. What is true: it is a review rule, and the grep
a reviewer can run — currency rendered by hand-rolled exponent division instead of `formatMoney`:

```bash
grep -rn --include=*.tsx --include=*.ts -E "/ 10 \*\* .{0,40}\.toFixed\(" ui/src | grep -v '/__tests__/'
```

5 lines in 4 files at `71596fb7b` (2026-09-16) — e.g. `ui/src/features/purchasing/PurchaseOrdersScreen.tsx`
and `ui/src/components/QrisQrDisplay.tsx` — against `formatMoney(` appearing 135 times over the same tree
(`grep -rn --include=*.tsx --include=*.ts 'formatMoney(' ui/src | wc -l`), so the convention holds in
the main and those few are the review surface. That `ui/` sits outside the money-format gate's scan set
is a **known gap**, stated here on purpose and not an oversight of this edit: closing it means widening
`ROOTS` and teaching the two Rust patterns above their `tsx` equivalents, which is a scripts change, not
a documentation one.

> last audited 19-10-26 by docs-auditor

# Documentation Full Audit — 2026-12-08

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR · Branch 0.0.42. Scope: 34 LIVE docs across the root, docs/architecture, docs/guides/{developer,platform,product}, docs/operations and docs/security. Method: SIX parallel audit subagents (root, architecture/security, developer guides, gates/CI, platform/user guides, deployment) proposed findings; EVERY finding was re-derived against the tree by the lead before any edit (no finding was repaired from a subagent's word alone); repairs landed in two commits — `05833cfe4` (30 files) and `d3b84670c` (4 files + this record) — and the eleven docs gates then ran green. Corrected 2026-12-08 during the same pass: this stamp first said "four" subagents and "twelve" gates; there were six and there are eleven. Batch 3, same date: the website marketing guides (7 files, commits `20b9df706`, `cee5689a7`, `b8cdc0270`, `cd7cfa7db`), `crates/kasirmu-lan/src/lib.rs` (`53055f6aa`) and `docs/operations/ipc-failure-diagnostics.md` — see the Batch 3 section below. Batch 4, same date: three operations docs (`dd08f419c`, `d660b3c87`, `0b793b11d`); Batch 5: the freeze declaration (`4a3ec3f49`); Batch 6: the research-page stamp, `DSH.md` and the drift report (`28eefba34`, `600668bc1`). Batch 7: the five marketing guides Batch 3 had cleared — three of the five carried real defects, so that clearance is withdrawn in the section below — plus the QRIS pair's Indonesian twin (`5db309ea6`, `1ed22c63a`, `33e6c8c17`, `b7cf44845`, `e46aaab17`). Batch 8: the four price-bearing guides — two arithmetic defects that do not sum, the Free tier's 200-product cap, the audit log's Premium gate, and a platform claim the repo's own installation page contradicts (`fe96f919c`). Batch 9: the two `docs/operations/` files that carried a footer but no stamp — a cleared-checker table whose counts had drifted, and a timing page that argued its own conclusion twice and never said which machine it measured (`6188d0ac4`). Batch 10: the six unstamped `docs/decisions/` records and the two directory indexes — a wrong-crate citation in ADR-68, an ADR-67 ratchet that had moved five times since it was argued, and a decisions index whose ADR ceiling rotted within fourteen hours of being corrected (`53cadc176`, `e95c55ae2`, `9c22353cb`, `8101de903`, `55f887a52`, `5fe1e26da`, `284c8dad1`, `e626e5784`, `413041dd5`). Batch 11: the open-findings register — its own GI census re-run rather than re-argued (a gate joined, two tablet divergences retired, two scoped orphans paid off) and a third instance of the note-that-counts-a-file-other-lanes-append-to, this time in `scripts/gates.json`'s `shell-registration` note (`810ec1b21`). Batch 12: the customer docs re-read after two months — a missing `READ_KEY_MAP` route that the CI drift guard structurally cannot catch, and two same-date stamps over one file that disagree about where its functions live, which is a stamp being inherited rather than measured (`5e01f27ea`, `c4f116636`, `f621aaff0`). Batch 13: three contract pages — a test-print button attributed to a card that has none, a role-authoring gate contradicted by the page's own matrix, and a merge rule the previous pass called ambiguous but which is wrong for stock (`5ad714919`, `ded8467ae`, `6a276a352`). Batch 14: four more stamped-ACCURATE pages — a sync entitlement never mentioned, a feature described as unreachable that is a menu item, three topology vocabulary errors plus a warehouse gate one word too generous, and a settings dispatch that covers three of six workspace types (`082685d6b`, `954b7747a`, `3f71e65d7`, `a1012fb31`). Batch 16: four reference pages whose key claims aged — 17 settings screens, `.kasirpkg`, the test print's real card, and the card tender that exists (`571d1225a`, `d3e5779a4`, `340f542b7`, `785a22e72`, `7a4ab83f4`). Batch 15: three install-path pages — an update control that exists only in the tablet shell, hardware bundled under an account it does not need, and a license-key example with half the groups the server mints (`681525b41`, `bc77a1e3d`, `898e65931`). Batch 17: the last two customer-doc pairs, which closed the corpus — a welcome page still promising cards "on the way", NFC readers with no driver, and a warehouse workspace on a tier that cannot open one, plus a styling guide whose every referenced check proved to be real (`8dc9b27ea`, `206753702`). Batch 18: the last five unstamped files — a Windows log path a 2026-12-08 repair had made wrong, a bug template naming the previous release, and three generated asset READMEs whose claim live in their generator, plus the one file that must stay unstamped (`9ac05752c`, `b4c2c5524`, `493cd0c0a`, `6e8cb4809`). Batch 19: the code-drift flags the earlier batches left scattered, consolidated into `docs/records/findings/audit-open-findings.md` with a proving command per item and three of the flags withdrawn as duplicates of each other. Batch 20: the licence server's deploy guide — Premium amounts the pricing page had already superseded, a bundle amount that would have charged a figure the site does not show, and an SMTP default from the pre-rebrand domain — plus the mobile packaging prerequisites, and a citation checker that had been ignoring every workflow and Gradle citation in the corpus (`7ae032b44`, `3197f3f57`, `5d14e9a59`, `4ebb9a3a1`). Batch 21: three "not wired yet" claims that had expired — the feature-grant wire field, the android JAVA_HOME, and the api-reference's own count identity — plus `python3.12` in every live command (`cda661ea0`, `5258c7448`, `4cbaa5225`). -->

## TL;DR

**94 claims in 30 live documents did not match the tree** in the first batch (commit
`05833cfe4`, 30 files, +135/−132), and the deployment/operations sweep added a second batch of
four documents whose citations had drifted furthest of all — the runbook alone carried 24 wrong
coordinates (commit `d3b84670c`). The dominant classes were stale counts, coordinates that had
drifted a few hundred lines, and guides describing behaviour that does not exist. Nothing in the
code was changed — the repair direction was doc → code throughout.

The single most important finding is methodological, and it is why this record exists:
**a `> last audited` footer is not evidence.** `docs/guides/platform/android-install-test.md`
carried an `08-12-26` footer claiming eleven line coordinates had been re-derived that same
day; five of them pointed at unrelated code. Every document repaired here was repaired
because a claim was re-measured, never because a stamp said it was fresh.

## Findings by class

| Class | Example measured | Was | Is |
|---|---|---|---|
| Stale count | workspace integration tests (`git grep -c` over `crates/kasirmu-api/**/*_tests.rs`) | 398 | **388** (21 files) |
| Stale count | CLI subcommands (`crates/kasirmu-cli/src/cli.rs:40`) | 16 | **17** (`ExportCsv` at `:54`) |
| Stale count | migrations (`ls crates/kasirmu-core/migrations/*.sql`) | 75 | **84** |
| Stale count | `ui/package.json` deps | 38 | **42** (19 + 23) |
| Stale count | pre-commit steps (`.githooks/pre-commit` `# ──` banners) | 7 | **8** |
| Stale count | `scripts/check.sh` steps / indented steps | 197 / 32 | **230 / 38** |
| Stale count | `scripts/check-*.py` / with self-test | 17 / 16 | **26 / 25** |
| Stale count | `release.yml` lines / `.bak` lines | 470 / "42 fewer" | **516 / 512** |
| Drifted coordinate | `OZ_API_PORT` read site | `config.rs:61` (the doc comment) | **`:216`** |
| Drifted coordinate | `check-replay-fork` self-test pair | `check.sh:561` | **`:808` / `:813`** |
| Drifted coordinate | `sweep_audit_retention` (mobile) | `:577` | **`:587`** |
| Drifted coordinate | `AppearanceSettings` zoom select | `:361-365` | **`:377-391`** |
| Drifted coordinate | `northflank-deploy` job | `dev-ci.yml:1671` | **`:1886`** |
| Behaviour that does not exist | iOS camera permission / `BarcodeDetector` / Apple Pay | documented as built | **0 hits** in `ui/src`, `apps/*-tauri/src`; Phase 6 rewritten as keyboard-wedge, Apple Pay rows → Split payment |
| Behaviour that does not exist | Fluent ids in the launch-test guides (`Contact administrator`, `Please enter a PIN`, `No items in cart`) | quoted as UI strings | **0 hits**; replaced with the real ids (`staff-login-attempts-remaining` at `shared-ui/locales/staff.ftl:151`, `:152`, `:178`, `pos-cart-empty` at `sales.ftl:17`) |
| Wrong env name | `INCIDENT_RESPONSE.md` security mailbox | `security@ozpos.my.id` | **`security@kasir.mu`** (the doc's own domain note forbids the old one) |
| Wrong flag story | clippy `--all-features` | claimed in CI | CI runs `--workspace --all-targets` (`dev-ci.yml#cargo-clippy`); `--all-features` exists only in `scripts/release.sh:62` |
| Wrong target name | Android app grep in install tests | `grep ozpos` | **`grep mu.kasir.mobile`** (`applicationId` at `apps/mobile-tauri/gen/android/app/build.gradle.kts:34`) |
| Wrong RBAC coordinate | builtin role constants | `rbac.rs:273` | **`:308-319`** (`:273` is `check_permissions_json`) |
| Wrong path policy cite | `.gitignore` scaffold block | `:167-169` | **`:199-205`** |

## Batch 2 — deployment and operations (commit `d3b84670c`)

Four documents, and the pattern is the one worth remembering: every wrong claim here was
written from a *plan* or an *intent*, never from the tooling that runs.

| Document | What was wrong | What the tree says |
|---|---|---|
| `docs/operations/runbook.md` | §8.5 said deploys were "**not automated today**" and named a post-deploy smoke probe | `.github/workflows/website.yml` is LIVE (`name: Website Deploy`, `on: push branches:[main]` at `:36-47`) with a fail-fast token check at `:90-131`; the `northflank-deploy` job (`dev-ci.yml:1886`) has exactly three steps — check credentials, trigger, wait — and **no** health curl |
| `docs/operations/runbook.md` | a `NORTHFLANK_SERVICE_URL` smoke step in the one-time setup | that variable has **zero** readers outside `.github/workflows/attic/deploy.yml.bak` |
| `docs/operations/runbook.md` | "all 15" RLS tables; policy array at `init.pg.sql:3912-3916` | **22** FORCE'd tables (`scripts/rls-cutover.sql:186-192`); the array is `:3921-3926` and 29 tables carry RLS |
| `docs/operations/runbook.md` | `KASIRMU_CLOUDFLARE_API_TOKEN` / `KASIRMU_NORTHFLANK_API_TOKEN` | bare `CLOUDFLARE_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID`, read at `scripts/wrangler-deploy.sh:52-53`, guard `:67-71`; the `KASIRMU_*` spellings have 0 hits |
| `docs/operations/runbook.md` | probe #1 `gh run list --workflow deploy.yml`; probe #3 expected 200 on `/docs-portal/intro.html` | the workflow is `"Website Deploy"`; the portal is deliberately not built (`website.yml:20-27`) so `kasir.mu/docs-portal/intro.html` is **404** and `/`, `/id/` are 200 |
| `docs/operations/docker-deployment.md` | `OZ_DB_PATH` default; `REDIS_URL` / `REDIS_CACHE_TTL` rows | default `var/kasir.db` (`config.rs:239`, compose pins `/data/kasir.db`); the Rust reads `OZ_REDIS_URL` (`config.rs:305` → `main.rs:348`), and `REDIS_CACHE_TTL` is not a variable at all — it is the settings key `redis.cache_ttl` (`platform/core/src/settings/keys.rs:153`) |
| `docs/operations/vps-migration.md` | redirect validation described as two-way; `Dockerfile.server:179` / `:212` | one direction only: `OZ_REDIRECT_ONLY=true requires OZ_SYNC_REDIRECT_URL to be set` (`config.rs:212-214`); the binary build is `:187`, the copy `:224` |
| `docs/operations/pilot-merchant-onboarding.md` | PB1 10 % described as unimplemented | the rate IS encoded — `("ID", StatutoryTaxCategory::Reduced) => Some(1000)` at `crates/kasirmu-core/src/regional.rs:659-660`; what is missing is a seeded `tax_rates` row |

Two of these are the same defect the file's own §4 correction records: **a plan is not a
reader.** `NORTHFLANK_SERVICE_URL` and the `KASIRMU_CLOUDFLARE_*` pair were named in migration
plans, and the docs copied the plan instead of grepping the reader.

## Batch 3 — the marketing guides and the LAN module doc

Scope: the twelve translated marketing guides under `website/src/content/guides/{en,id}/` (eleven
of twelve had never been audited) plus `crates/kasirmu-lan/src/lib.rs`. Two read-only subagents
proposed findings and the lead re-derived every one against the tree before any edit, as in
Batches 1–2.

| Document | What was wrong | What the tree says |
|---|---|---|
| `guides/en/pos-system-costs-small-shops.md`, `pos-software-comparison-2026.md`, `guides/id/biaya-aplikasi-kasir-toko.md`, `id/perbandingan-aplikasi-kasir-2026.md`, `pages/[locale]/perbandingan.astro` | Plus at $3.50/mo, $7/mo, ~$35/yr; Rp490.000/yr | **$4.99 / $9.99 / $49.99; Rp500.000** (`website/src/content/pricing/{en,id}.ts`; commit `30b51eff5`) |
| `guides/en/free-pos-app-without-limits.md` + ID twin | "an unlimited product catalog, and full reporting access" on the free plan | catalogue capped at **200** (`crates/kasirmu-core/src/subscription/tier.rs:147-151`; `enforce_product_quota` → `QuotaError::ProductLimit`, `crates/kasirmu-core/src/db/products_crud.rs:241-252`, `:409`); Free has no analytics (`tier.rs:258-272`) and 90 days of history (`:173-180`) |
| `guides/en/calculate-daily-business-profit.md` + ID twin | "Negative-Margin Safeguards: prevents staff from applying discounts below recorded wholesale cost" | no below-cost floor exists: `crates/kasirmu-bridge/src/pos/cart.rs:61-66` validates only `0..=100`, the `SALES_DISCOUNT` permission gates WHO may discount, `git grep -rniE 'below_cost|min_price|floor_price|max_discount|discount_limit' -- ui/src crates apps` returns nothing, and `crates/kasirmu-reporting/src/margin.rs:59-63` treats a negative margin as the normal outcome |
| `guides/en/pos-data-sync-power-outage.md` + ID twin | sale sync described as rows in an `outbox` table going `pending` → `synced`; "strict monotonic order" | the sale queue is **`offline_queue`** (`crates/kasirmu-core/migrations/20260813_init.sql:353-357`); `outbox` is the email/webhook outbox whose CHECK excludes `synced` (`20260902_outbox.sql:3,18`); transmission is keyed `(priority, created_at, id)` (`crates/kasirmu-core/src/offline.rs:240-241`), proved by `offline_tests.rs:151` |
| `guides/en/how-to-accept-qris-at-pos.md` + ID twin | "dedicated reference tracking and dual-entry reconciliation tools"; the ID twin claimed a bank-reference column | no such field: the `qris_manual` tender (`ui/src/features/sales/PaymentModal.tsx:83`) shows the location's static payload (`useLocalPaymentRails.ts:261-267`) and books a QRIS tender; reconciliation is the end-of-day totals-by-method (`ui/src/features/sales/EodReportScreen.tsx:367`, `:541`) |
| `crates/kasirmu-lan/src/lib.rs` | "**Who consumes it.** Nothing shipped. No client in either shell dials this server: `apps/mobile-tauri` carries no `kasirmu-lan` dependency" | false since `7fe413920`: both shells declare the dependency (`apps/mobile-tauri/Cargo.toml:46`, `apps/desktop-tauri/Cargo.toml:46`) and `apps/mobile-tauri/src/lib.rs:869` calls `kasirmu_lan::start_lan_client`, holding the handle in `LAN_CLIENT_HANDLE` (`:84`) |
| `docs/operations/ipc-failure-diagnostics.md` | the `Command <name> not found` row said `python scripts/verify-ipc-parity.py` | this host has no `python` and `/usr/bin/python3` is 3.9.6; it runs as **`python3.12`** (exit 0) |

The first two false claims survived unstamped for the reason this record keeps naming: they were
written from the marketing intent ("unlimited", "safeguards") rather than from the quota and
discount code. The LAN one is a distinct shape worth recording — it had been *reconciled* rather
than checked. `docs/plans/_active/manager-codebase-review-checklist.md:477` harmonised the module
doc with decision D6 on the premise that no client existed; a later commit (`7fe413920`) invalidated
the premise and touched no documentation, so the reconciled text became the stale one. A retire
review reading it would have concluded a live transport had no consumer.

Audited with no repair needed: `cafe-order-management-rush-hours.md`,
`grocery-store-inventory-management.md`, `how-to-create-daily-store-sales-report.md`,
`pos-app-without-internet.md`, `pos-hardware-requirements-small-shops.md`.

Deliberate non-finding, recorded so it is not "fixed" later: dynamic QRIS is marketed on every plan
(`website/src/content/pricing/en.ts:181`) while `crates/kasirmu-core/src/subscription/tier.rs`'s
`supports_qris()` returns false for Free/OneTime — an owner ruling documented at
`website/src/content/pricing/en.ts:155-185`, with enforcement deliberately not yet moved.

Commits: `20b9df706`, `cee5689a7`, `b8cdc0270`, `cd7cfa7db`, `53055f6aa`.

## Batch 4 — three operations documents

| Document | Finding | Outcome |
|---|---|---|
| `docs/operations/pilot-merchant-onboarding.md` | five — "6-digit Crockford device pairing code" (the pairing code is **8 characters**, `apps/license-server/pairing.go:269-270`; the 6-digit code is the emailed sign-in code, `request_email_login_code` at `apps/desktop-tauri/src/commands/desktop_link.rs:73-75`); "select **Local Standalone Mode**", a control with 0 hits in `ui/src`; "Tablet (Android 10+)" read as a floor against `minSdk = 26`; merge cite `:2794` pointed inside the destination `<select>` while the button it names is `:2812`; the seed cite `:272` against `:273` | corrected and stamped (`dd08f419c`) |
| `docs/operations/website-auth-nav-deploy.md` | none — every claim (both commits, the deploy flags and default message, the Node 22.6 floor, the verify-deploy route derivation, the cookie constant, the `is:inline` regex, the after-swap-only rebind, the checkout gate, both pin tests) re-derived and matched | stamped ACCURATE (`d660b3c87`) |
| `docs/operations/upgrade-and-rollback-procedure.md` | carried a same-day stamp but **no footer**, so the stamp checker could not see it | footer added (`0b793b11d`) |

The pilot playbook had already been repaired in Batch 2 (`d3b84670c`) and had received no stamp,
so the repair was invisible to the next reader — the same failure mode this record's second lesson
names, one layer down. Its stamp now states that history explicitly.

## Batch 5 — the freeze declaration

`docs/operations/freeze-declaration-0.0.42.md` — two findings, both repaired (`4a3ec3f49`):

1. **A stale count.** The evidence table recorded the local matrix as "218 steps". The live census
   reports **230**; the authoritative probe is `python3.12 scripts/verify-gate-completeness.py`,
   which prints "checked 230 check.sh step(s) against 234 declared runner label(s)" and exits 0
   (its own header notes the count has moved before). The row now names the checker rather than a
   hand count, which is what let it drift.
2. **An unrunnable invariant command.** Invariant 4 required `python scripts/verify-ipc-parity.py`,
   but this host has no `python` binary and its system `python3` is 3.9.6, which cannot parse that
   script — the same defect class repaired in `ipc-failure-diagnostics.md` in Batch 3. Now names
   `python3.12`, and the gate was re-run green this pass.

Tightened without a finding: §3 now also names the bug template's `Ledger & Audit State` section.
Left as recorded, with the stamp saying so: the E2E, website-unit and coverage figures, which are
measurements of the declaring pass that this audit did not repeat.

## Batch 6 — a stamp that under-claimed, and a retained harness note

| Document | Finding | Outcome |
|---|---|---|
| `docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md` | the 2026-10-11 stamp said the page "names ZERO repository paths, so there is nothing else a docs-vs-code audit can falsify" — false for §5, which prices the product and describes its runtime and storage engine | amendment added (`28eefba34`); the two falsifiable claims verified: the four tiers are `TierPriceUSD` (`apps/license-server/admin_stats.go:38-45`), and "Local SQLite with ACID WAL mode" holds at `crates/kasirmu-api/src/lib.rs:476` and `crates/kasirmu-cli/src/commands/mod.rs:81` |
| `DSH.md` | a DSH **code-mode** harness note, with no scope statement, so a reader could take "only `run_code` is callable directly" as a rule of this repo | scope note added (`600668bc1`); it is a retained harness note (`e09d45cd3`), not project documentation, and carries no stamp |
| `skill-drift-report.md` | none — regenerated this pass with `bash .agents/skills/skill-drift-guard/scripts/detect.sh`, exit 0, "No drift detected" | unchanged |

The research page's §5 prices are the reason the "nothing here is auditable" reading was wrong: a
market-research page that ends in a positioning table about this product has falsifiable content in
its last section. The lesson is narrow and worth keeping — **audit the whole page, not the section
that looks like its subject.**

## Batch 7 — the guides Batch 3 had cleared

Batch 3 closed five marketing guides as "audited with no repair needed": the cafe, grocery,
sales-report, offline-app and hardware pages. Three of those five carried real defects. The
difference was not a later code change — it was a second pass that traced each claim to the code
path behind it instead of reading the page for plausibility. The withdrawal is recorded here so
that the Batch 3 sentence above is not read as a clearance.

| Document | What was wrong | What the tree says |
|---|---|---|
| `guides/en/cafe-order-management-rush-hours.md` + ID twin `id/cara-kasir-kafe-pesanan-jam-sibuk.md` | kitchen-display colour thresholds "longer than 8 minutes" (EN) and 10 (ID) | amber at 5, red at 10 — `yellowThresholdMin` (`ui/src/features/kds/kdsSettingsModel.ts:31`), `redThresholdMin` (`:32`), mirrored by `yellowAtSec`/`redAtSec` (`ui/src/features/kds/hooks/useTicketSla.ts:18-19`), editable in `WorkspaceKdsSettings.tsx:270` |
| `guides/en/how-to-create-daily-store-sales-report.md` + ID twin `id/cara-membuat-laporan-penjualan-toko.md` | till formula `Opening Float + Cash Sales − Petty Cash` | `let expected_cash = shift.opening_balance_minor + total_cash + receivable_cash - cash_refunds - total_payouts;` (`crates/kasirmu-core/src/db/shifts.rs:324-326`) — the doc omitted receivable cash and cash refunds; variance at `:327` |
| same pair | "every order void, price override, item cancellation, and refund" is audited | the override only logs — `tracing::info!(%cart_id, %line_id, new_price_minor, "line price overridden");` (`crates/kasirmu-bridge/src/pos/cart.rs:389`) — and no line-cancel action exists in `ACTION_FLUENT_IDS` (`ui/src/features/audit/auditCatalog.ts:11-16`) |
| `guides/en/pos-app-without-internet.md` + ID twin `id/aplikasi-kasir-tanpa-internet.md` | "Encrypted Cloud Backups: periodic transactional snapshots upload securely offsite" | no such route: backups are local snapshots — `default_backup_path` (`crates/kasirmu-bridge/src/data/helpers.rs:32`), `create_backup` (`apps/desktop-tauri/src/commands/data.rs:43`), `backup` (`crates/kasirmu-core/src/db/mod.rs:308`); the cloud routes (`push_handler`, `apps/cloud-server/src/sync_api.rs:383`) move records, never database files |

Held up under the same pass, and now stamped: `grocery-store-inventory-management.md` /
`cara-mengelola-stok-toko.md` and `pos-hardware-requirements-small-shops.md` /
`perangkat-kasir-toko.md`. The hardware page's ESC/POS and HID claims are all backed by
`crates/kasirmu-hal/src/drivers/` (`bt_android_printer.rs:1`, `usb_printer.rs:10`,
`tcp_printer.rs:20`), the HID scanner discovery loop at `UsbHidBarcodeScanner` (`crates/kasirmu-hal/src/registry.rs:305`), the
drawer kick at `drivers/drawer.rs:43`, and the ~58 mm paper width at `drivers/receipt.rs:47`.

Also in this batch: the QRIS pair's Indonesian twin, `guides/id/cara-pakai-qris-di-kasir.md`, was
re-read line by line and stamped VERIFIED with one wording tightened — "antrean terisolasi" (an
isolated queue) describes a structure the code does not have; a pending electronic payment is a
queued sale finalisation replayed when the gateway confirms.

All ten guide files gained an `<!-- Audit stamp -->` block after the front matter and a
`> last audited 08-12-26 by docs-auditor` footer, which
`website/src/plugins/rehype-strip-audit-footer.mjs` removes from the built site.
Commits: `5db309ea6`, `1ed22c63a`, `33e6c8c17`, `b7cf44845`, `e46aaab17`.

Deliberately NOT repaired, recorded so a later pass does not "fix" them into something else:
the grocery page's "pre-configured reorder points" (the threshold is a query parameter with a
default, not a stored per-SKU column — `modules/inventory/src/repository.rs:148`), the ID
sales-report page's "manual discounts are audited" (only voids are), and every price, RAM floor,
battery and vendor-model claim on the hardware page (generic ESC/POS, no vendor whitelist).

## Batch 8 — the four guides that carry prices

The last four marketing guides were the ones with money in them, which is why they were left for
last and why three of the four had defects that survive a normal read. Every figure below was
recomputed rather than compared.

| Document | What was wrong | What the tree says |
|---|---|---|
| `guides/en/pos-system-costs-small-shops.md` | "offline checkout, digital payment generation, and **audit logging** — included across all tiers" | the audit log opens at Premium: `require_audit_tier` (`crates/kasirmu-bridge/src/audit.rs:270`) refuses Free/Plus/Pro before any row is read, and `featureRows` (`website/src/content/pricing/en.ts:138`) prints "Full audit logging" false for free/plus/pro |
| same | lean year-one band **$95 – $130** | the row's own Plus column is $49.99/yr, so the upper bound is **$144.99**; band corrected to **$95 – $145** and the savings sentence from $1,200 to **$1,175** (1,320 − 145, the conservative end) |
| `guides/id/biaya-aplikasi-kasir-toko.md` | conventional-cloud total **Rp7.900.000** | the column sums to **Rp8.400.000** (3.500.000 + 800.000 + 3.000.000 + 500.000 + 600.000) — the printed total was Rp500.000 low, so the "save more than Rp6.500.000" line was overstated in the page's own favour |
| same | lean band upper bound **Rp1.100.000** | Free path Rp610.000 ✓, Plus path 250.000 + 500.000 + 360.000 = **Rp1.110.000** |
| `guides/en/pos-software-comparison-2026.md` | "an unlimited Free tier with zero **product** or transaction ceilings" | no transaction ceiling exists, but `max_products` (`crates/kasirmu-core/src/subscription/tier.rs:147`) caps Free at **200** |
| same | "Operates smoothly on consumer **Android smartphones**, low-cost tablets, or Windows PCs"; table row "Universal (Android / PC)" | the repo's own published stance: the supported-platforms table in `website/src/content/docs/en/installation.md` lists Android as **Coming soon**, and `README.md:332` names the Windows 10/11 desktop build as the only production-ready one |
| `guides/id/perbandingan-aplikasi-kasir-2026.md` | "paket Gratis tanpa batasan jumlah transaksi atau **produk**" | same 200 cap, `featureRows` (`website/src/content/pricing/id.ts:157`) |
| same | "Berjalan di **ponsel Android**, tablet murah, maupun laptop Windows"; table row "Bebas (Android / Windows)" | same platform stance; both locales now say Windows 10/11 today, Android in progress |

The two arithmetic defects are worth separating from the rest, because no amount of prose reading
finds them: both tables have a column that does not add up to the total printed beneath it, and in
the Indonesian case the error runs in the page's own favour. The pattern is the one this record
keeps meeting — a number was copied from a draft rather than computed from the row above it.

Held as written, deliberately: the "Dynamic amount QRIS" row advertised on every plan. The
published matrix says the same (`featureRows`, `website/src/content/pricing/en.ts:138`), the owner's ruling of
2026-09-29 backs it, and `supports_qris` (`crates/kasirmu-core/src/subscription/tier.rs:217`)
returning false for Free is the known enforcement gap recorded on the pricing page itself. The fix
belongs in the enforcement layer; a later auditor must not "repair" the guide.

Also held: every competitor figure (Moka, Majoo, Olsera) and the FX conversions around them. They
are unverifiable from this repository by construction, and the three files quote three different
IDR/USD rates — recorded here as an observation, not a finding, since no source of truth exists to
grade them against.

All four files gained an `<!-- Audit stamp -->` block written as many short lines, each carrying one
citation and its own symbol. That shape is not cosmetic: `check-cite-lines.py` resolves citations
against the nearest backticked token on the same line, so a single long stamp line makes every
citation in it resolve to the first symbol mentioned and reports correct coordinates as DRIFTED.

With this batch every live document in scope carries a stamp: 6 in `docs/architecture`, 3 in
`docs/security`, 19 in `docs/guides/{developer,platform,product}`, 20+20 in
`website/src/content/docs/{en,id}`, all 24 marketing guides, and the root set.

Commit: `fe96f919c`.

## Batch 9 — the two operations docs that had no stamp

These two were the only files under `docs/operations/` without an `<!-- Audit stamp -->` block,
and both carried a `> last audited 08-12-26` footer anyway. That footer was the thing this record
warns about in its TL;DR: a stamp is not evidence. Both documents had claims that the tree
contradicts.

| Document | What was wrong | What the tree says |
|---|---|---|
| `docs/operations/how-to-tell-a-gate-can-fail.md` | `check-font-claims.mjs` has "**16 rows**, each `if (!probe.ran) exit 2`" | **15** `check()` rows, and only **7** of them are liveness guards; the other eight assert an exact count |
| same | `check-unified-routes.mjs` — "three census guards, **each** printing \"the parser drifted\"" | the count is right, the shared string is not: the guards at `scripts/check-unified-routes.mjs:341` and `:345` say it, the third at `:358` reports an empty Caddyfile `handle` block list in its own words |
| same | scoped gates have "corpus floors (`< 50` / `< 150`)" | coverage passes **two** floors per shell — a twin floor of 1 and a registered-command floor of 50 (`run_shell`, `scripts/verify-scoped-coverage.sh:431-432`); the "< 50" reading dropped the twin floor, which is the one that catches a dead twin scan |
| `docs/operations/matrix-timing.md` | the file said its conclusion **twice**, in two consecutive paragraphs ("static half" / "static middle") | an edit left both; the duplicate is gone and the survivor carries the later caveat |
| same | no host scope at all | every number was measured on an AMD Ryzen 9 7950X under branch `0.0.41` on 2026-10-23; the development host moved to macOS Apple Silicon on 2026-12-07 and nothing here was re-measured |

The gate-method document is the interesting one, because it is the page that tells the next
auditor how to check whether a checker can fail — and three of the entries in its own
"checked and cleared" table had drifted. The method is sound; the table is a snapshot. It is now
stamped as one.

Re-verified while there, and left alone because they hold: `verify-shell-syntax.py --self-test`
is a real step (`scripts/check.sh:1202`), the replay-fork pair is wired at `scripts/check.sh:808`
with its self-test at `:813`, `check-query-plans.py` really does run the Rust proof before
grading, `check-scratch-leaks.py` really refuses on `detector_still_sees_a_call()`, and
`check-debt-ledger.py` really does cross-check history — its helper shells out to
`git log --format=%h\x01%s -n 4000`, so emptying either side is caught by the other. On the
timing page, `scripts/check.sh` still carries **230** `step` invocations (226 distinct labels),
matching the "230 today" the page claims.

Commit: `6188d0ac4`.

## Batch 10 — the decision records and the two directory indexes

The `docs/decisions/` corpus is 84 record files and 26,330 lines. This batch took the six files
there that carried no `<!-- Audit stamp -->` block, plus the two directory indexes a reader actually
lands on. Method was the same as Batch 1: read the record, then trace every coordinate it names
back to the tree rather than to the record's own prose.

| Document | What was wrong | What the tree says |
|---|---|---|
| `2026-11-10-adr68-course-firing-architecture.md` | §1 put the checkout publish in the **`kasirmu-lan` crate** | `kasirmu-lan` does not implement `publish_course_fired_scoped` at all — it **subscribes** to the resulting `order.course_fired` event, as its own module doc says. The command is `crates/kasirmu-bridge/src/pos/cart.rs:520`, wrapped by `apps/desktop-tauri/src/commands/pos.rs:137` and `apps/mobile-tauri/src/commands/pos.rs:388` |
| same | `foundation/src/cart.rs:157` for `pub fn set_course` | `:163` |
| same | `PaymentModal.tsx:831` as the publish call | that is the `filter` line; the grouping function `publishFiredCourses` starts at `:827` and the wrapper call is at `:840` |
| same | `syncLineCourse` in `usePosCartActions.ts` | the file at that path does not exist — it is `ui/src/features/sales/hooks/usePosCartActions.ts:375` |
| `2026-10-01-adr63-event-sink-seam.md` | `RULES` at `:102`, `event_sink_findings` at `:829`, wiring at `:1180`, population 297, 94 DTOs / 109 occurrences, kds emits `:385/:419/:476/:644` | `:103`, `:906`, `:1595`, **301**, **96 / 112**, `:393/:427/:484/:652` — all re-read from the tree, and the `--strict` gate's own summary line confirms the 301 |
| same | D4 cited a mobile-shell line in `hardware.rs` | D5 removed those `app.emit` calls; the file contains zero `app.emit(` |
| `2026-10-24-adr67-core-size-ratchet-measurement.md` | §3.1's gate wiring cited `dev-ci.yml:1429` / `check.sh:967` | `dev-ci.yml:1572` (+`--self-test` `:1584`), `check.sh:1128` (+`:1131`) |
| same | the ADR argued about "four raises" and a +1,548 total | **five more raises landed after it**, to a live `40900` against a `40900` ceiling — zero headroom — for a +1,832 total across nine; the ADR's own `--self-test` is now 31/31 plus a 15/15 rung ladder, not 21/21 |
| `2026-10-22-adr66-centralized-topology-authoring-authority-model.md` | §1's plan link was an absolute `file:///c:/dev/kasirmu/...` Windows URL | resolves nowhere on any host, and predates the plan-corpus move; now a relative link |
| same | D6's third coordinate was a bare `persistence.rs:708` naming two files, and pointed past the binding | `semantic_branch_profile_id` at `crates/kasirmu-bridge/src/topology/persistence.rs:705`, rejection at `:723` |
| `2026-10-23-bridge7-hardware-permission-gap.md` | "281 call sites in this crate name a permission key" | **271** `require_session_permission(` call sites outside `*_tests.rs`; the sentence now makes the structural claim instead, and the count is recorded in its stamp |
| `docs/decisions/README.md` | the ceiling bullet said **#1–#68** | the table 111 lines below listed **#69**, and `2026-12-08-adr69-cloud-owns-the-drain.md` existed on disk |
| `docs/plans/README.md` | "AGENTS.md §7.4 still says *renames happen in place at the repo root*, and that sentence is now stale" — with the fix deferred to the docs-auditor lane | §7.4 had been repaired the same day in `934ba8381`; the contract file and this page had agreed since then |
| same | "Written 2026-02" | the file's first commit is `28bea2bff` on **2026-10-02**, the same date the specs README it names gives |

| `2026-12-08-adr69-cloud-owns-the-drain.md` | `init.pg.sql:366` cited for both `sale_id` and `origin_terminal_id`; the `sale_idempotency` triple given as `:641-644`; §7 said the ARCH-01 finding "should gain a pointer to this record" | `origin_terminal_id` is `:365` (now `:365-366`); 644 is `created_at`, so the triple is `:641-643`; the finding at `docs/records/findings/audit-open-findings.md:43` **already carries** the pointer and records the decision in full |
Two of these deserve naming beyond the table.

**ADR-68's wrong-crate citation is the worst defect in this batch**, and it is the kind that survives
review because it looks authoritative: a precise `file:line`, in a crate whose name is plausible for
the feature, three lines from the function a reader would land on. Nothing about it is checkable by
eye. The only thing that catches it is asking whether the named symbol exists in the named file —
which is what `check-cite-lines.py` does, and what the ADR's own prose made easy to skip.

**The decisions README's ceiling rotted within fourteen hours**, which is a better argument for its
own bullet than anything in the bullet. It was corrected to 68 at 09:25 (`4cab3a449`); ADR-69 landed
at 23:40 (`26c0fd550`), and that commit edited the README to add the #69 row without touching the
ceiling line. So the page contradicted itself for fourteen hours while its own re-derivation command
printed `69` the whole time. The bullet now carries all five readings, including that gap.

Re-verified while there and left alone because they hold: the decisions README's "**Seven numbers
are unused — #16 and #24–#29**" is exactly right (frontmatter `num:` across all 86 records gives
`{16, 24, 25, 26, 27, 28, 29}` and nothing else); `#43` is claimed by exactly two files;
`check-adr-status.py` reports 0 drift across 63 rows; every row's link resolves including the two
`archived/` ones. On the plans side: `_active/` 19, `_backlog/` 7, `_done/` 61 are all exact, the
"39 root-level plan docs" is exactly 16 + 23 across `81b39e07d` and `1683395f3`, all 61 `_done/`
files carry the `done-` prefix, and `verify-root-policy.py` runs clean with none of the moved names
in its allowlist. BRIDGE-7's closure is real: the command calls
`require_session_permission` on `permissions::RECEIVABLES_VIEW` in
`crates/kasirmu-bridge/src/hardware.rs` (line 853), and the denial test
`print_kasbon_settlement_slip_requires_receivables_view` sits in
`crates/kasirmu-bridge/src/hardware_tests.rs` (line 553) and asserts
`BridgeError::PermissionDenied`. Ten `ungated-ok` markers remain, and
`verify-scoped-authorization.sh --strict` still reports `scanned: 379   explained: 35
UNREASONED: 0`.

Commits: `53cadc176` (ADR-66), `e95c55ae2` (ADR-63), `9c22353cb` (ADR-67), `8101de903` (ADR-68),
`55f887a52` (ADR-69), `5fe1e26da` (BRIDGE-7), `284c8dad1` (decisions README), `e626e5784` (plans
README), `413041dd5` (this record).

## Batch 11 — the open-findings register, re-measured rather than re-read

`docs/records/findings/audit-open-findings.md` is 2,103 lines and calls itself the source of truth
for still-open audit findings. Its own 2026-09-29 stamp is explicit that the one thing it did NOT do
was re-measure any status — "this register is a pointer to that work rather than a substitute for
it." So this batch did the cheap half of that work: it re-ran the register's own censuses against the
tree and reported which numbers moved, rather than re-arguing six findings whose arguments are sound.

| Measurement | Register (2026-11-06) | Live 2026-12-08 |
|---|---|---|
| gates in `scripts/gates.json` | 149 | **150** |
| both `runners` + `ci` / `ci`-only / `runners`-only / retired | 113 / 4 / 17 / 15 | 113 / 4 / **18** / 15 |
| tracked `scripts/verify-*` checkers | 51 | 51 |
| UI command strings | 503 | 503 |
| desktop registered / unreg names / unreg fns | 510 / 15 / 2 | 510 / 15 / 2 |
| tablet registered / unreg names / unreg fns | 439 / 78 / 3 | **437** / 78 / 3 |
| `scoped_orphans` allowlisted, and unsuffixed among them | 24, 0 | **22**, 0 |
| `scripts/shell-divergence.json` entries, desktop / tablet | 109, 90 / 19 | **107**, 90 / **17** |

The four-way gate split still sums exactly (113 + 4 + 18 + 15 = 150), and the gate that joined since
November is a `runners`-only record — the direction that does *not* manufacture a dual answer, which
is the only kind of growth GI-1 is about. GI-6's suffix invariant holds on its third independent
reading: all 22 allowlisted `scoped_orphans` end `_scoped`, zero unsuffixed, and none is stale in the
other direction either (the checker reports 0 entries matching no command in the tree).

**The new finding is about a note, not a gate.** `scripts/gates.json`'s `shell-registration` note read
*"Measured when this landed: desktop 511 handler entries, tablet 440, 90 desktop-only and 19
tablet-only"*. Live: 107 divergences, 90 desktop / **17** tablet. The desktop pair held; the tablet
pair did not. `verify-shell-registration.py` exits 0 — the gate is healthy and its prose was wrong,
which is precisely the shape GI-1 and GI-2 exist to catch, now on their third instance. The note was
repaired to carry the dated second reading and, more importantly, to stop pinning a count at all: it
now tells the next reader to run the gate and use what it prints. A sentence that counts a file other
lanes append to will rot on every one of those lanes' commits; a sentence that names the command
rots never.

Deliberately NOT done, and said so in the appended section: the six GI statuses were not re-argued,
GI-3's three `--staged-only` semantics were not re-read, and GH-CLEAN-01's `git clean -xdn` count was
not re-run — its output is a fact about a working tree other lanes are actively editing. The archived
round stream (`audit-open-findings-rounds-part-1..6.md`, 10,833 lines across six byte-identical
slices) was not touched; the line-number map at the foot of the register is what keeps it addressable.

The correction was appended rather than merged into the 2026-11-06 refresh, and the file's own
footer re-dated to `08-12-26`. A register that rewrites its own history cannot be used to tell when a
measurement was taken, which is the only thing most of its lines are good for.

Commit: `810ec1b21`.

## Batch 12 — the customer docs, re-read after two months

The merchant-facing pages under `website/src/content/docs/{en,id}/` were stamped `11-10-26` by the
October pass and had not been touched since. Three were re-read line by line against the tree. The
result is a split verdict that is itself the finding: **the prose held everywhere; the coordinates
did not.**

| Page | Verdict |
|---|---|
| `en/licensing.md` + `id/licensing.md` | matrix ACCURATE, both stamps' coordinates stale |
| `en/api-read-tiers.md` + `id/api-read-tiers.md` | **one route missing from the table** |
| `en/payments.md` + `id/payments.md` | all claims ACCURATE, three coordinates stale |

**The one real content defect.** `kasirmu_api::read_tiers::READ_KEY_MAP` holds **13** entries;
`api-read-tiers.md` listed twelve. The thirteenth — `GET /api/v1/topology/revisions/pull` →
`topology:write` → PII `false` — was added by `2907a50e4` on **2026-10-23**, twelve days after the
page was stamped ACCURATE. This is the one failure mode that page must never have: a reader who
treats the table as the whole read surface mints a token without the key and gets a `403` on a route
the page says does not exist. The table row, the overview sentence and the permission-key list now
include it, with a note that `topology:write` is the only write-named key in a read-gate set and why
it is there.

**Why the drift guard did not catch it.** `every_spec_get_operation_has_read_key_entry`
(`apps/cloud-server/src/openapi_tests.rs:796`) checks `READ_KEY_MAP` against the **OpenAPI spec**.
It does not check this page. So a route can be gated correctly in code, guarded correctly in CI, and
still be absent from the prose — the guard proves the map is complete, never that the documentation
of the map is. Nothing to fix in the guard; worth knowing before trusting it as coverage of the docs.

**The coordinate rot, and the sharper thing it revealed.** The `licensing.md` pair carries two
2026-10-11 stamps over the same file that cite **different** line ranges for the same functions:
the English one puts `max_locations` at `:85-93` and `sales_history_days` at `:176-184`, the
Indonesian one puts them at `:96-104` and `:173-179`. Both cannot have been re-derived on the same
day. At least one stamp was inherited rather than measured — which is the same conclusion the
android install guide produced in Batch 1 (an eleven-coordinate stamp, five of them wrong), reached
this time by comparing two stamps to each other rather than either to the code. The re-verification
notes now publish a single current coordinate set per page, computed by walking each function to its
closing brace, and say plainly that the older lists should not be followed.

Measured while doing it, and all still exact: the licensing matrix row for row (`max_locations`
`:85-92` 1/1/2/5/None, `max_pos_instances` `:104-111`, `max_warehouses` `:124-129` `Some(0)` below
Premium, `max_staff_users` `:134-142` 1/5/20/50/None, `sales_history_days` `:173-180`
90/365/1825/None/None, `supports_qris` `:217-222`, `supports_cloud_sync` `:209-214`,
`supports_lua_engine` `:233-238`, `offline_grace_days` `:279-286` 7/14/14/30/60); the three presets
key for key; `insufficient_scope`'s `403` body and `routes/tokens.rs`'s two `422` names; the
`OZ_TERMINAL_READ_TIER=full` escape hatch and its once-only warning; both named guard tests;
`TenderMethod` at `useLocalPaymentRails.ts:160` and its four-entry `TENDER_RAILS` at `:190`; the
`ewallet` message id at `PaymentModal.tsx:86`; `edcOffered` and `openBillOffered`'s two distinct
gates; F4's single `hold-resume` declaration at `retailShortcuts.ts:42`; and refunds' requirement of
`permissions::SALES_REFUND` (`crates/kasirmu-bridge/src/refunds.rs:198`), which the built-in
`role-staff` preset does **not** carry while `role-manager` and `role-admin` do — so "requires
manager permission" is a description of the shipped presets, not an assumption about them.

Commits: `5e01f27ea` (licensing pair), `c4f116636` (api-read-tiers pair), `f621aaff0` (payments pair).

## Batch 13 — the guides that describe the shipped permission and merge models

Three more customer pages re-read line by line: `terminals.md`, `user-roles.md`, `offline-mode.md`
(each with its Indonesian twin). All three are *contract* pages — they describe what the product
enforces, so a wrong sentence is a wrong promise rather than a stale date. Two carried real defects,
and the third carried a defect the previous audit had explicitly declined to call one.

| Page | Defect |
|---|---|
| `terminals.md` | test-print attributed to the wrong settings card; five override groups where the app has six |
| `user-roles.md` | "manager or owner" can author roles — a plain Manager cannot |
| `offline-mode.md` | "the latest change wins for each record" is wrong for stock |

**`terminals.md`.** The gotcha said the test-print button lives in the **Restaurant POS** receipt
settings. It does not: `handleTestPrint` exists in exactly one place,
`ui/src/features/settings/workspace-cards/WorkspaceStorePosSettings.tsx:136` (button `:397`), and
`WorkspaceRestaurantPosSettings.tsx` has no test-print hit at all — a reader followed the page to a
card that has no such button. The *mechanism* the page described was right and was kept: the command
re-reads saved receipt settings from the store-scoped database at print time
(`apps/desktop-tauri/src/commands/hardware.rs:59`, whose own doc comment says so), which is why an
unsaved draft is not what gets printed. Second, the page said overrides are "grouped the way the app
organizes them" and listed five; `FEATURE_GROUPS` (`TerminalManagementScreen.tsx:40`) has **six** —
Staff & Security and System are separate groups, and the page had merged them into one bullet.

**`user-roles.md`.** The twenty-row matrix was re-derived from `ROLE_PRESETS`
(`platform/core/src/rbac_presets.rs`) and **every cell matches**: Owner `["*"]`, Manager 76 keys,
Staff 25, Admin 82, Auditor 13, Custom 0. But the *Authoring custom roles* section said role
authoring is gated on "manager or owner *and* the `staff:manage_roles` permission", and the permission
half is what narrows it: `STAFF_MANAGE_ROLES` is in the Admin block (`:231`) and in Owner's wildcard
and nowhere else, so a plain Manager cannot reach the Roles tab — which is what the page's own matrix
already said on its *Manage roles* row, three paragraphs away. That self-contradiction is the finding;
the sentence now names Admin-or-Owner and explains why a Manager still sees the Staff list
(`staff:read`) but not Roles. Measured alongside: the permission vocabulary is 97 keys today (not the
93 the 2026-09-19 stamp read), all 97 distinct in `permission_registry.rs`, 17 `sensitive: true`.

**`offline-mode.md`.** The 2026-10-19 pass found the "drains in order" falsehood and fixed it, then
recorded the conflicts sentence as "AMBIGUOUS, not changed". Measured against
`platform/sync/src/conflict.rs`, it is not ambiguous but partly wrong, and wrong in the direction a
merchant feels: the module's dispatch table (`:10-17`) sends `stock.*` to a **CRDT merge**
(`:16`) and `sale.*` to a status-precedence resolver (`resolve_sale_lww`, `:123`), so only
catalog/staff/tax (`resolve_version_lww`, `:85`) and the unmatched fallback (`resolve_lww`, `:59`,
created-at) are last-writer-wins. Two registers that each sell the last unit end at minus one; the old
sentence said one count wins. The paragraph now names the three behaviours in merchant terms.

Everything else on the three pages re-derived and held, including `SyncPriority`'s three tiers and
the `(priority, created_at, id)` transmit key (`crates/kasirmu-core/src/offline.rs:15,219,239`), the
30-second daemon (`platform/sync/src/daemon.rs:35`, spawned at `apps/desktop-tauri/src/lib.rs:468`),
the four queue counters (`shared-ui/locales/offline.ftl:11-25`), `deleteOfflineItemScoped` and
`requeueRemoteFailureScoped` (`OfflineQueueScreen.tsx:9,13`), the six device-binding and validation
anchors in `crates/kasirmu-bridge/src/terminals.rs` (`:398`, `:477`, `:549`, `:872`, `:943`), the
active/online/total dashboard counters (`ui/src/features/locations/MultiStoreDashboardScreen.tsx:195-196`),
and the 17-item flat settings sidebar (`SettingsNavTree.tsx`, `system-diagnostics` at `:194`).

Commits: `5ad714919` (terminals), `ded8467ae` (user-roles), `6a276a352` (offline-mode).

## Batch 14 — four more contract pages, and a code question the docs surfaced

`cloud-sync.md`, `inventory.md`, `location.md`, `workspaces.md` (each with its Indonesian twin), all
four stamped ACCURATE by the 2026-10-11 pass. Every one carried at least one real defect, and the
pattern is consistent enough to name: **the stamp recorded what a careful reader would check, and
missed what only a reader following the page would hit** — a feature described as unreachable, an
entitlement never mentioned, a plan gate that was one word too generous.

| Page | Defect |
|---|---|
| `cloud-sync.md` | cross-device sync described as unconditional; it is Plus+ |
| `inventory.md` | the Transaction Log called unreachable from any menu; it is a menu item |
| `location.md` | node kinds, port families, and the warehouse plan gate all wrong |
| `workspaces.md` | "each workspace has its own settings"; three do, three share one |

**`cloud-sync.md`.** The page promised push/pull as if it always worked. It is an entitlement:
`supports_cloud_sync()` is false on `Free` and `OneTime` (`crates/kasirmu-core/src/subscription/tier.rs:209-214`),
declared as "Plus+" in the availability layer (`crates/kasirmu-core/src/availability.rs:52`), and
prerequisite-linked to multi-store (`Feature::CloudSync` requires `Feature::MultiStore`,
`crates/kasirmu-core/src/features.rs:157`). The user-visible result is a refusal, not a stall:
`offline-queue-plan-required` (`shared-ui/locales/offline.ftl:19-20`), pinned by
`ui/src/__tests__/OfflineQueueScreen.test.tsx:616`. The page now states the entitlement. Its tenant
claim turned out stronger than stated — `push_handler` takes the tenant from verified JWT claims, not
the body, "to prevent tenant spoofing" (`apps/cloud-server/src/sync_api.rs:534-536`).

**`inventory.md`.** The page told readers the Transaction Log "is not currently reachable from any
navigation menu". Round 161 registered both the route and a menu entry for it
(`ui/src/features/inventory/register.tsx:38`, nav item `:40-48`, key `nav-inventory-log` at
`shared-ui/locales/shared.ftl:336`), and the code comment says so in as many words. The parenthetical
is gone. Note which pass propagated the stale claim: 2026-10-11 **added** it to the Indonesian twin
for parity, calling it "the one sentence a reader would act on".

**`location.md`.** Three errors in one short block. `Stock Room` was listed as a node kind beside
`Warehouse` when it is only the palette button for one (`topology-tool-warehouse = + Stock Room`,
`shared-ui/locales/multi-location.ftl:114`), and the `Admin` workspace purpose was missing
(`:288`). The port families stopped at five and omitted **Transfer In/Out**
(`multi-location.ftl:325-328`, wired at `ui/src/features/locations/topologyCard.ts:165,658`). And
"multiple warehouses … require a Premium tier" read as though one were free, when `max_warehouses()`
is `Some(0)` on Free, OneTime, Plus and Pro (`tier.rs:124-129`), enforced on Apply by
`validate_warehouse_quota` (`crates/kasirmu-bridge/src/topology/persistence.rs:788-801`).
**Code question opened, not patched:** `validate_warehouse_capacity` runs for Pro, Premium and
Enterprise (`persistence.rs:807-819`), but Pro allows zero warehouses — so its Pro arm cannot fire on
an applied topology. Either Pro should have a warehouse or that arm is unreachable. Recorded here;
the code is untouched per the skill's "patch the doc, flag the code" rule.

**`workspaces.md`.** "Each workspace has its own settings" is true of three types.
`WorkspaceSettingsModal` dispatches `restaurant-pos`, `kds` and `warehouse` to their own cards and
sends everything else — Store POS, Retail POS, **and Admin** — to the Store POS card
(`ui/src/features/settings/WorkspaceSettingsModal.tsx:78-88`). The page's own table already said
Retail POS shares Store POS's screens; the settings sentence contradicted it. Its Admin callout also
cited `WorkspaceHome.tsx:377-379` for a filter that now lives at `:394` (comment `:392`).

What held on all four, re-derived rather than inherited: six seeded workspace types and the identical
five `workspace_type_screens` rows for `store-pos` and `retail-pos`
(`crates/kasirmu-core/migrations/20260813_init.sql:1465-1471`, `:1479-1483`, `:1506-1510`); the pin
and last-used ordering (`WorkspaceHome.tsx:370-384`) and the `1`-`9` launcher (`:694`); the six
adjustment reasons and the `Global (All Locations)` threshold fallback
(`shared-ui/locales/inventory.ftl:40-46`, `:152`); the wire-direction cycle
(`NodeTopologyEditor.tsx:119`) and every validation key the topology page names; the whole
deploy-history surface — pin, prune, preview, restore-to-draft
(`shared-ui/locales/multi-location.ftl:76-95`).

Commits: `082685d6b` (cloud-sync), `954b7747a` (inventory), `3f71e65d7` (location), `a1012fb31`
(workspaces).

## Batch 15 — three install-path pages, and the control that is not in the shell the page describes

Round 6 of the continued pass. Three customer-doc pairs, all of which carried a `2026-10-11` footer
claiming the page had been verified. Commits `681525b41`, `bc77a1e3d`, `898e65931`.

| Page | Defect class | What was wrong |
|---|---|---|
| `docs/en/installation.md` | wrong shell | The Updates section sent desktop readers to Settings → System Diagnostics → Check for Updates. That card is guarded by `isTabletShell()` and the command behind it exists only in the mobile shell. |
| `docs/en/quickstart.md` | scope creep | "link one to use cloud sync **and hardware**" bundled hardware under the account. Nothing gates printers, drawers or scanners on a linked account. |
| `docs/en/activation.md` | wrong shape | The example license key was `OZ-PRO-ABCD-EFGH` — two groups. The server mints 16 characters in four groups over an alphabet with no `I`, `O`, `0` or `1`. |

### The pattern in this batch

All three defects are *shape* errors rather than *fact* errors: the page named a real control, a real
capability and a real key, and got the outline wrong in a way a reader only notices by following it.

- **A shell guard is invisible to a page about the shell.** `installation.md` describes Windows, the
  desktop build. The update card it pointed at is rendered only when the tablet shell is running
  (`SystemDiagnosticsScreen.tsx:41`), and `check_app_update` is registered only in the mobile shell
  (`apps/mobile-tauri/src/lib.rs:1508`). The `2026-10-11` pass verified that "the update check lives on
  that page" — true, and insufficient: it did not ask which shell renders the page.
- **A conjunction smuggles a gate.** "cloud sync and hardware" reads as one entitlement. Cloud sync is
  Plus-and-above and attaches to the account; hardware is local transports and attaches to nothing. A
  merchant acting on the old sentence creates an account to plug in a printer.
- **An example is a specification.** `OZ-PRO-ABCD-EFGH` has two groups; the app's own placeholder
  (`auth-license-placeholder`, `shared-ui/locales/shared.ftl:513`) has three; the server mints four
  (`generateLicenseKey`, `apps/license-server/paddle_webhook.go:471-487`). Three components, three
  shapes, and the doc was the one a merchant compares against. The doc is fixed; the app string is
  flagged and untouched.

### Code drift flagged, not patched

- The desktop shell has **no manual update check at all** — no command, no button. A desktop user can
  only force a check by restarting. Defensible, but worth recording.
- `auth-license-placeholder` in both locale files still shows three groups, so the placeholder a
  merchant sees while typing disagrees with every key the server issues.
- The "macOS 12" support floor is stated on two pages and declared nowhere in
  `apps/desktop-tauri/tauri.conf.json` (only the mobile app carries `minimumSystemVersion`). Left alone
  as a product statement, and recorded so a later pass does not "derive" a different number.

## Batch 16 — four reference pages, and two claims that were true when stamped

| Page | Defect | What the tree says |
|---|---|---|
| `settings.md` (both) | "14 focused screens"; "There is **no Appearance screen**" | `NAV_ITEMS` holds **17** and closes at `:232`; `appearance` is one of them, mounted at `registry.ts:75` |
| `settings.md` (both) | export "written as an encrypted `.ozpkg` file" | the extension is `.kasirpkg` (`crates/kasirmu-bridge/src/data.rs:1-2`) |
| `first-day.md` (both) | test print "from Restaurant POS settings" | `handleTestPrint` is on the **Store POS** card (`WorkspaceStorePosSettings.tsx:136`) |
| `first-day.md` (both) | "Cards and e-wallets are still coming" | `card` is an ungated tender tab (`TENDER_RAILS`, `useLocalPaymentRails.ts:192`) |
| `first-sale.md` (both) | "Debit and credit cards … coming soon and will appear here as options" | same evidence; the tabs are there today |
| `setup-wizard.md` (both) | "link an account later from Settings" | true but unfindable: the link is on the activation screen behind Settings → License & Subscription |

### The pattern in this batch

**Three of the four were true when the stamp that cleared them was written.** The Appearance screen was unmounted at the time (`AppearanceScreen.tsx:9-13` records ROUND 158 bringing it back), and the tender tabs arrived after the card sentence was cleared as "the product's stated position". A stamp is a statement about a moment; these pages are read in a later one.

**The kind of claim that ages worst is the negative one.** "There is no X" cannot be spotted as wrong by checking a line number — a drifted coordinate reads as incorrect the moment you look, while an absence looks stable until the feature lands. Both the settings denial and the "still coming" sentence are that shape.

**A page cleared as "product positioning, owner's call" will be met again.** `first-sale.md`'s 2026-10-11 stamp found the tender disagreement, declined to change it, and asked that the next auditor not fix one file without the other. Both files, in both locales, now carry the same narrower sentence.

### Method failures found in this batch, and fixed

- **A correction can be worse than the defect.** The first draft of the `first-day.md` repair listed e-wallet and bank transfer as "real tender options" because localized labels exist for them (`shared-ui/locales/sales.ftl:78`). They are absent from `TENDER_RAILS` and have no tab. A label is not a control — the same substitution this audit keeps finding, made by the auditor this time.
- **A stale coordinate can be inherited.** The prior stamp placed `CardTenderPanel` at `PaymentModal.tsx:2402`; that line is a comment about `.payment-actions` layout. The real render is `:2863`. The first draft carried the old number forward because it was already written down.
- **Citations written as `(path:N)` inside no backticks are invisible to `check-cite-lines.py`.** It extracts only backticked `` `path:N` ``. A stamp written that way reports "0 citation(s)" — not a pass, a blind spot. Wrapping the same coordinates in backticks turned 0 into 8 graded citations on `settings.md`, and one of them was wrong.

### Code drift flagged, not patched

- `apps/desktop-tauri/src/state.rs:13` still says `.ozpkg` while every lane is `.kasirpkg`.
- `auth-license-placeholder` shows three groups in both locale files against the server's four.
- The desktop shell has no manual update check at all.

Commits: `571d1225a` (settings), `d3e5779a4` (first-day), `340f542b7` (setup-wizard), `785a22e72` (`.kasirpkg`), `7a4ab83f4` (card tender, four files).

## Batch 17 — the last two customer-doc pairs, and the end of the corpus

With this batch every page under `website/src/content/docs/{en,id}` has been audited at
least once since 2026-10-11 and carries both an `<!-- Audit stamp -->` and a
`> last audited` footer. Measured, not assumed: 20 pages per locale, identical stems,
20/20 `SF`.

| Document | Verdict | Defects | Commit |
|---|---|---|---|
| `en,id/welcome.md` | ACCURATE AFTER REPAIR | 3 major, 2 minor | `8dc9b27ea` |
| `en,id/docs-authoring.md` | ACCURATE | 0 | `206753702` |

### welcome.md — five claims, one never true

| Claim | Tree truth |
|---|---|
| "cards and e-wallets on the way" | `card` is already an ungated tender tab; only settlement is merchant-side. Now says so, matching the two `first-sale`/`first-day` pairs repaired in Batch 16 |
| hardware list promises NFC readers | no NFC driver in the HAL; NFC exists only as a feature entitlement |
| "paid plans add more locations" | false for Plus, which keeps 1 location and gains registers |
| "plus QRIS payments" | true of the dynamic form only — Free ships static QRIS |
| Warehouse workspace offered as a starting point | Premium-and-above; `allows_workspace_type` denies it below Premium and the wizard does not offer it |

The point worth keeping is the first table row's cause: the same sentence existed on four
pages in two locales, and Batch 16 repaired two of the four. A page that is not on the
current batch's list is not thereby correct — cross-page claims have to be swept, not
audited page by page.

### docs-authoring.md — 0 findings, and the checks it points at are real

This page was already stamped ACCURATE AFTER REPAIR in 2026-10-11. What it needed was
proof that the machinery it tells contributors to use is still wired: the six-label
`KINDS` map with `caution` aliased to warning, `rehypeMermaid` imported and run, the
`docs-flow` CSS selector, the worked diagram in `offline-mode`, the `doc parity` step in
`scripts/check.sh`, its `doc-parity` registration in `scripts/gates.json`, and the
`Website locale parity` CI step. All seven hold.

One thing measured here that matters for the whole audit: unlike several other gate
scripts, `website/scripts/check-doc-parity.py` parses under the system 3.9 interpreter, so
the command as written in the page works on this host. The 3.12 requirement is not
site-wide, which is why the earlier `python` → `python3.12` corrections were filed one
command at a time rather than as a sweep.

### Method note

Both `SYMBOL-GONE` findings in this batch came from citing a FILE PATH as if it were a
symbol: `serial_display.rs:6` pairs with the word `serial_display`, which is the filename,
not an identifier inside it. The checker looks for the identifier. The repair is always to
name a real item (`SerialCustomerDisplay`) rather than the module.

## Batch 18 — the last five unstamped files, and the one that must stay unstamped

A census of every tracked `.md` outside `docs/records/`, `docs/plans/` and
`docs/decisions/` came back with five files. Two of the five turned out not to be
stampable at all.

| Document | Verdict | Defects | Commit |
|---|---|---|---|
| `docs/guides/platform/windows-launch-test.md` | ACCURATE AFTER REPAIR | 1 minor, self-inflicted | `9ac05752c`, `b4c2c5524` |
| `.github/ISSUE_TEMPLATE/bug_report.md` | ACCURATE AFTER REPAIR | 2 minor | `493cd0c0a` |
| `assets/branding/*/hardware/README.md` (3) | REPAIRED, NOT STAMPED | 1 major, 1 minor | `6e8cb4809` |
| `DSH.md` | DELIBERATELY NOT STAMPED | 0 | — |

### The log directory: a repair that had to be repaired

The 2026-12-08 pass changed this guide's log path to `%APPDATA%\mu.kasir.app\logs\`
and its stamp certified it. That root is wrong: `app_log_dir()` resolves to
`%LOCALAPPDATA%`, and two in-repo sources say so in prose — the logging crate's module
doc and the technical README's logging section. The filename shape was wrong too: the
prefix is extended by the hourly rotation stamp, so the files are `kasirmu.YYYY-MM-DD-HH`
with no `.log` suffix.

Where the wrong root came from is the reusable part. `docs/plans/_done/done-todo-rebrand.md`
records the identifier rename as `%APPDATA%\com.ozpos.app\logs\` →
`%APPDATA%\mu.kasir.app\logs\`, carrying the wrong root forward while correcting the
identifier. A plan is not a reader — the same lesson §4 of `AGENTS.md` records for the
`KASIRMU_CLOUDFLARE_*` names. A repair that trusts the plan it is repairing reproduces
the plan's error with a fresh stamp on it.

### Generated documentation cannot be stamped

The three `hardware/README.md` files claimed the receipts and invoices are produced by
the app and that these PNGs are the artwork that goes on them. Nothing reads them: a
repo-wide search finds this README, the branding skill and the whitelabel ADR, and the
USB printer driver records logo upload among the ESC/POS commands it does not implement.

The first attempt stamped all three and cited the driver. That was wrong, and the file
that says so is `scripts/sync-branding.ps1`: it holds the README as a here-string and
rewrites any copy whose content differs from the template, reporting "had drifted from
the template - rewrote it". A stamp makes every copy permanently drifted, and the next
sync would delete it. So the repair went into the template and the copies were restored
to byte-identical output; the sentence is fixed where it is generated. The three files
carry no stamp by design — the column above is not an omission.

### DSH.md is not project documentation

Its own opening block says it describes the DSH code-mode tool contract rather than this
repository and "carries no docs-auditor stamp". Leaving it alone is the correct reading,
not a gap; a stamp there would assert an audit of a document about a different product.

### Method note

`check-audit-stamps.py` failed after the first commit of this batch because a new stamp
dated 2026-12-09 sat above a footer still reading `08-12-26`. The footer must move with
the stamp in the same commit, not in a follow-up — one round trip saved.

## Batch 19 — the code drifts this pass flagged, consolidated into the register

Every batch above that touched a claim the CODE contradicts ended with a "code drift flagged, not
patched" note. Those notes were scattered across fifteen sections, which makes them unreadable as a
backlog: a reader could not tell whether four or fourteen items were waiting. This batch consolidates
them into `docs/records/findings/audit-open-findings.md` as a dated entry, with the proving command
next to each item rather than a restatement of the claim.

The four that survived re-verification, and what makes each a code defect rather than a doc defect:

| Item | Where the code is wrong | Why it cannot be a doc fix |
|---|---|---|
| retired `.ozpkg` extension | `apps/desktop-tauri/src/state.rs:13`, a module doc | every lane is `.kasirpkg`; the docs already say so |
| licence placeholder one group short | `shared-ui/locales/shared.ftl:513` + `shared.id.ftl:469` | keys are minted as four groups of four (`apps/license-server/paddle_webhook.go:478-484`) |
| no manual update check | `apps/desktop-tauri/src` + `ui/src` (zero hits) | a control that does not exist is not a doc sentence |
| macOS 12 floor undeclared | `apps/desktop-tauri/tauri.conf.json` (no `minimumSystemVersion`) | the number lives in prose only; mobile does declare one |

**Fifteen notes, four items — and nothing was withdrawn for being untrue.** The scattered notes did
not hold thirteen findings the table lost. Two observations were written down twice, in Batch 15's
and Batch 16's notes: the macOS floor, and the missing update check. Re-deriving each with a command
merged them into rows 3 and 4 instead of leaving two near-duplicate paragraphs. The count fell
because the same fact was recorded more than once, which is the same failure as a sentence that
counts a file other lanes append to — the register only stays honest if each item appears once.

**The point of the batch** is not the four items. It is that flags accumulate as prose and prose
does not get closed. The register entry gives each one a command, so the next reader can tell in one
run whether it is still true, and the audit record can stop carrying a drifting list.

## Batch 20 — the licence server's deploy guide, and a checker that was grading half its inputs

Two documents, and one finding about the tooling itself.

**`apps/license-server/DEPLOY.md` — 4 findings, all repaired (`7ae032b44`, footer `3197f3f57`).**
The price table it tells an operator to paste into `MIDTRANS_PRICE_TIERS` still carried the
**superseded** Premium amounts (Rp 199.000 / Rp 2.000.000) in three places — the main block, the
bundle variant, and the go-live checklist that certifies the map. The canonical figures are
Rp 399.000 / Rp 3.999.000. This one matters more than a stale table usually would, because the
Snap charge amount is read FROM that map (`midtrans_checkout.go`), so the map is not documentation
of a price — it IS the price. The same reason made the bundle entry wrong in a different way: it
said Rp 74.000/mo while the pricing page ships Rp 75.000, so following the page would have charged a
figure the site does not display. The fourth: the SMTP sender default was named
`no-reply@ozpos.my.id` and the gate was described as failing fast when `OZ_SMTP_FROM` is unset. Both
halves were wrong — the default is `no-reply@kasir.mu`, and an unset value falls back to it and is
then probed, with only a permanent relay rejection fatal.

**`ops/packaging/mobile/README.md` — 4 findings, all repaired (`5d14e9a59`).** The Prerequisites
tables had not been re-derived since the toolchain moved: Rust 1.80+, JDK 17+, NDK 27.x, SDK 34+.
The workspace declares 1.88; CI pins JDK 21 and installs NDK 30.0.14904198; the committed scaffold
sets `compileSdk = 36`. What makes this a good example rather than a dull one is that the SAME FILE
already had the right versions in its CI and Troubleshooting sections — it was one document
disagreeing with itself, and the wrong half was the half a new contributor reads first. The env
examples also pointed `JAVA_HOME` at Android Studio's bundled JBR, which that file's own
troubleshooting row names as the thing that breaks Gradle.

**The tooling finding: `check-cite-lines.py` was grading less than half the corpus.** Its citation
pattern carried an explicit extension list — `rs ts tsx sql py mjs sh go css json ftl toml md` — and
a citation to a workflow, a Gradle file or a `.js`/`.astro` source matched nothing and was reported
as neither graded nor ungraded. `git grep` counted **251** such citations across the live docs.
Adding `yml yaml kts mts js astro` took the graded set from 160 to **411** citations and surfaced
exactly four findings: one genuinely stale coordinate (`docs/operations/agent-gates.md` pointed at
`dev-ci.yml:1718` for a `--shell desktop,tablet` invocation that moved to `:1735-1736`) and three
citations that were correct but carried no anchor symbol, so the checker had been borrowing a
neighbour and grading against the wrong one. All four reconciled in `4ebb9a3a1`.

The lesson is the reverse of the usual one about gates: a checker's silence is a claim, and this one
was silent about a whole class of citation for two months. It stayed cheap to widen only because the
corpus had been repaired first — run the same widening before a repair pass and the four findings
would have been forty, most of them noise, and the tool would have been turned off.

## Batch 21 — three claims that were true when written and had quietly expired

All three share one shape: a document asserted that something was NOT wired, and it has since
been wired. That direction is the dangerous one, because a reader trusts "not available yet" and
plans around it.

**`docs/guides/user/subscription-tiers.md` — 1 major (`cda661ea0`).** Its "three ways to get this
wrong" section said the per-feature grant wire field was not wired end to end: *"no build site
sets it"*, *"zero `Features:` assignments in `apps/license-server`"*, *"Authoring is explicitly
owed to D2"*. Phase D2 landed in `5627867b4` — the admin endpoint is registered at
`apps/license-server/main.go:428`, grants persist to `subscriptions.feature_grants` and re-sign on
the spot, and `featureGrantsForTenant` grafts them back at eleven build sites so a grant survives
a renewal. The item now says that, and says precisely what is still NOT authorable: the quota half,
rejected by name because the wire field is `map[string]bool`.
A near-miss worth recording: the same section's payload example (`plan: plus` with
`supports_analytics: true`) looks like drift — Plus does not include analytics — but the precedence
table one line below says `true` grants **beyond tier**. That example is the feature working. It
was nearly "repaired" into a wrong answer.

**`docs/guides/platform/android-install-test.md` — 1 major (`5258c7448`).** The Windows setup block
still set `JAVA_HOME` to Android Studio's bundled JBR, which `apps/mobile-tauri/AGENTS.md:62-67`
names as the single most common way to break a build (the JBR tracks JDK 25; every Gradle
invocation dies during configuration on it). The file's own 2026-12-08 stamp claimed it had
"aligned every NDK/JDK occurrence to CI" — it had aligned every occurrence of the STRINGS "NDK
27.x" and "JDK 17", and this line names neither. **Grep for the variable, not for the value.**

**`docs/guides/developer/api-reference.md` — 1 major (`4cbaa5225`).** The page states its own
correctness as an arithmetic identity and invites the reader to check it: *"after each repair it
either still closes, or it tells you the arithmetic was never checked."* It read
`547 − 93 = 454`. Live: **527 documented = 527 registered**, because both buckets that made up the
93 reached zero on 2026-10-27 (86 listed-but-unregistered, 7 listed-but-not-commands — the seven
having moved to a non-command table). The identity did exactly what it was written to do and
reported itself broken; it is now restated at the live numbers with both re-derivation commands
named.

**Also in this batch, a host fact promoted from a footnote to the corpus:** bare `python` does not
exist on this macOS host and `/usr/bin/python3` is 3.9.6, which cannot parse several gate scripts.
Four skills and the api-reference page were still telling the reader to run `python
scripts/...`; the live command lines now say `python3.12` (the 136 remaining occurrences are in
`docs/records/`, `docs/plans/` and `.agents/archived/` — dated records, left as written).

## Batch 22 — the endpoint map twice, and three pages describing a CI shape that moved

Four repairs, all of them the same failure mode in different clothes: a sentence that was TRUE
when someone wrote it and had not been re-derived since. None of these documents was wrong about
its subject; each was wrong about a neighbour it names.

**`docs/guides/developer/EXTENDING.md` — 1 major, 1 minor (`1aea564f7`).** §3.2's endpoint table
had no row for any of the three ADR-66 topology routes, though all three are live in the router
and all three are declared in `crates/kasirmu-api/src/spec/paths.rs`. Found by the check the
section itself recommends — diffing `grep -oE '"/api/[^"]+"' crates/kasirmu-api/src/lib.rs`
against the table's rows — which is worth naming as a pattern: the cheap re-derivation command was
already written down next to the claim it would have falsified. This is the **second** occurrence
of the class in that section (the `memos` routes drifted the same way in 2026-09), so the note
under the table now records the repeat instead of the single incident. The three rows were written
from the handlers rather than from the spec, which is how the gates came out right: Pro+ via
`check_tenant_multi_store_eligibility`, a 503 kill switch, shadow mode returning an empty pull
list rather than an error, and a 409 that carries `current_revision`.
Minor: §2.1 named `https://license.ozpos.my.id` as THE production origin. `LICENSE_API_URL` is
`https://license.kasir.mu`; both names answer (probed this pass — HTTP 200 on `/api/v1/health` for
each), and the runbook already calls one canonical and the other an alias. A page that names the
retired name as canonical is a page that will send a new integration at the name that eventually
stops.

**`crates/kasirmu-api/README.md` — 1 major (`32a71494d`).** The same three missing routes, in the
crate's own README, which is the copy a contributor reads first. The arithmetic is now stated by
counting: **30 `route()` literals**, four of which carry two methods, so the table must hold 34
rows — it held 31. This is the useful half of the finding: the page already had a counting check,
it had simply been satisfied against the pre-topology tree. Two prose tables in one repository,
both maintained by hand, both missing the same three routes, is the argument for counting rather
than reading.

**`docs/guides/developer/QUICKSTART.md` — 1 major, 1 minor (`c0367e1f3`).** The CI section said
*"CI's `cargo-check` job runs fmt → check, and that is all. Its two steps are `Cargo fmt check`
then `Cargo check workspace`."* That described the workflow accurately until `7d0bcc41f`
(2026-09-24) split `static-gates` into parallel jobs and pulled `cargo fmt` out into its own
`rust-fmt` job — seventeen days before this page was stamped ACCURATE. A first contributor
diagnosing a red PR from this page would look in the wrong job. Rewritten as a three-job table
with display names and exact commands, plus a note naming the split commit.
Minor: *"Formatting is still enforced — check-only, and after the commit. `cargo fmt --all --
--check` runs in CI, in `pre-push`, …"* overstated the push half. In `scripts/run-pre-push.py`
the workspace-wide check is **advisory** (`ADVISORY_FMT_LABEL`), reported and never counted; the
enforcing copy is the diff-scoped `rustfmt --check --edition 2024`. `AGENTS.md` §5.2 already said
this correctly, so two documents disagreed and the page lost.

**`docs/guides/platform/linux-launch-test.md` — 1 major, 1 minor (`5a40f5d37`).** §Log Capture
opened with *"Tauri logs output to `stderr` by default. Capture it on launch: `./kasirmu-app 2>
launch-log.txt`."* Wrong in both eras it could describe: since 2026-09-29 the desktop shell writes
a rolling file sink at `app_log_dir()` — `~/.local/share/mu.kasir.app/logs/` on Linux, hourly
`kasirmu.YYYY-MM-DD-HH`, 30 days kept — and before that it called `try_init`, which writes to
**stdout**, so `2>` captured nothing then either. This is the same defect as
`windows-launch-test.md`'s wrong root, corrected on 2026-12-08: the two twins failed
independently, in the same section, on the same question. A launch-test guide that sends an
operator to an empty file is worse than one with no log section, because the empty file reads as
evidence that the app logged nothing.
Minor: §Test Data Seeding contradicted itself inside one blockquote — nine lines after declaring
"there is no `seed` subcommand … the verb for Option B is `init-db`", it listed "and `seed` for
default settings and feature flags (`cli.rs:39`)", citing a `#[derive]` attribute line. Measured:
`Migrate` (`:42`), `InitDb` (`:44`), nothing named `seed`. Corrected, and the contradiction is
named rather than silently deleted, because that whole section is a chain of dated corrections and
a quiet edit would hide how the error survived two passes.

### What these four share

Every one of them is a claim about a **neighbour** rather than about the page's own subject: which
job runs which command, which directory holds the log, which routes exist in a table three
sections away, which CLI verb the other option uses. The page's own prose was right each time.
That is the shape that survives an audit focused on the subject — and it is why the cheap
re-derivation commands matter more than another careful reading: `grep -c` for a job list, `ls`
for a log directory, a route-literal diff for an endpoint map.

## Batch 23 — the containment step an operator would run at 03:00, and two documents that needed nothing

**`docs/security/INCIDENT_RESPONSE.md` — 1 major, 2 minor (`d77675609`, +40/−7).** The one page in
this corpus where a wrong instruction has a real-world cost, and the wrong instruction was the
first containment step.

§5.1 said: *"Revoke all API keys for the affected tenant(s) via license server
`POST /api/v1/license/status` with `revoke: true`."* That endpoint cannot do it, for two
independent reasons, and both are visible in one file. It authenticates with the **tenant's own**
`Authorization: Bearer <api_key>` (`apps/license-server/status.go:52`), which is the credential an
incident is trying to retire — so an operator without it cannot call it, and an attacker holding
it can. And its `revoke: true` arm stamps `revoked_at` on the single machine whose `machine_id`
the body names (`apps/license-server/status.go:129`): a self-service device deactivation, not
tenant-wide revocation. It returns success either way. A responder who ran it during a P1 would
read `{"status": "..."}` and conclude containment had begun.

The step now names the routes that do the job — `POST /api/v1/admin/tenants/{id}/revoke`
(`handleAdminRevoke`, `apps/license-server/admin_dashboard.go:347`) and, for one stolen device,
`POST /api/v1/admin/tenants/{id}/devices/{deviceId}/revoke` (`handleAdminRevokeDevice`,
`apps/license-server/admin_tenant_lifecycle.go:384`), both behind `adminAuth`
(`apps/license-server/admin_dashboard.go:64`) — and keeps the old call, named as a trap rather
than deleted. Deleting it would leave the next reader to rediscover it by its plausible-sounding
name; naming it is what stops the second reading.

Step 5 changed too: *"Generate new API keys and distribute out-of-band"* described something
nobody can do. The stored key is a bcrypt hash (`verifyAPIKey`,
`apps/license-server/activate.go:459`) and the plaintext exists only in the activation response at
mint time, so rotation runs through the tenant's recovery code (`rotateAPIKey`,
`apps/license-server/activate.go:328`), throttled to one per tenant per 24 h. The step now says
what a responder can actually drive.

Two minors. Three PCI-checklist citations were stale, and the `cargo audit` pair cited a blank
line (`:89`) and a table separator (`:136`) where the rows really sit at `:95` and `:142`; the
10.7.1 reference (`:111`, twice) is at `:117`, and none of them carried the `docs/security/`
directory. And §4.7 Closure step 3 archived the incident report into `docs/incidents/` — a
directory that does not exist — with no warning, while §4.2 step 5 prescribes the same directory
and marks it ⚠️ missing. **The warning was written once and not carried to the step a responder
reaches after the incident**, which is the same failure as a deferral note ageing into a false
alarm: a caveat has to travel with the claim, not sit next to one instance of it.

**`docs/guides/product/WHITEPAPER.md` — 0 findings, stamped (`f1120acb7`).** Re-derived rather
than inherited, because a whitepaper is the one document its readers will never check. All the
technical half holds: 18 crates under `crates/` plus the workspace's own `foundation` and
`qris-core`, five `platform-*`, fourteen `modules-*`; `kasirmu-media` exists and is still wired to
nothing outside itself; six `#[async_trait]` HAL traits plus `DriverRegistry`; minSdk 26 twice; the
Redis sentence falsifiable down to `apps/cloud-server/Cargo.toml:50` and still true, with a real
`ConnectionManager`/`SETEX` client in `apps/cloud-server/src/redis_backend.rs`; and no
`apps/*/gen/apple` directory and no iOS workflow, exactly as the iOS sentence says.

One near-miss worth recording: `foundation` reads like a crate only an ADR proposes — ADR-67 D3
names `foundation/src/topology.rs` as a future home that does not exist — and the temptation was to
strike it from the exception list. It is real (`foundation/Cargo.toml:2`, listed as a workspace
member). One `grep` settled it; "repairing" it would have deleted a true sentence. **That is now
the second near-miss this campaign has recorded in the same direction** — the first was the feature
grant that grants *beyond* tier. Both were caught by re-deriving before editing, which remains the
only defence against a plausible correction.

### What Batch 22 and 23 have in common

Batch 22's four findings were all claims about a neighbour. Batch 23's major is the same shape in
its most expensive form: the neighbour was a *different endpoint with a similar name*, and the
document was right about the licence server's existence while wrong about which of its routes
revokes a tenant. Neither the 2026-09-29 structural pass nor the 2026-10-11 full read caught it,
because both asked whether the licence server exists and whether the contact block was stale —
questions the answer "yes, and no" satisfies. The question that finds this class is not *does the
system have X* but *what exactly does the command you just told me to type do*.

## Batch 24 — the runbook's monitoring half holds; one census in it does not

Target: `docs/operations/runbook.md`, 1,868 lines, four prior stamps, the most-cited document in
the tree. Committed `bbabd52d9`.

The pass was scoped on purpose. Sections 1–2, 7, 8 and 11.4 were re-derived from source; the file
got a stamp that lists what was NOT re-measured, because a 1,868-line operator document cannot
honestly be certified in one sitting and a vague stamp is worse than a narrow one.

**What survived scrutiny.** Thirteen §2 metric names all resolve in `apps/cloud-server/src`; the
four rate-limit buckets match `rate_limit.rs:17-20`; `/health`, `/api/health` and
`/api/v1/health` are all routed and the compose healthcheck curls the third; `RETENTION_DAYS` is
90 (`apps/cloud-server/src/prune.rs:20`); the compose service is `pos-cloud-server` with no
`container_name`; the log cap is `10m × 5` per service, which is the "50 MB" the §7 heading
means; `CandidateVerdict` still has its four variants with spelled-out wire names.

**The defect, and why four stamps missed it.** §10.2 described the four one-shot migrations in
one sentence, and two of the four descriptions were wrong:

- "`20260906` renames six tables" — it performs six *renames*: two tables (`store_profiles`,
  `user_store_access`) and four columns.
- "`20260911`/`20260913` drop and recreate `memos`/`memo_recipients`" — the pairing is backwards.
  `20260911` rebuilds **both** tables; `20260913` rebuilds `memos` a second time to drop its
  `location_id`, which is the "successor drops it" the table row above asserts.

This is the class the citation checker cannot see. The file grades 63/63 with 0 drifted and 28
explicit suppressions — every coordinate is on the right line — and a wrong COUNT passes all of
it. Four previous stamps verified the coordinates, which were never the problem.

**Lesson.** For an enumerated claim ("six tables", "four migrations", "two paths"), the check is
not the citation, it is the enumeration: run the `grep` that produces the number and compare it
to the word. The runbook's §10.2 heading counts four and is right; its prose counted renames as
tables and is corrected.

## Batch 25 — two READMEs whose "Status" and driver tables had drifted in opposite directions

Targets: `crates/kasirmu-payment/README.md` and `crates/kasirmu-hal/README.md`. Commits
`582616556`, `f6bd7a2fd`, `2b410f983`.

**Payment README — a true sentence that had stopped being the right reading.** It said "EMV
terminal adapter not yet implemented", and the previous stamp verified it and passed, because it
is true of that crate: there is no `drivers/edc.rs` in `kasirmu-payment`. What the page never
said is where the device class went. Since `ad908e96` the EDC trait and drivers live in
`kasirmu-hal` (`kasirmu_hal::EdcTerminal`, `kasirmu_hal::drivers::edc`), the shells resolve a
terminal from the HAL registry, and they **fail closed** when none is configured — which replaced
an armed `MockEdcTerminal` that could report an approval with no terminal present. A reader of the
README concluded "no card-present support"; the truth is "the support exists and refuses", and the
difference is the direction the old sentence hid.

The same page also omitted the crate's most load-bearing caveat, which `src/lib.rs` states in as
many words: nothing in `apps/*-tauri` constructs a `PaymentRequest` or calls `authorize`, so a
defect in this crate is latent rather than a live money-path outage. Both facts are now in the
README, with the module doc's authorship of them named.

Minor, same file: the test count had been replaced 136 → 187 by the previous pass and is 192 now
(138 + 54). The number is now two dated readings beside the re-derive command.

**HAL README — a missing row, which no citation check can find.** The 2026-10-11 pass reported 0
findings and verified 26 paths, and every one of those 26 still resolves. The gap was a path the
page did not name: `drivers/bt_android_printer.rs` is real (ESC/POS over an Android
`BluetoothSocket`), is wired in production from `bootstrap.rs:354` through
`register_bt_android_printer` (`registry.rs:497`), and appeared nowhere in the page. Added with
its `cfg` scope stated, `transport` now names `bt_android` and `apk_signature`, and the
id-contract paragraph gained the third case it lacked — a MAC address, because Android has no
`/dev/rfcomm*`.

**Method note.** The missing row was found by diffing `ls drivers/*.rs` against the table, not by
checking the table's own citations. A path verifier grades what a page CLAIMS; it is silent about
what the page omits. That is the second omission-shaped finding this campaign has had in three
rounds, after the expired "not wired" trio.

**Filed, not fixed** (`2b410f983`): `crates/kasirmu-hal/src/transport/bt_android.rs` carries a
double-encoded UTF-8 em dash on its first `//!` line. Cosmetic, invisible to every gate, and
un-type-checkable off an Android host — so it goes to the open-findings register rather than into
a code edit from this lane.

## Batch 26 — the cite gate could not see 32 pages, and the crate README it was hiding

Commits `c8512fb38`, `fbe9d47cc`.

**The gate's scope was the finding.** `check-cite-lines.py` built its corpus from
`LIVE_ROOTS` (six root files) plus `LIVE_DIRS` (`docs/architecture`, `docs/security`,
`docs/operations`, `docs/guides`). Every per-crate and per-module README — 32 tracked pages under
`crates/`, `modules/`, `platform/`, `foundation/` and `apps/` — was outside it, so 42 citations in
the pages a contributor reads FIRST were graded by nothing. A `--file` run on one of them reported
"0 citation(s)", which reads like a pass and was a blind spot: the same failure the extension list
had in Batch 20, one level up. Widened to those five directories; graded set 385 → **427**,
still 0 drifted, self-test 8/8.

**What the widened gate found, in order of seriousness:**

- `crates/kasirmu-core/README.md` — the module table was missing `receivable`, a declared module
  (`src/lib.rs:197`) holding the whole Piutang / Kasbon domain (`Receivable` `:91`,
  `ReceivablePayment` `:152`, `ReceivableStatus` `:24`, `NewReceivable` `:175`,
  `ReceivableAgingReport` `:237`), while its mirror `payable` had a row. The page's own two-count
  paragraph could not catch this: it reconciles ROWS against `pub mod` lines, and both sides had
  drifted together, so 72/74 and 73/75 both "balanced". **A self-consistent identity is not a
  correct one** — the identity checks the page against itself, not against the tree.
  Fixed: row added, heading 72 → 73, rows 74 → 75, `#[cfg` citation `lib.rs:289` → `:291`.
  Same page, minor: the integration-suite count 25 → 26 (`query_plan_probe`, added by
  `f49038c50`, asserts a query plan and so fails on a table scan rather than on a wrong value).
- `apps/desktop-tauri/README.md` — the `barcode:scanned`/`barcode:error` emit was cited at
  `crates/kasirmu-bridge/src/hardware.rs:1009`/`:1011`/`:982`/`:1016`; `:1009` is now
  `pub fn ids_for_mode`. Real emits: `:1163`, `:1168`, scanner-error arm `:1134`. The 2026-10-19
  pass had re-measured these very coordinates and still cited the wrong lines.
- `modules/sales/README.md` and `modules/settings/README.md` — **false DRIFTED**, both. The
  coordinates (`platform/startup/src/lib.rs:129` and `:127`) are exactly right
  (`k.register(Box::new(modules_sales::SalesModule::new()))?` and the settings twin). The lines were
  unanchored, so the checker graded `:129` against `init_module_system` (which lives at `:122`) and
  `:127` against `SettingsRepository` (not in that file at all). Fixed by naming the registered
  symbol on the line. Third occurrence of this shape in the campaign — a correct number graded
  against a neighbour's symbol reads exactly like a stale citation and is not one.
- `modules/settings/README.md`, one real minor: the MSL-5 paragraph's published self-check
  (`git grep -n "SettingsService" -- .`) now returns nothing outside the crate, so a reader takes
  the sentence as wrong. Measured and stated: `SettingsRepository` has exactly one hit outside the
  crate and it is a doc comment (`crates/kasirmu-core/src/db/mod.rs:210`); `SettingsService` has
  none.
- `apps/license-server/DEPLOY.md` — the healthcheck citation was correct but unanchored
  (`apps/unified/healthcheck.sh:62`/`:100`); the shell line is now quoted on the citation line.

**Method note.** Two of the four findings were false alarms and both were of the same kind, which
means the anchoring rule needs saying once more in the skill: a citation is graded against the
nearest backticked token ON ITS OWN LINE, so a line that names a function *near* the coordinate but
not *at* it will fail while being right. Naming the symbol the coordinate points at is not
decoration — it is the assertion.

## Batch 27 — the module corpus closes: two repairs, twelve re-verified

Commits `4e06f7f0a`, `d8768dd17`, `fca75b735`.

The fourteen `modules/*/README.md` pages are the last per-crate surface in the repo, and the
first batch the widened cite gate could actually see. Twelve of them were stamped 2026-10-11 and
had never been re-read since the module system stopped moving. Two had drifted; ten had not.

**Repaired (2).**

- `modules/loyalty/README.md` — the lifecycle paragraph cited `lib.rs:98-118` for the three stub
  hooks. Measured at HEAD, `on_load` opens at `modules/loyalty/src/lib.rs:109`, `on_start` at
  `:118`, `on_stop` at `:126`, closing at `:129`. The old range began five lines early (on
  `dependencies()`'s value line) and stopped one line *inside* `on_start`, so `on_stop` sat
  outside its own citation. Each hook is now cited on its own line. Deliberately left alone:
  the `src/lib.rs:98` citation for `dependencies()`, which is the value line of a function
  opening at `:94` — the 2026-10-11 stamp recorded that choice and it still resolves.
- `modules/tax/README.md` — the locale bullet pointed at `shared-ui/locales/*/tax.ftl`. There
  is no per-locale subdirectory: the tree is flat and the Indonesian twin is
  `shared-ui/locales/tax.id.ftl` beside the English file. A reader following the glob found
  nothing.

**Re-verified with no repair (10):** `crm`, `currency`, `inventory`, `kitchen`, `promotions`,
`purchasing`, `reporting`, `staff`, `terminal`, `giftcards`. Each got a dated section naming what
was re-derived and what was not measured, rather than a bare stamp.

**A machine check worth keeping.** Every Module Info table in the corpus was compared to the
`manifest.json` beside it, field by field: id, version, dependencies, permissions. All fourteen
agree. That is the cheapest possible check on these pages and it catches the failure mode this
campaign has recorded repeatedly — a page and its manifest drifting apart — so it belongs in the
gate, not in a reviewer's head. What it does NOT catch is a table that agrees with a manifest
which itself describes the wrong thing; that needs a reader.

**Three citation-anchoring failures, all mine, all in the new text.** Writing the stamps produced
`SYMBOL-GONE` on `modules/crm/README.md` (the citation line carried `CrmService`, which is not in
`repository.rs`) and on `modules/purchasing/README.md` (the line named no symbol at all — the
test's name sat on the previous line). Both were correct coordinates graded against a neighbour's
symbol, the same shape as Batch 26's two false alarms. Fixed by moving the citation onto its own
line with its own symbol. Fourth and fifth occurrence this campaign: the rule is not "cite the
line", it is "cite the line and name what is on it".

**Also verified, corpus-wide, in passing:** the three modules that carry
`tests/boundary_contract.rs` are exactly `inventory`, `sales` and `tax` — every other module page
that says it has none is telling the truth; `KdsFeatureGuard`
(`crates/kasirmu-core/src/features.rs:606`) fails closed by renaming `kds_orders` out from under
itself in test; the `report_sales` projection really is gone from the tree in both directions,
with the aggregates served from `crates/kasirmu-core/src/db/reports/revenue.rs:326` instead; and
of the 510 commands registered in `apps/desktop-tauri/src/lib.rs`, every staff CRUD command is the
session-scoped spelling, so `modules/staff/README.md`'s "legacy CRUD is disabled and unregistered"
claim still holds.

## Repairs, per file

`git show --stat 05833cfe4` is the authoritative list; the shape is 30 files, +135/−132.
Largest: `ios-install-test.md` (25), `ios-build-guide.md` (23), `android-install-test.md` (22),
`agent-gates.md` (18), `ci-pipeline.md` (18), `dev-checklist.md` (16). Two files carried no
footer and gained one (`how-to-tell-a-gate-can-fail.md`, `matrix-timing.md`); the other 28
had their footer re-dated to `08-12-26`.

## Verification

All eleven docs gates exit 0 after the repairs:

`check-orphans` (0/0/0) · `check-dead-refs` (0 unresolved references in 13 live docs; 0 stale
package names in live docs; 1 stale name kept as a record under a supersession stamp) ·
`check-audit-stamps` (no footer under-reports its own audit; every audit record has a footer) ·
`check-cite-lines` (no graded citation on the wrong line; 4 ungraded, 72 pragma-suppressed) ·
`check-nav-paths` · `check-api-surface` (0 listed-not-defined, 0 registered-not-listed) ·
`check-gate-runners` · `check-env-docs` (38/38 code-read variables named) · `check-ci-claims`
(0 findings, 24 live jobs / 5 workflows) · `check-adr-status` (0 drift) · `check-site-links`
(68 docs); plus `scripts/verify-agents-mirrors.py`, `scripts/verify-root-policy.py`, the
records-index generator and `skill-drift-guard` `detect.sh` (0 findings).

Two corrections against an earlier draft of this section, both found by re-running the gates
instead of trusting the draft:

1. **It claimed twelve gates and named `check-docs-budget`.** No such checker exists —
   `.agents/skills/docs-auditor/scripts/` holds eleven `check-*.py` files plus
   `apply-record-footers.py`. `check-docs-budget.py` is *proposed* in
   `docs/plans/_active/plan-docs-system-and-budget.md` (`:152`, ticked there as written) and was
   never landed. A gate that is not on disk cannot have been run, and a green line naming it is
   worse than no line.
2. **`check-dead-refs` was red when the draft was written**, on `todo.md:538`: the sentence
   recorded that `fa5927e98` "updated `docs/plans/_active/plan-next-30-days.md`", but
   `b26ee7168` had since archived that file to `docs/plans/_done/done-plan-next-30-days.md`.
   The sentence was true when written and the path had gone stale, so it was repointed rather
   than deleted — the record now names the current home and says where the file lived at the
   time. Same shape as the `notes.md` correction already in that file: keep the history, fix
   the pointer.

## Lessons (each cost a round trip; all three are cheap to avoid next time)

1. **A footer is a claim, not a certificate.** The android guide's same-day stamp certified
   eleven coordinates and five were wrong. Re-measure before trusting a stamp.
2. **Never blind-replace a string across a document that records its own history.** A
   `s.replace("grep ozpos", "grep mu.kasir.mobile")` over `android-install-test.md` rewrote
   four occurrences — three live commands (correct) and one inside the file's own audit stamp,
   where the phrase is *history*. Reverted the stamp occurrence; the lesson is that the
   historical occurrence is the one that reads as a bug in the diff and is not one.
3. **`check-cite-lines.py` grades a symbol, not a line number.** Two citations that pointed at
   exactly the right line were reported as DRIFT because the nearest backticked symbol on the
   doc line resolved elsewhere. The repair is to name the real symbol beside the citation
   (or to cite the line that carries it) — never to move a correct number to silence a tool.

4. **A slicing repair can delete the document it is repairing.** Rebuilding the pilot playbook's
   stamp with `s[:start] + new`, where `new` ended at the stamp's closing `-->`, silently dropped
   every line after the stamp — 61 of its 92 lines. It was caught only because the next read of the
   body came back empty. Recovery was `git show HEAD:<path>` plus re-applying the four body edits.
   Check `wc -l` after any index-slice rewrite, and prefer a `str.replace` on an anchor asserted
   unique over index arithmetic.


> last audited 08-12-26 by docs-auditor

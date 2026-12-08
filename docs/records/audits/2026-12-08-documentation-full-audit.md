# Documentation Full Audit — 2026-12-08

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR · Branch 0.0.42. Scope: 34 LIVE docs across the root, docs/architecture, docs/guides/{developer,platform,product}, docs/operations and docs/security. Method: SIX parallel audit subagents (root, architecture/security, developer guides, gates/CI, platform/user guides, deployment) proposed findings; EVERY finding was re-derived against the tree by the lead before any edit (no finding was repaired from a subagent's word alone); repairs landed in two commits — `05833cfe4` (30 files) and `d3b84670c` (4 files + this record) — and the eleven docs gates then ran green. Corrected 2026-12-08 during the same pass: this stamp first said "four" subagents and "twelve" gates; there were six and there are eleven. -->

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

> last audited 08-12-26 by docs-auditor

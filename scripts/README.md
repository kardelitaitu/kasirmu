# `scripts/` — repository tooling index

This directory holds the repository's gate scripts, generators, release helpers, and
developer utilities. It is **flat by design at the top level** (see "Layout" below): the
file name prefix tells you what a script is for.

## Start here — the entry points

| Script | What it does |
|---|---|
| `check.sh` | The FULL local gate matrix (`bash scripts/check.sh`). Run from the repo root. |
| `check.ps1` | Windows mirror of the dev gate (`scripts\check.ps1`). |
| `run-pre-push.py` | Parallel local pre-push orchestrator (`.githooks/pre-push` calls this only). |
| `run-e2e.mjs` | Unified E2E test runner (Docker → Vite → Playwright → cleanup). |
| `check-ui.mjs` | Unified UI validation runner (`ui/`'s `npm run check:all`). |
| `gates.json` | Single source of truth for gate IDs, labels, runners and CI jobs. |
| `verify-selftests-wired.py` | Fails when a checker's `--self-test` is invoked by no runner. |
| `census-checker-contracts.py` | Census of checkers' self-test/ladder/root/wired contract. |
| `verify-selftest-sweep.py` | Runs every checker's self-test in one roster. |

## How to run a script

Run from the repo root. Python gates need the interpreter resolved by `python-env.sh`
(`python3.12` on this host); the matrix resolves it once and exports it.

```bash
bash scripts/check.sh                      # all local gates
python3.12 scripts/verify-root-policy.py   # one gate
node scripts/check-ui.mjs                  # UI gates
python3 scripts/verify-selftests-wired.py  # self-test wiring
```

Most `verify-*` / `check-*` / `classify-*` / `census-*` scripts accept `--self-test` or
have a sibling self-test. `scripts/gates.json` is the roster the runners and CI agree on;
`python3 scripts/verify-ci-docs-drift.py` checks that agreement.

## Script families (by filename prefix)

### Checks (`check-*`, 45 files)

Fast content/consistency gates run by `check.sh`, CI, or the hooks. Each one is
self-describing; run with `--self-test` where declared.

- `check-api-drift-table.py`, `check-api-drift-table.py` — numbers in the API reference equal today's measurement
- `check-auditor-selftests.sh` — run the docs-auditor checkers' own self-tests
- `check-bundle.mjs` — compressed bundle budgets
- `check-chokepoints.py` — companions a shared-surface change must carry
- `check-ci-python-pin.mjs` — grade CI Python invocations pinned to a version
- `check-citation-drift.mjs` — citation shape in comments and docs
- `check-client-type-drift.py` — UI client types against their source of truth
- `check-comment-citations.mjs`, `check-comment-script-names.mjs` — comment/doc citation discipline
- `check-dead-controls.py` — `<button>`/`<Button>` with no handler of its own
- `check-debt-ledger.py` — debt ledger entries vs closing commits
- `check-docs-budget.py` — docs budget rules B1/B3
- `check-entry-point-guard.mjs` — `.mjs` entry-point invariants
- `check-fixture-ftl-keys.py` — fixture Fluent keys that exist in no bundle
- `check-font-bundle.mjs`, `check-font-claims.mjs` — font artifact claims
- `check-ftl-attrs.py` — messages asked for an attribute they do not define
- `check-gate-runners.py` — `gates.json` vs the runners it names
- `check-hardcoded-copy.py` — hardcoded English copy in UI
- `check-l10n-test-maps.py` — vitest l10n stub key maps
- `check-mapper-alignment.py` — positional row mappers vs SELECT order
- `check-merged-lines.py` — two statements merged onto one generated line
- `check-mojibake.py` — double-encoded UTF-8
- `check-orphan-prototype-files.py` — tracked prototype files nothing references
- `check-page-headings.py` — every registered page renders an h1
- `check-pipeline-verdicts.py` — exit code from the wrong command
- `check-query-plans.py` — query-plan regression probe (QP-01)
- `check-raw-key-assertions.py` — tests asserting on translation keys
- `check-rbac-citations.py` — permission inventory vs role presets
- `check-reentry-guards.py` — write handlers guarded only by state
- `check-register-hygiene.py` — round-log hygiene
- `check-release-version.mjs` — release tag/version consistency
- `check-replay-fork.py` — tablet shell re-implementing bridge rules
- `check-rust-doc-paths.py` — repo paths in Rust doc comments must exist
- `check-scratch-leaks.py` — scratch-directory leaks
- `check-server-origins.mjs` — CSP connect-src host admission
- `check-state-closure-after-await.py` — stale-closure state replacement
- `check-testid.mjs` — data-testid compliance
- `check-tz-invariance.py` — anchor test under several host timezones
- `check-unified-routes.mjs` — licence-server routes vs Caddy carve-outs
- `check-updater-compat.mjs` — updater client compatibility
- `check-write-transactions.py` — SQL writes through the transaction door
- `check.ps1`, `check.sh`, `check-ui.mjs` — the runners (see "Start here")

### Verifications (`verify-*`, 52 files)

Exhaustive gates: audits, parity checks, boundary checks, and file-truth gates.

- `verify-agents-mirrors.py` — AGENTS.md mirrors stay in sync
- `verify-architecture-boundaries.py` — Cargo and frontend architecture boundaries
- `verify-bundle-parity.py` — missing-translation regressions
- `verify-ci-docs-drift.py` — CI pipeline docs vs live workflows/runners
- `verify-commit-subjects.py` — conventional-commit subject rules
- `verify-component-docs.py` — every workspace component carries a README
- `verify-core-size.py` — `kasirmu-core` production line ceiling
- `verify-coverage-floors.py` — crate coverage floors
- `verify-debt-markers.py` — debt markers resolve to live definitions
- `verify-deployment.py` — live unified deployment serves ADR #54
- `verify-doc-uniqueness.py` — duplicate documents
- `verify-docker-all.sh`, `verify-docker-digests.sh`, `verify-docker-persistence.sh` — Docker sector gates
- `verify-dockerfile-workspace.py` — Dockerfile cache-priming covers workspace members
- `verify-exhaustive-deps.py` — react-hooks/exhaustive-deps ratchet
- `verify-feature-registry.py` — feature key drift
- `verify-flaky-quarantine.py` — flaky quarantine enforcement
- `verify-fluent-dynamic-families.py` — dynamic Fluent ids exist in bundles
- `verify-ftl-orphans.py` — Fluent keys nothing references
- `verify-gate-completeness.py` — gate steps claimed by a roster row
- `verify-invoke-parity.py` — IPC session-token payload parity
- `verify-ipc-parity.py` — IPC registration parity
- `verify-migration-column-types.py` — no float money columns
- `verify-namespace-governance.py` — namespace governance rules
- `verify-no-hardcoded-money-format.py` — no hardcoded exp-2 money formatting
- `verify-no-raw-params.sh` — raw params guard
- `verify-pg-tests-ran.py` — Postgres cases actually executed
- `verify-plugin-guide-parity.py` — plugin guide vs code
- `verify-ps-syntax.py` — PowerShell syntax without running
- `verify-quota-coverage.sh` — quota coverage regression guard
- `verify-release-workflow.py` — release workflow static validation
- `verify-root-policy.py` — repo root regrowth gate (P8)
- `verify-runner-claims.py` — prose claiming CI enforcement
- `verify-runner-commands.py` — runner-named scripts exist
- `verify-scoped-authorization.sh`, `verify-scoped-coverage.sh`, `verify-scoped-reads.py` — scoped access gates
- `verify-selftest-sweep.py`, `verify-selftests-wired.py` — self-test coverage
- `verify-settled-read-copies.py` — settled-read verdict implementation
- `verify-shell-registration.py`, `verify-shell-syntax.py` — shell registration and syntax
- `verify-status-fallbacks.py` — status mappers must not fall back to a concrete state
- `verify-test-shadow-copies.py` — test files shadowing production code
- `verify-topology-parity.py` — topology semantic contract
- `verify-ui-coverage-floors.py` — UI coverage floors
- `verify-unsafe-safety.py` — `unsafe` construct `// SAFETY:` justification
- `verify-updater-signature.mjs` — updater signature verification
- `verify-website-assets.py` — website asset drift
- `verify-windows-config.py` — Windows release config drift
- `verify-workflow-syntax.py` — live workflow YAML parseable

### Tests (`test-*`, 15 files)

Self-tests/regression tests for the tooling itself.

- `test-cbm-hook.sh`, `test-ci-routing.sh`, `test-eol-guard.sh`, `test-lint-i18n.sh`,
  `test-no-raw-params.sh`, `test-records-index-escaping.sh`, `test-replay-fork.py`,
  `test-runner-labels.py`, `test-tdd.sh`, `test-typecheck-gate.sh`,
  `test-typecheck-tripwire.sh`, `test-ui-changed.sh`, `test-wal-dirty-shutdown.py`,
  `test-wtree-guard.sh`, `test-changed.sh`

### Census / classify

- `census-checker-contracts.py`, `census-orphan-modules.py`, `census-sync-ingest-admits.py`
- `classify-finding-reachability.py`

### Generators (`generate-*`, `gen-summary.py`, `build-*`, `bump-*`, `stats.*`)

- `generate-android-manifest.mjs`, `generate-latest-json.mjs`, `generate-license-keys.{sh,ps1}`,
  `generate-local-api-key.bat`, `generate-ownership-map.mjs`, `generate-pg-migration.py`,
  `generate-records-index.mjs`, `generate-tenant-keys.{sh,ps1}`, `generate-tier-badges.ps1`
- `gen-summary.py`, `build-docs.{sh,ps1}`, `build-dmg-macos.sh`, `build-exe-release.ps1`,
  `bump-version.mjs`, `stats.ps1`, `stats.json`

### Android / tablet

- `android-cdp.mjs`, `android-dev-hmr.ps1`, `android-homescreen-probe.mjs`,
  `android-preflight.sh`, `android-screen.mjs`, `android-settings-walk.mjs`, `android-soak.sh`
- `rebuild-tablet-debug.sh`, `rebuild-tablet-release.sh`

### Database / dev environment

- `backup-db.sh`, `restore-db.sh`, `reset-dev-pg.{sh,ps1}`, `generate-pg-migration.py`
- `dev-up.{sh,ps1}`, `dev-smtp-sink.py`, `dev-code-sign.ps1`, `docker-entrypoint.sh`
- `msvc-env.sh`, `go-env.sh`, `python-env.sh`, `python-interpreter.mjs`
- `setup-cache.{sh,ps1}`, `setup-dev.ps1`, `setup-mac.sh`

### Release / deploy / signing

- `release.sh`, `bump-version.mjs`, `check-release-version.mjs`, `verify-release-workflow.py`,
  `verify-updater-signature.mjs`, `extract-updater-seed.py`, `updater-key-from-seed.py`,
  `updater-crypto.mjs`, `sign-plugin.py`, `wrangler-deploy.sh`, `whitelabel.ps1`,
  `sync-branding.ps1`, `sync-branding.Tests.ps1`, `sync-branding.Integration.Tests.ps1`

### Diagnostics / profiling

- `diagnose-pr.py`, `poll-pr-checks.{sh,ps1}`, `profile.{sh,ps1}`, `flamegraph.{sh,ps1}`,
  `coverage.{sh,ps1}`, `coverage_top.py`, `restaurant-coverage.py`, `report-flaky.sh`,
  `prove-ladder-kills.py`, `sabotage-selftests.py`, `probe-ci-locally.py`,
  `scan-css-tokens.py`, `scan-fluent-hardcoded.py`, `scan-locale-crossings.py`,
  `scan-unwrap-panic.py`, `docs-split.py`, `find-oldest-md.sh`

### Baselines and data (`*.json`, `*.sql`)

Baseline/config files next to the checkers that read them:

- `architecture-boundaries-baseline.json`, `architecture-cargo-metadata.json`,
  `audit-footer-baseline.json`, `core-size-baseline.json`, `coverage-floors.json`,
  `exhaustive-deps-baseline.json`, `file-size-baseline.json`, `flaky-quarantine.json`,
  `handler-classification.json`, `hardcoded-copy-budget.json`, `ipc-parity-allowlist.json`,
  `l10n-map-baseline.json`, `namespace-governance-baseline.json`,
  `native-tooltip-baseline.json`, `password-policy-cases.json`, `pedantic-inventory.json`,
  `raw-key-assertions-baseline.json`, `scoped-reads-baseline.json`,
  `scratch-leak-budget.json`, `shell-divergence.json`, `testid-baseline.json`,
  `write-transactions-baseline.json`, `gates.json`
- `rls-cutover.sql`, `rls-cutover-force-remaining.sql`

### Local dev helpers / misc

- `start-desktop.bat`, `start-local-sync.bat`, `stop-local-sync.bat`,
  `run-hfuzz-overnight.bat`, `stop-hfuzz.bat`, `tail-hfuzz.bat`,
  `stop-campaign.sh`, `tail-campaign.sh`, `wtree-guard.sh`, `new-mac-worktree.sh`,
  `new-module.{sh,ps1}`, `validate-env.mjs`, `validate-test-coverage-doc.ts`,
  `translate-stub.py`, `tier-badge-text-path.py`, `fix-css-fallbacks.py`,
  `fix-non-existent-tokens.py`, `fix-settings-extraction.py`, `fix_pg_lints.py`,
  `apply-fluent-patch.py`, `convert-safe-attr-ftl.py`, `dedupe-ftl.py`,
  `strip-topology-token-fallbacks.py`, `retire-legacy-commands.py`,
  `docs-split.py`, `free-dev-port.ps1`, `stop-desktop-instances.ps1`,
  `android-preflight.sh`, `lint-i18n.sh`

## Existing subdirectories

| Path | Holds |
|---|---|
| `scripts/lib/` | Shared library modules (`entry-point.mjs`). |
| `scripts/__tests__/` | Node test-runner tests for the scripts. |
| `scripts/examples/` | Example Lua business-rule scripts. |
| `scripts/updater-compat-check/` | Small Rust crate that grades updater compatibility. |

## Conventions

- **Prefix means family.** `check-*` = a content gate, `verify-*` = an exhaustive gate,
  `test-*` = a regression test of the tooling, `generate-*` = writes a derived file,
  `census-*` / `classify-*` = report-only analysis.
- **Baselines live beside their checker.** A `*-baseline.json` / `*-budget.json` is read by
  the checker with the matching name; move them together.
- **Add a gate in three places:** the script, `scripts/gates.json`, and its runner
  (`check.sh` / CI workflow). `verify-ci-docs-drift.py` and `check-gate-runners.py` fail when
  those agree only partially.
- **Self-test first.** A new `check-*` / `verify-*` should carry `--self-test` (or a sibling
  `test-*`), be wired into a runner, and be counted by `census-checker-contracts.py`.
- **Never hardcode the checkout root.** Derive it from `__file__` / `$0` / `import.meta.url`.
- **Root-only files are allowlisted.** `verify-root-policy.py` gates the repo root; this
  directory is not scanned for files.
- **Do not run `git clean -x` from here** — `.env` lives at the repo root and is ignored.

## Tests

Run the tooling tests with `node --test scripts/__tests__/*.test.mjs`; the full matrix is
`bash scripts/check.sh`. The doc gates are:

```bash
python3.12 scripts/verify-root-policy.py
python3.12 scripts/check-docs-budget.py
python3.12 scripts/verify-ci-docs-drift.py
```

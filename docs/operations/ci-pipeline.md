<!-- Audited — full stamp history: docs/records/audits/operations-ci-pipeline-audit-stamps.md -->

# CI Pipeline Documentation
<!-- Superseded audit marker (2026-09-08, body kept verbatim) · DSH · status: ACCURATE (rev 1 · FIRST STAMP THIS PAGE EVER CARRIED. It also had no footer, which is how a document could be substantially repaired earlier today - commit 404853032 un-retired ten rows from the dead ci.yml onto the jobs that actually run them, and corrected seven more that claimed Required/Advisory for gates running nowhere - and still hold no evidence that anyone had looked at it. Content work without a stamp is work that cannot be cited later, and my own notes in other docs had started referring to this page as audited merely because I had fixed it, which is a different claim. · Re-verified against .github/workflows/ directly rather than against another doc: 2 live workflows (dev-ci.yml, release.yml), 11 .bak files, dev-ci triggers pull_request + workflow_dispatch with no push trigger, ten jobs, 28 named steps in static-gates. · New: the release.yml.bak row and the note beneath the table - the retired copy of a live pipeline, the only same-name twin in that directory, previously named by no document in the repo. · REV 2 (09-09-26, docs-auditor, CI-claim pass) — status: ACCURATE AFTER REPAIR (2 findings) + 3 adjacent CI claims corrected while re-reading the same tables. Fixed: Gate Vocabulary named `ci.yml` and `nightly.yml` as gate consumers, both retired `.bak` since `23c963303`; the two LIVE workflow files are `dev-ci.yml` and `release.yml` and those are the rows now. The `northflank-deploy` row claimed it `needs` every live job except `ci-docs-drift`; the actual `needs:` list at `dev-ci.yml:656` has 7 of the 10 jobs and omits `release-readiness` too, so the deploy is NOT gated on the updater signing chain (recorded at `docs/plans/_backlog/0.0.36-backlog.md:3690 (dead-ref: ok: superseded 2026-09-08 marker; the line moved to 0.0.36-backlog-part-3.md:1362 in the 2026-12-07 split)`) - the row said the opposite. The `audit` row asserted `security.yml` never existed at all; false: `git log --name-status -1 23c963303` shows `R100 .github/workflows/security.yml -> security.yml.bak` and 12 commits touch the live path, and `cargo audit`/`cargo deny` are at `security.yml.bak:19-34`/`:36-50`. The `deploy.yml` inventory row called it a website deploy; `deploy.yml.bak:46` is `name: Deploy Backend (Northflank)`. Verified from the files themselves: 2 live workflows, `dev-ci.yml` triggers `pull_request: branches: [main]` + `workflow_dispatch` with no `push:` key, `release.yml` triggers `push: tags: ['v*']` with jobs `release-validate`/`release-build`/`release-publish`; `static-gates` holds 28 named steps. Left alone: the `release.yml.bak` deletion is a CODE/CONFIG finding already recorded at the note under the inventory table, and the historical Purpose/Trigger columns are retained by design per the note at the top of that table. -->

> **Canonical CI dashboard** (AUDIT-27 CI-08). This document is the single source of truth for what jobs run in CI, what gates they map to, and which workflows exist. It is verified by `scripts/verify/verify-ci-docs-drift.py` on every PR and local `check.sh` run.

---

## Job Matrix

> The heading text `Job Matrix` is a **literal contract** —
> `verify-ci-docs-drift.py` refuses to run without it, so do not rename it away.
> It used to read `Job Matrix (ci.yml)`, which became false the day `23c96330`
> retired that workflow: the suffix described a dead file while the live jobs
> below it went unlisted. **The Workflow column is what tells you where a row
> actually runs.**

> ✅ **What is live.** GitHub executes **FIVE** workflows (repro: `ls .github/workflows/*.yml`, re-measured 2026-10-24 → `android.yml`, `dev-ci.yml`, `docker-digest-drift.yml`, `release.yml`, `website.yml`; `docker-digest-drift.yml` was restored on 2026-10-24 in `54d877434` as an advisory issue-opener after seven pins rotted for two months with nothing alerting): `release.yml` on `v*` tags, `dev-ci.yml` on `pull_request` + `push` to main + `workflow_dispatch`, `android.yml` on a `v*` tag or `workflow_dispatch` only (deliberately no PR trigger — `sed -n '38,42p' .github/workflows/android.yml`), and `website.yml` on `push` to main path-filtered to `website/**` + `prototypes/**`, plus `workflow_dispatch`. **This paragraph said TWO until 2026-09-23**, which was correct when written on 2026-09-14 and false from 2026-09-22, when `android.yml` was restored from `attic/` — a count that grows by one and is re-derived by nothing. **It said THREE until 2026-09-24**, when `website.yml` was restored from `attic/website.yml.bak`. Retired here is the earlier claim that `dev-ci.yml` was the only workflow GitHub executes. For `dev-ci.yml`, Every
> one of its jobs now has a row here, and `verify-ci-docs-drift.py` enforces that
> — it compares the docs against every job in every live workflow and reports any
> it cannot find. That check **previously** compared only against a file named
> `ci.yml`, so once that file was retired it silently became "nothing is
> undocumented" and — previously — **four** live jobs (`website`,
> `cargo-nextest`, `northflank-deploy`, `static-gates`) went unlisted without a
> complaint. That is the history of the checker, not a count of today's jobs
> (`dev-ci.yml` now defines **twenty** (the `migration` job joined 2026-12-23); it defined eleven before the 2026-09-24
> time-to-red split added `rust-fmt`, `go-gate` and `ipc-parity`, and the later C25
> and doc-drift work added the rest — re-derive with the jobs-marker scan the stamp
> records, not a bare two-space key grep, which also returns the trigger block).
>
> ⚠️ **What is history.** Rows whose Workflow column names `ci.yml`,
> `nightly.yml` or any other retired file document what *used* to
> gate a merge. (`website.yml` sat in this list until 2026-09-24, when it was restored;
> its rows below are present tense again.) The checker recognises them as history and does not count them as
> drift — but only because the row names a workflow that genuinely exists only as
> `.bak`. Claiming a LIVE workflow you don't actually contain is still an error.
>
> Three rows were repointed in this release because CI coverage was added for
> them: `rust-fmt`, `ui-lint` and `ui-typecheck` are **steps**
> inside live `dev-ci.yml` jobs rather than jobs of their own. Clippy is the exception in
the other direction: the retired `ci.yml` job `rust-clippy` has a live successor,
`dev-ci.yml#cargo-clippy` — see its row below.

| Job ID | Blocks Merge | Workflow | Notes |
|--------|--------------|----------|-------|
| `cargo-check` | ✅ Required | dev-ci.yml | `cargo check --workspace --all-targets --all-features`. Held the `cargo fmt --all -- --check` step until 2026-09-24, when fmt moved to `rust-fmt` so a formatting nit would stop waiting behind this job's checkout + toolchain + rust-cache + 10-package apt layer (44s measured). The apt layer, rust-cache, sccache and the `ui/dist*` stubs are all still needed here, because this job actually compiles |
| `migration` | ✅ Required | dev-ci.yml | Two steps, one build: `cargo run -p kasirmu-cli -- --db "$RUNNER_TEMP/migrate/kasir.db" migrate`, then the same command again asserted to print `migrations up to date`. Added 2026-12-23 (development-goal round 107), which is also when `scripts/check.sh:609`'s comment calling this "the CI `migration` job" became true: until then the two exercises were local-only. Path-gated on Rust. It exists because a half-applied or non-idempotent migration is invisible to `cargo check`, and every other migration gate (`pg-schema-drift`, `migration-column-types`) grades SCHEMA shape rather than the migrate-up path |
| `rust-fmt` | ✅ Required | dev-ci.yml | step `cargo fmt --all -- --check` (was job `rust-fmt` in the retired `ci.yml`, then a step in `cargo-check`, and its own job again from 2026-09-24). Carries no apt layer, no rust-cache, no sccache and no dist stubs, so the verdict lands in ~20s instead of the ~50s it took behind `cargo-check`'s 44s of setup |
| `ipc-parity` | ✅ Required | dev-ci.yml | `python3 scripts/verify/verify-ipc-parity.py` then `--self-test`, then the OTHER direction: `python3 scripts/verify/verify-shell-registration.py` then `--self-test` (added 2026-10-25 — a command registered in ONE shell and forgotten in the other, which parity structurally cannot see because nothing calls it yet; every one-sided name must be explained in `scripts/shell-divergence.json`). Both were steps in `static-gates` until 2026-09-24; the self-test measured 209s and 216s on two runs, 33% of that job. The real gate runs FIRST here, so a genuine parity violation still reports in ~30s while the liveness proof takes the slower slot. Path-gated on rust OR ui |
| `go-gate` | ✅ Required | dev-ci.yml | `gofmt -l` + `go vet` + `go test -short` on license-server. These three ran inside `static-gates` from 0.0.37 until 2026-09-24, when they moved here; gates.json now names `dev-ci.yml/go-gate`. **Path-gated on the new `go` router output** (`^apps/license-server/`) — before that output existed this path matched NO bucket, and Go was covered only because the steps sat in the ungated `static-gates` job. The original row said `ci.yml` until 08-09-26, which made live coverage look historical |
| `static-gates` | ✅ Required | dev-ci.yml | `sh apps/unified/test-healthcheck.sh` (dev-ci.yml:1248) |
| `static-gates` | ✅ Required | dev-ci.yml | Step "Panic inventory (ADR #33)". **No gates.json record** |
| `changes` | ✅ Required | dev-ci.yml | Path-based change detection for PR filtering. `changes` is the FIRST job in dev-ci.yml's own job list — the `ci.yml` attribution was never ambiguous, just stale |
| `static-gates` | ✅ Required | dev-ci.yml | `python3 scripts/verify/verify-no-hardcoded-money-format.py`, step "No hardcoded money formatting". **No gates.json record** — see the blind-spot note below |
| `static-gates` | ✅ Required | dev-ci.yml | Static boundary enforcement, step "Architecture boundaries" |
| `static-gates` | ✅ Required | dev-ci.yml | Step "Debt markers" — `python3 scripts/verify/verify-debt-markers.py` (gates.json `debt-markers`). **Added 2026-09-30**: a `TODO 2a` in a comment is graded by nothing — not the compiler, not the test suite, and not the dead-refs checker, which resolves packages and paths rather than debt ids. The first corpus run found 12 unresolvable ids in 13 files; 10 were dead pointers to work that had already shipped and 2 were ids no plan ever defined, and all 12 were repaired in the same change, so the step starts green |
| `static-gates` | ✅ Required | dev-ci.yml | Step "PowerShell syntax" — `python3 scripts/verify/verify-ps-syntax.py` (gates.json `ps-syntax`). **Added 2026-09-30**: the shell-syntax gate reads a shebang, and PowerShell has none, so 26 tracked `.ps1` files — including the `ops/install/win` installer pair that runs on a user's machine — were parsed by nothing. `scripts/dev/profile.ps1` had a backtick inside a double-quoted string, which escaped the closing quote and left the file unparseable across every documented way of invoking it |
| `rust-clippy` | Superseded by `cargo-clippy` | ci.yml | **Not local-only any more.** The retired `ci.yml` job is superseded by the live `dev-ci.yml#cargo-clippy`, which runs `cargo clippy --workspace --all-targets -- -D warnings` on Rust changes; only the `--all-features` lane stays local, via `check.sh` / `release.sh` (see the Clippy row below — changed 2026-09-25, C25) |
| `rust-test-fast` | Superseded | ci.yml | The sharded crate-group layout is gone; `dev-ci.yml#cargo-nextest` covers the same ground in one unsharded `--workspace --all-features` run |
| `sync-slow-tests` | ❌ Runs nowhere | ci.yml | Platform-sync integration suite. gates.json: **retired**, no runner — "advisory" still implied it executed somewhere |
| `cargo-nextest` | ✅ Required | dev-ci.yml | gates.json maps this gate to `dev-ci.yml/cargo-nextest`, which runs `cargo nextest run --workspace --all-features` on every PR — not push-only |
| `cargo-nextest` | ✅ Required | dev-ci.yml | App-crate tests run inside the same workspace nextest invocation (no `--exclude`) |
| `ui-test` | ✅ Required | dev-ci.yml | step `npm run lint` (was job `ui-lint`) |
| `ui-test` | ✅ Required | dev-ci.yml | step `npm run typecheck` (was job `ui-typecheck`) |
| `ui-test` | ✅ Required | dev-ci.yml | step "Run Vitest" in the live `ui-test` job. The `ci.yml` row described the 4-shard layout; the shards are gone, the coverage is not |
| `ci-docs-drift` | ✅ Required | dev-ci.yml | step `verify-ci-docs-drift.py` — blocking since R36-10 closed the count to 0 |
| `ci-docs-drift` | ✅ Required | dev-ci.yml | step `bash scripts/tests/test-ci-routing.sh` — the router decides whether every other job runs, so this one blocks |
| `ci-docs-drift` | ✅ Required | dev-ci.yml | step `check-api-surface.py` — `docs/guides/developer/api-reference.md` against both `generate_handler!` registries. **Added 2026-09-29**: the page had drifted 169 ways from the registries and nothing enforced it. The repair and the gate landed together, so the step has a green baseline from day one (gates.json `api-surface`); a gate introduced against a 169-finding page would have been muted, which is how this checker sat unwired from 08-09-26 |
| `ci-docs-drift` | ✅ Required | dev-ci.yml | step `node scripts/dev/generate-records-index.mjs --check` — records index freshness (gates.json `records-index`). Added 2026-09-23 by the documentation audit: the gate this page's sibling docs called "unbuilt by decision" is now built, and the 148-vs-158-line drift it caught was repaired before the step landed |
| `ci-docs-drift` | ✅ Required | dev-ci.yml | step `python3 .agents/skills/docs-auditor/scripts/check-dead-refs.py` (gates.json `dead-refs`). **Blocking** — the step carries no `continue-on-error` (`dev-ci.yml:974`) — re-read 2026-10-19; the step block runs at :974 and carries no `continue-on-error`. Flipped from advisory to blocking 2026-09-25 once the register was repointed and the residual findings were given NEGATIVE_MARKERS wording; see the flip note at §"dead-refs" below. This row said "❌ Advisory step … `continue-on-error: true` … flips to blocking at 0" until 2026-10-11, contradicting the same page 86 lines further down |
| `website` | ✅ Required | dev-ci.yml | `cd website && npm ci && npm run check && npm test && npm run build` |
| `deploy` | ⬜ **Not a merge gate** (push to `main` + `workflow_dispatch` only) | website.yml | Website deploy: fail-fast Cloudflare token verify → `npm ci` → `npm run check` → `npm run build` → `check:links` → `check:seo` → `scripts/release/wrangler-deploy.sh` (SKIP_BUILD=1) plus its per-route verification. Path-filtered to `website/**` and `prototypes/**`; restored 2026-09-24 from `attic/website.yml.bak`. PRs are gated by `dev-ci.yml#website` instead, which is why this workflow carries no `pull_request` trigger |
| `cargo-nextest` | ✅ Required | dev-ci.yml | `cargo nextest run --workspace --all-features` — **no `--exclude`**, so this is broader than check.sh's equivalent, which drops `oz-pos-app` |
| `rls-cutover-acceptance` | ✅ Required | dev-ci.yml | Runs `scripts/db/rls-cutover-acceptance.sh`, the self-contained harness behind `pg_rls_cutover_acceptance_builds_a_cluster_from_scripts`: a throwaway database from `PG_INIT`, both cutover scripts, a login as `oz_app`, and a required `enforced` verdict. Path-gated on Rust changes; the Postgres service role is a superuser, which is what lets the harness create its database and role. This is the CI half of the cutover acceptance that used to be manual only — see `docs/operations/rls-cutover.md`. |
| `release-bridge-test` | ✅ Required (push to `main` only) | dev-ci.yml | `cargo nextest run -p kasirmu-bridge --release`. The release profile is where a `BOOTSTRAP_FREE`-signed row carrying a **paid** tier stops verifying — since the 19-09-26 ruling a free-tier one loads in both profiles — so a command doing `sub.verify_signature()?` on a restamped row fails closed there, and the historical 76 reds no gate could see are why the job exists. Landable only because release went green at `2dc500382`. Deliberately **not** on PRs (a release compile is much colder) and **not** scheduled (this workflow costs ~75 runner-minutes per run). No `check.sh` runner for the same reason. Flag trap: `-P release` is the *nextest* profile and would silently re-run the debug build; `-r`/`--release` is the cargo one. **Reachability, measured 2026-09-16 from this checkout:** the job needs `changes` (`dev-ci.yml:273`) and gates on `github.event_name == 'push' && needs.changes.outputs.rust == 'true'` (`:274`), while the router forces every route true for any non-PR event (`:78-80`) — so its only possible run is a push to `main`, and a PR can never satisfy it. In the same reading the local `origin/main` ref is `ec2edf258` (last commit 2026-09-14), `git rev-list --count origin/main..HEAD` prints **1,207 at `af4af8a91`** (the same command read 1,206 at `d678ee2be` two minutes earlier on this busy branch, so quote the command, never this number), and that ref carries neither this job nor its `gates.json` row: `git show origin/main:.github/workflows/dev-ci.yml` counted for `release-bridge-test` is 0, and `git show origin/main:scripts/gates.json` counted for `release-bridge-tests` is 0. That is a **local ref reading, not a server one** — no fetch was run, so the two numbers and both zeros describe what this checkout holds under `refs/remotes/origin/`, and if GitHub's `main` has moved past `ec2edf258` they are stale; re-run those four commands rather than trusting this sentence. What a reader takes from the row: `required` here licenses the release profile for commits already on `main` — it blocks no PR merge, and it has had no opportunity to run against any work on this branch |
| `static-gates` | ✅ Required | dev-ci.yml | eight checks that previously had no CI runner at all: architecture boundaries, no-hardcoded-money-format, windows-config, skill-drift, unified-healthcheck, panic inventory, release workflow validation (+ `--self-test`), and Go fmt/vet/test. Each verified green locally before being wired in. **Go fmt/vet/test left for `go-gate` and the IPC pair for `ipc-parity` on 2026-09-24** — the job had grown to 31 steps and 10m40s, of which `Go test (short)` (325s) and `IPC command parity self-test` (209s) were 84%. It is now ~1 minute and runs on every PR ungated, which is what makes the fast-red claim affordable rather than reckless |
| `release-readiness` | ✅ Required | dev-ci.yml | `node scripts/checks/check-release-version.mjs --self-test`, `generate-latest-json.mjs --self-test`, `generate-android-manifest.mjs --self-test`, then `node scripts/checks/check-updater-compat.mjs` — proves the desktop signing chain emits signatures the real Tauri client verifier accepts, AND that the Android manifest generator still matches the Rust struct and ABI keys that consume it. Path-gated on `changes.outputs.release`; the harness needs a cold cargo build. |
| `release-validate` | ✅ Required | release.yml | tag push only: `check-release-version.mjs <tag>` (tag ↔ version ↔ changelog), its `--self-test`, the updater compat check, and the **G7.2 pilot signing gate** — the tag fails here, before any build, unless `UPDATER_PRIVATE_KEY`, one complete Windows route (`UPDATER_CERT` or full SignPath), the macOS Developer ID pair and one complete notarization route are configured. |
| `release-build` | ✅ Required | release.yml | matrix `desktop-linux` / `desktop-windows` / `desktop-macos`: nextest, `cargo tauri build`, bundle-existence gate, Windows asInvoker manifest check, required Windows/macOS signing per the G7.2 gate (SignPath-only failure fails the Windows leg; no unsigned fallback on a tag). |
| `android-build` | ⬜ **Not a merge gate** (tag + `workflow_dispatch` only) | android.yml | Builds the aarch64 APK and **fails if no APK is produced** — that assertion is the job's purpose, since `upload-artifact` only warns on an empty match. Also prints the APK's signing certificate, which is the value ADR #57 §2.1 fingerprints at runtime, so the on-device read has a recorded expectation. Deliberately has no PR trigger: a workflow nobody can run locally must not be able to block a merge. **On a `v*` tag only** it then generates `latest-android.json` from that APK and attaches both to the release `release.yml` creates (polling up to 30 min for the draft). The manifest is what the in-app updater polls; a release that skips it leaves every tablet on its current version without failing anything. It also passes `--min-version` from `vars.MIN_VERSION` when a downgrade floor is set — unset by default, and unenforced by any code before 2026-12-14. **On the same tag path it attests provenance for both Android assets** (before the attach step, so a failed attestation stops the upload): `release-publish` attests only the desktop assets it stages, and the APK/`latest-android.json` do not exist until this job attaches them. **On a `v*` tag** the G7.2 gate fails before building unless `ANDROID_KEYSTORE_BASE64`, `KEYSTORE_PASSWORD` and `KEY_ALIAS` are all set, and the built APK must pass `apksigner verify` without a debug certificate; only `workflow_dispatch` may build unsigned. **On a `v*` tag it also runs `check-release-version.mjs` first**, before the build: the tag ↔ version ↔ changelog gate otherwise lives only in `release.yml`'s `release-validate` (a separate workflow), so a tag whose app versions disagree would have built a whole APK and failed only later in the manifest generator's `tauri.properties` versionName cross-check. |
| `release-publish` | ✅ Required | release.yml | `latest.json`+`beta.json` assembled from the payload `.sig` files the build already produced, signature verification against the committed pubkey, SHA-256 inventory, draft release, provenance attestation, wait (up to 30 min) for `android.yml`'s APK and `latest-android.json` with a URL/asset cross-check, then publish. Does **not** hold `UPDATER_PRIVATE_KEY` — that secret is injected only into `release-build`, which hard-fails without it when the bundler signs the updater payload; this job consumes the `.sig` files and fails when a built installer has no manifest key. |
| `cli-build` | ✅ Required | dev-ci.yml | Release-mode `cargo build -p kasirmu-cli --locked` plus the black-box CLI suite, on an ubuntu/macos/windows matrix — the only OS matrix in dev-ci. Path-gated on Rust. Added 2026-12-25 with the CLI contract hardening; note ADR-79 G7.4 rules the CLI internal-only for beta, so this job is a build/test gate, not a distribution promise |
| `cli-package` | ✅ Required | release.yml | Tag path: packages `kasir` archives (linux-x86_64 tar.gz, macos-universal tar.gz, windows-x86_64 zip) with SHA-256 sidecars, unsigned. **Tension flagged 2026-12-25:** ADR-79 G7.4 rules no CLI release artifact for beta; this job predates/contradicts that ruling and needs an owner decision — documented here as-is, not as endorsement |
| `northflank-deploy` | ✅ Required | dev-ci.yml | Backend deploy to Northflank; `needs: [changes, website, rust-fmt, cargo-check, cargo-clippy, fuzz-typecheck, coverage-floors, cargo-nextest, ui-test, i18n, static-gates, go-gate, ipc-parity]` — thirteen of the twenty-two jobs, so it excludes **eight** others (incl. `cli-build`) (`migration`, `cargo-nextest-gate`, `rls-cutover-acceptance`, `rust-doc`, `release-bridge-test`, `ci-docs-drift`, `release-readiness`), and **those exclusions are decisions, now written into the workflow comment above the job** (they were unexplained until 2026-09-14, when `AGENTS.md` and this row said “no comment accounts for it” and the comment above them called `ci-docs-drift` advisory). The 2026-09-24 split added `rust-fmt`, `go-gate` and `ipc-parity` to this list: each was a *step* in a job that was already in `needs`, so extracting it would have silently widened the deploy gate — the steps would still block a merge while no longer blocking a deploy. The two new path-gated jobs are safe here because the router's `all()` forces their routes true on every event that can reach this job, so neither can be skipped on a deploy run; `go` was added to `all()` in the same change and the routing test pins it. `release-readiness`: this deploy POSTs `$GITHUB_SHA` to Northflank, which builds `ops/docker/Dockerfile.unified` — a **backend** container that consumes no installer, no `latest.json` and no updater pubkey — so the desktop signing chain is gated where it binds instead: `release.yml` runs the same `scripts/checks/check-updater-compat.mjs` in `release-validate`, `release-build` `needs` `release-validate`, `release-publish` `needs` `release-build`. Wiring it into the deploy too would bind 100% of deploys to it regardless of desktop churn (the router forces `release=true` on every non-PR event; the release router paths held 140 of 7,841 commits in the last 90 days = 1.79%), on a failure surface unrelated to what it protects (unstable `rust-toolchain` pin, the then-current Node 24 pin, a cold cargo build under workflow-wide `RUSTFLAGS=-D warnings`); narrowing the route instead is a no-op on this path. **Residual risk, recorded honestly: `main` is unprotected, so a red signing-chain check is still mergeable** — the gate holds on the tag path, not on the merge. Opened as a question at `docs/plans/_backlog/0.0.36-backlog.md`; the question is now closed as a decision. **A push to `main` does reach it** (2026-09-14): the `if:` at `dev-ci.yml:695` matches `github.event_name == 'push'` on `refs/heads/main` *and* on `refs/heads/0.0.*`, and `dev-ci.yml:6-7` declares the `push` trigger — what used to be asserted here, "effectively `workflow_dispatch` only … no push ever reaches it", was made false by `e3aff7b56` the same morning; the deploy still requires `NORTHFLANK_API_TOKEN` (`dev-ci.yml:693-694`). **Tightened 2026-09-15 at `dev-ci.yml:695`:** the `if:` now reads `(github.event_name == 'push' || github.event_name == 'workflow_dispatch') && github.ref == 'refs/heads/main'`, so `refs/heads/0.0.*` reaches the deploy by **neither** route. This also corrects the superseded reading above, which named the wrong arm: a `0.0.*` **push** runs nothing (`on.push.branches` lists only `main`) — the arm that was live and undeclared was a **`workflow_dispatch` off a `0.0.*` branch**, because `workflow_dispatch` at `dev-ci.yml:8` carries no branch filter. `ci-docs-drift` is **blocking in CI**, not advisory: its `drift` step ends on `[ "$status" = "PASS" ]` (`dev-ci.yml:407`), and the job's last step is `AGENTS.md mirror truthfulness` (`:426-429`); the job carries no `continue-on-error` (`:336` is inside the `i18n` job) — omitting it from `needs` is a deploy-topology choice, recorded as one in `dev-ci.yml:658-691` (the comment that used to call it advisory was fixed on 2026-09-14) |
| `lighthouse` | ❌ Runs nowhere | ci.yml | Lighthouse a11y audit. gates.json: **retired** |
| `docker` | ❌ Runs nowhere | ci.yml | No Trivy or docker-build step exists in either live workflow (verified by grep), and the gate has no gates.json record at all |
| `coverage` | ❌ Runs nowhere | ci.yml | Coverage report. gates.json: **retired**. `scripts/dev/coverage.sh` exists; nothing invokes it in CI |
| `audit` | ⚠️ Advisory, **local check.sh only** | ci.yml | **Status re-filed at `dd95374f7`, the first commit in this repo's history to RUN either tool anywhere.** `cargo deny check` is now the `supply chain advisories (advisory)` leg of `scripts/check.sh` — non-blocking (PASS / SKIP / WARN, never a failed run), Rust-only, local-only. Still `cargo audit` runs nowhere, and neither tool runs in a live workflow: `grep -nE 'cargo deny|cargo audit|osv' .github/workflows/dev-ci.yml .github/workflows/release.yml` exits 1, so the runner that once lived in `security.yml` (renamed to `security.yml.bak` by `23c963303` on 2026-09-02, cargo-audit job at `security.yml.bak:19-34`, cargo-deny at `:36-50`) has no CI successor and the row's `ci.yml` column stays history. gates.json: **advisory** (was retired), runners `check.sh` only, deliberately no `ci` block. Read the green as: advisories were *looked at* if cargo-deny is installed and the advisory DB answered — the leg SKIPs when either is missing. `npm audit` remains suppressed by `npm ci --no-audit` |
| `security-pr` | ❌ Runs nowhere **as a job** | ci.yml | gates.json marks this **retired** with no CI runner, and that is still exactly right: no live workflow runs it. What moved under this row at `dd95374f7` is the *tool*, not the job — `cargo deny` now runs as the non-blocking `supply chain advisories (advisory)` leg of `scripts/check.sh` (see the `audit` row), which is why the row cannot simply say "cargo deny appears nowhere" the way it used to. The row claimed ✅ Required until 08-09-26 |
| `fuzz` | ❌ Runs nowhere | ci.yml | Fuzz targets exist under `tools/fuzz/`; gates.json marks the runner **retired**, so nothing executes them |
| `flaky-quarantine` | ❌ Runs nowhere | ci.yml | This table tracks CI JOBS, and that is still true here. The row's old closing claim -- "exists and passes, but no live workflow and not `check.sh` invoke it" -- became false on 2026-09-29: `scripts/verify/verify-flaky-quarantine.py` is now invoked by `check.sh` (step `flaky quarantine`), with `--self-test` beside it, both registered in gates.json under `local-matrix-checkers`. Run locally is not enforced on a merge; `gates.json` is where the local matrix is recorded |
| `static-gates` | ✅ Required | dev-ci.yml | `python3 scripts/verify/verify-windows-config.py`, step "Windows config drift" |
| `static-gates` | ✅ Required | dev-ci.yml | **Nine docs gates, seven of them new to CI on 2026-10-19.** Previously `check-orphans.py`, `check-site-links.py`, `check-nav-paths.py`, `check-env-docs.py`, `check-adr-status.py` and `check-ci-claims.py` were wired into `scripts/check.sh` and recorded in `gates.json` as `status: "required"` with **no `ci` block** — so "required" meant required of a developer who runs `check.sh` by hand, which is diligence rather than enforcement. All six are stdlib-only and read the working tree (the site-links checker parses `website/astro.config.mjs`, `src/pages` and `public/`, not a build), so none needs a toolchain this job lacks. Two more joined the same day: `check-cite-lines.py` (step `path:line citations`) and `website/scripts/check-doc-parity.py` (step `Website locale parity`) |
| `static-gates` | ✅ Required | dev-ci.yml | `bash .agents/skills/skill-drift-guard/scripts/detect.sh --report` (dev-ci.yml:1232), no `continue-on-error`, so it blocks. **No gates.json record** |
| `e2e-docker-image` | ❌ Runs nowhere | ci.yml | GHCR push of the E2E image. With it gone, `npm run e2e` builds images locally on first use |
| `check` | ⚠️ Advisory (issue-opening, never blocking) | docker-digest-drift.yml | Docker digest drift, restored 2026-10-24. Re-resolves all 12 `image:tag@sha256:` pins weekly (Monday 05:00 UTC) and on drift **opens a GitHub issue** instead of failing a branch. Advisory because the images use moving tags, so drift is expected: caddy alone moves ~4x a month and a blocking job would be permanently red — a permanently red job is one nobody reads, which is the failure it exists to prevent. The one case an issue is genuinely for: debian was pinned to a 2026-08-24 artifact while current is the bookworm-20261020 point release, and Debian point releases bundle security fixes. The gate fails closed (exit 2) if its pin pattern matches nothing, so a zero-file scan cannot read as clean. Its `gates.json` row is `docker-digests`, status `advisory`, with only the daemon-free **self-test** wired into `check.sh` (`docker digests self-test`) — the SCAN is deliberately not a local-matrix step. |
> ⚠️ **The history exemption is a blind spot, and ten rows were living in it.**
> `verify-ci-docs-drift.py` treats any row naming a `.bak`-only workflow as
> documentation-of-history and does not count it as drift. That is the right rule for a
> genuinely dead job. It is the wrong rule when the *coverage* moved into a live job and
> only the row was left behind — which is what ten of the twenty-two `ci.yml` rows were
> doing: `go`, `unified-healthcheck`, `architecture-boundaries` and `windows-config` run
> today inside `#static-gates`; `rust-test-full` and `rust-test-apps` inside
> `#cargo-nextest`; and `changes`, `ui-test`, `rust-money-format`, `rust-panic-inventory`
> plus `skill-drift-tests` are live jobs or steps. Each named a dead file while its real
> runner sat in a live one, so the checker waved all ten through and reported **0 drift**
> against a table where nearly half the retired-attributed rows were misfiled. The
> exemption asks whether the *workflow named in the row* exists; it never asks whether
> the *gate itself* still runs somewhere.
>
> Four of those live steps have **no `gates.json` record at all** — `changes`,
> `rust-money-format`, `rust-panic-inventory`, `skill-drift-tests` — so they are
> invisible to the checker twice over. This is the same hole AGENTS.md records for the
> migration-column-type and PG-drift gates before 0.0.37 restored them: a gate with no
> `gates.json` entry cannot be reported as unenforced, because the tool has never seen
> it. Adding those four records is a data change to `scripts/gates.json` and is
> deliberately not made here.
| `e2e` | Local only | ci.yml | gates.json: status `required`, `ci: null`, runners `check:all` — required of anyone running the full local matrix, enforced by no workflow. AGENTS.md says the same: a green Dev CI run is not proof E2E passed |

---

## Pre-Merge Validation Gates

| Gate | Job | Status | Runners |
|------|-----|--------|---------|
| UI lint | `ui-test` (dev-ci.yml step) | Required | `check.sh` (ui lint), `check:all` (eslint) |
| UI typecheck | `ui-test` (dev-ci.yml step) | Required | `check.sh` (ui typecheck), `check:all` (type check) |
| UI unit tests | `ui-test` | Required | `check.sh` (ui test), `check:all` (unit tests) |
| i18n lint | `i18n` | Required | `check.sh` (i18n lint), `check:all` (i18n lint) |
| FTL dedupe | `i18n` | Required | `check.sh` (ftl dedupe), `check:all` (ftl dedupe) |
| Rust fmt | `rust-fmt` (dev-ci.yml) | Required | `check.sh` (cargo fmt) |
| Clippy | `cargo-clippy` (dev-ci.yml) | Required | `check.sh` (clippy workspace, `scripts/check.sh:125`), `scripts/release/release.sh` (:61-62), and **`cargo-clippy`** in dev-ci.yml. CHANGED 2026-09-25 (C25): this row used to read "— (no CI job) / Required (local policy, CI-unrun)" and cited `grep -c clippy .github/workflows/...` = 0 and 0. That is no longer true — clippy now runs in CI as its own job, keeping the same `changes.outputs.rust` path gate and the same system-dependency/rust-cache shape as `cargo-check`. It is a separate job rather than a `cargo-check` step so a lint failure and a compile failure stay distinguishable verdicts. Enabling it found four real errors across three crates, all fixed in the enabling commit, so the job starts green |
| Rust tests | `cargo-nextest` | Required | `check.sh` (test workspace, test doctests) |
| Rust tests gate | `cargo-nextest-gate` | Required | Aggregates the three `cargo-nextest` shards into the single required "Cargo Nextest" status context (added 2026-12-25, `e87f62927`) |
| Go (license-server) | `go-gate` | Required | `check.sh` (go fmt, go vet, go test (short)) |
| Website unit tests | `website` (dev-ci.yml) | Required | `check.sh` (website test) |
| Architecture boundaries | `static-gates` | Required | `check.sh` (architecture boundaries) |
| No raw params (ADR #7 Phase 4) | `static-gates` | Required | `check.sh` (no-raw-params) |
| Root policy (P8) | `static-gates` | Required | `check.sh` (root policy) — fails when the repo root gains a file outside the folder-restructure plan's section-5 allowlist, and sweeps empty directories, the one junk class no git-based check can see |
| No hardcoded money format | `static-gates` | Required | `check.sh` (hardcoded-money-format) |
| Docker build smoke | — | Required | `check.sh` (docker build) |
| Migration smoke | `migration` | Required | `check.sh` (migration) |
| Skill drift guard | `static-gates` | Required | `check.sh` (skill-drift) |
| Skill drift guard self-tests | `static-gates` | Required | `check.sh` (skill-drift-guard-tests) |
| Panic inventory | `static-gates` | Required | `check.sh` (panic-inventory) |
| Debt markers | `static-gates` | Required | `check.sh` (debt markers) — every `TODO <id>` must resolve to a plan definition that is not already ticked done. Added 2026-09-30 with the 12-finding repair (gates.json `debt-markers`). A marker whose work shipped is a dead pointer; a marker whose id resolves nowhere is a citation to a document nobody can open |
| Debt marker checker self-test | `static-gates` | Required | `check.sh` (debt markers self-test) — eight planted cases, including the one this checker was written for: a definition already ticked done must NOT retire a marker aimed at it. Same principle as the PG row: a checker whose own rules can rot is decoration |
| PowerShell syntax | `static-gates` | Required | `check.sh` (powershell syntax) — every tracked `*.ps1` must parse under the PowerShell AST parser. Added 2026-09-30 as the twin of the shell-syntax gate: PowerShell has no shebang, so `is_shell()` cannot see it, and `scripts/dev/profile.ps1` shipped a backtick inside a double-quoted string that escaped its own closing quote and broke every documented entry point. Refuses with exit 2 where no host exists, because a clean report from a machine that could not look is the most expensive false green in the set (gates.json `ps-syntax`) |
| PowerShell syntax self-test | `static-gates` | Required | `check.sh` (powershell syntax self-test) — five planted cases, including the exact backtick defect above and its single-quoted fix, so the case pins the parser rather than the fixture. One case pins what the gate CANNOT see: `[int]$PID` parses cleanly and fails only at runtime, because `$PID` is PowerShell's read-only process id |
| PG receipt checker self-test | `static-gates` | Required | `check.sh` (pg receipt self-test) — the checker's own census and grading rules against planted fixtures. Added 2026-09-27 (P0-2): its VERDICT had always run per JUnit file, but the self-test ran in neither CI nor check.sh, and when first run it was RED (tree at 88 skip arms, `ARM_BASELINE` still 84). A checker that cannot run is indistinguishable from one that found nothing |
| Fuzz targets typecheck | `fuzz-typecheck` (dev-ci.yml) | Required | `check.sh` (fuzz typecheck) — compiles all seven targets under `tools/fuzz` with `--all-features`. Added 2026-09-27 (P0-3). Does NOT run the fuzzers: libFuzzer + AddressSanitizer has no MSVC runtime in the nightly toolchain, so the linked build is Linux-only. It exists because all four of the fuzz crate's path dependencies pointed at a non-existent `tools/foundation`, which killed `cargo fuzz build` at manifest load and left every target uncompiled with nothing to report it |
| Per-crate coverage floors | `coverage-floors` (dev-ci.yml) | Required | `check.sh` (coverage floors) — grades a `cargo llvm-cov` report against `scripts/coverage-floors.json`. Added 2026-09-27 (P1-2). Coverage instrumentation existed (`scripts/dev/coverage.sh`) while enforcement did not: the script prints a percentage and exits 0 whatever it is. Floors are a RATCHET two points below measurement, per-crate because a workspace average hides the risky crate. Targets (2026-12-25): Critical 90 / Platform-API 85 / Modules-support 80 / foundation 97; enforced floors — foundation 97.0, kasirmu-core 81.0, modules-inventory 76.0, platform-sync 56.6, kasirmu-payment 57.9, qris-core 68.3, kasirmu-crypto 91.7, modules-sales 89.7, modules-tax 91.5, modules-currency 94.3, kasirmu-notification 48.9, kasirmu-plugin 60.4 (`scripts/coverage-floors.json`, re-baselined 2026-12-25 as a recorded act: denominator expansion, covered lines rose). kasirmu-security/-api/-lua are deliberately unfloored with reasons in the same file |
| IPC parity | `ipc-parity` | Required | `check.sh` (ipc parity) |
| Shell registration divergence | `ipc-parity` | Required | `check.sh` (shell registration) — added 2026-10-25 |
| IPC invoke payload parity | `static-gates` | Required | `check.sh` (ipc invoke payload parity) — token AND currency payload classes; renamed from `invoke-token-parity` 2026-10-26 |
| A11y regression | `ui-test` | Advisory | `check.sh` (a11y) |
| Feature registry parity | `static-gates` | Required | `check.sh` (feature registry) |
| Plugin-guide parity | `static-gates` | Required | `check.sh` (plugin-guide parity) |
| CI docs drift | `ci-docs-drift` | Required | `check.sh` (ci docs drift) |
| CI path router test | `ci-docs-drift` | Required | `check.sh` (ci routing test) |
| Records index freshness | `ci-docs-drift` | Required | `check.sh` (records index freshness) |
| API reference surface | `ci-docs-drift` | Required | `check.sh` (api surface) — the page against both `generate_handler!` registries: registered-not-listed, listed-not-registered, listed-and-nonexistent, and wrong availability marker. Added 2026-09-29 with the page repair (gates.json `api-surface`) |
| Docs dead references | `ci-docs-drift` | Required | `check.sh` (docs dead refs) — **flipped to blocking 2026-09-25 (C62)** once the last 9 findings were cleared to 0, and the CI step dropped `continue-on-error` in the same change; gates.json `dead-refs` records the flip condition and how it was met |
| Plan citations | `static-gates` | Required | `check.sh` (plan citations) — open rows in `docs/plans/_active` cite repo paths as receipts; a renamed/deleted path expires the row. Historical or to-be-created citations carry a counted `plan-citation: ok` pragma. Ungated job on purpose: the rename that stales a citation sits outside the docs path router |
| Shell size ratchet | `static-gates` | Required | `check.sh` (shell size ratchet) — bridge/desktop/mobile command ceilings (policy E); shell raises only paired with bridge extraction |
| Sync serde-default budget | `static-gates` | Required | `check.sh` (sync serde-default budget) — per-file `#[serde(default)]` ceilings in non-test `platform/sync/src`, the silent-success class; increase or new file fails |
| ADR status drift | `static-gates` | Required | `check.sh` (adr status drift) |
| Website route links | `static-gates` | Required | `check.sh` (site links) |
| Windows config drift | `static-gates` | Required | `check.sh` (windows config) |
| Unified healthcheck | `static-gates` | Required | `check.sh` (healthcheck script test) |
| Data-testid compliance | — (no CI job) | Advisory | `check:all` (testid) — R1 kebab-case + R2 no full `data-testid` literal produced by two files (scripts/checks/check-testid.mjs, baseline scripts/testid-baseline.json). Local-only: leg 0 of scripts/checks/check-ui.mjs; no workflow runs it |
| Bundle budget | `ui-test` | Advisory | `check:all` (bundle budget) |
| E2E tests | `e2e` | Required | `check:all` (e2e) |
| Perf smoke | — | Advisory | `check:all` (perf smoke) |
| Rust test apps | `cargo-nextest` | Required | — |
| Rust test full | `cargo-nextest` | Required | — |
| Sync slow tests | `sync-slow-tests` | Retired | — |
| Docker build + scan | `docker` | Retired | — |
| Security PR baseline | `security-pr` | Retired | — |
| Lighthouse a11y | `lighthouse` | Retired | — |
| Coverage | `coverage` | Retired | — |
| Dependency audit | — (no CI job; `check.sh` leg) | Advisory (local, non-blocking) | `check.sh` (supply chain advisories) |
| Fuzz | `fuzz` | Retired | — |
| Flaky quarantine registry | `flaky-quarantine` | Retired | — |
| E2E Docker image | `e2e-docker-image` | Retired | — |
| Nightly rust test | `rust-test` (nightly.yml) | Retired | — |
| Nightly rust doc | `rust-doc` (nightly.yml) | Retired | — |
| Nightly UI tests | `ui-test` (nightly.yml) | Retired | — |
| Nightly E2E | `e2e` (nightly.yml) | Retired | — |
| Nightly flaky detection | `flaky-detect` (nightly.yml) | Retired | — |
| Nightly flaky registry | `flaky-quarantine-registry` (nightly.yml) | Retired | — |
| Nightly benchmarks | `benchmarks` (nightly.yml) | Retired | — |
| Nightly license-server full Go tests | `license-server-test` (nightly.yml) | Retired | — |

---

## Workflow inventory

> **Status is the column that matters.** As of 2026-09-02, `23c96330` retired
> every workflow below to `.bak` and replaced them with a single streamlined dev
> CI. GitHub never executes a `.bak` file, so a row marked 🔴 contributes nothing
> to a merge decision regardless of what its Purpose column says. The Trigger and
> Purpose columns are retained as the historical record of what each workflow
> *used* to do — several are candidates for restoration. `release.yml` was
> restored desktop-only in 0.0.36 (R36-11); the rest remain retired.

| Workflow | Status | Trigger | Purpose |
|----------|--------|---------|---------|
| `dev-ci.yml` | 🟢 **LIVE** | `pull_request` to main, **`push` to main** (added by `e3aff7b56`), `workflow_dispatch` — `sed -n '3,8p' .github/workflows/dev-ci.yml`, 2026-09-14 | Validation on PRs **and** on pushes to `main`; such a push also satisfies `northflank-deploy`'s `if:` (re-derive with `grep -n 'northflank-deploy' .github/workflows/dev-ci.yml` — the job starts at 1886; the `:695` this row used to cite is now an `actions/setup-node` line in the `ui-test` job, which is the whole reason the row names the job instead of a line), so a push to `main` deploys — the deploy itself is conditional on `NORTHFLANK_API_TOKEN` being configured (`dev-ci.yml:693-694`). Jobs: `changes`, `website`, `rust-fmt`, `cargo-check`, `migration`, `cargo-clippy`, `rust-doc`, `fuzz-typecheck`, `coverage-floors`, `cargo-nextest`, `cargo-nextest-gate`, `rls-cutover-acceptance`, `release-bridge-test` (push to `main` only), `ui-test`, `i18n`, `ci-docs-drift`, `static-gates`, `go-gate`, `ipc-parity`, `release-readiness`, `northflank-deploy` — **twenty-one** (re-derived 2026-12-25) (`rust-fmt`, `go-gate` and `ipc-parity` were added on 2026-09-24 by the time-to-red split; `cargo-clippy` landed with C25 on 2026-09-25; the count read eleven before the split, fourteen after it, and ten in an earlier stamp). Re-derive by scanning keys AFTER the `jobs:` marker — the trigger block is indented identically, so a bare two-space key grep over-counts. **No build or artifact step** — it validates the release toolchain but does not produce release assets; that is `release.yml`. |
| `release.yml` | 🟢 **LIVE** (restored, desktop-only) | tag push (v*) | Builds the three Tauri desktop installers, generates the signed `latest.json`/`beta.json` updater manifests, checksums, attests provenance, and publishes a GitHub Release. Restored in 0.0.36 after `23c96330` renamed it to `.bak` with no replacement. **Docker matrix targets were dropped** — backend images are built by Northflank via `dev-ci.yml#northflank-deploy`. Mobile: **`android.yml` was restored on 2026-09-22** (see below); `ios.yml` remains retired. |
| `release.yml.bak` (in `attic/`, NOT a sibling) | 🟠 **stale twin of a LIVE workflow** | (inert — GitHub never reads `.bak`) | The pre-retirement release pipeline, 512 lines vs the live 990 (re-derived 2026-12-25). Retired by `23c963303` (09-02) and left behind when `release.yml` was restored on 09-04. Corrected 2026-10-24: this row used to call it a sibling in the same directory — it was moved to `.github/workflows/attic/` by `54f64de83` on 09-18, and the live file has since grown far past it (990 > 512), so the "stale twin" is now the much SHORTER of the two. See the note below. |
| `ci.yml` | 🔴 retired `.bak` | push/PR to main | Primary CI pipeline (lint, test, build, scan) |
| `nightly.yml` | 🔴 retired `.bak` | schedule (daily) + dispatch | Nightly Rust/doc/UI/E2E + flaky detection |
| `security.yml` | 🔴 retired `.bak` | schedule (weekly) + dispatch | Cargo audit/deny + container scan — as a WORKFLOW still retired, and neither live workflow replaced it (`grep -nE 'cargo deny|cargo audit|osv' .github/workflows/dev-ci.yml .github/workflows/release.yml` exits 1). Its cargo-deny half has had a LOCAL successor since `dd95374f7`: the non-blocking `supply chain advisories (advisory)` leg in `scripts/check.sh`. Its cargo-audit and container-scan halves run nowhere |
| `android.yml` | 🟢 **LIVE** (restored 2026-09-22, tag + dispatch only) | tag push (v*) + `workflow_dispatch` | Builds the Android APK for the tablet client (`apps/mobile-tauri`). Restored from `attic/` to close an ADR #57 gap: nothing in CI compiled the Android target, so a regression in the JNI signing-certificate read (§2.1) would have been caught by a person rather than a pipeline. **Not a merge gate** — no PR trigger — so a workflow that cannot be exercised locally cannot block anyone. The retired copy needed **corrections, not a rename**: paths (`apps/tablet-client` → `apps/mobile-tauri`, P11), JDK 17 → 21 (the guide pins 21), an explicit NDK install (its own header blamed the NDK toolchain for the stub), and no `tauri android init` (the scaffold is committed) or separate UI build (it moved into `beforeBuildCommand`). **Since 2026-12-14 it also feeds the Android auto-updater**: on a `v*` tag it generates `latest-android.json` from the built APK and attaches both to the release `release.yml` creates. That closes a gap where the manifest was specified in a plan, parsed by a 539-line client, and produced by nothing — `check_app_update` fetched `/releases/latest/download/latest-android.json` and got a 404 on every device. The job keeps `contents: read` at workflow level and widens to `contents: write` + `id-token: write` + `attestations: write` only in its own block, for that upload and the provenance attestation over the APK + `latest-android.json` (no other published asset class is attested by `release.yml`). The generator reads the ABI out of the APK's own `lib/<abi>/` entries rather than trusting a flag, so a build that stopped shipping arm64 cannot be published as an arm64 update. **On a `v*` tag it runs `check-release-version.mjs` before the build** (tag ↔ app versions ↔ CHANGELOG heading), and its manifest step refuses a `tauri.properties` `tauri.android.versionName` that disagrees with the tag version. |
| `ios.yml` | 🔴 retired `.bak` | push/PR to main | iOS build |
| `e2e-pr.yml` | 🔴 retired `.bak` | PR to main | E2E on PRs |
| `deploy.yml` | 🔴 retired `.bak` | push to main | Backend deploy to Northflank (`name: Deploy Backend (Northflank)`, `deploy.yml.bak:46`) — the predecessor of `dev-ci.yml#northflank-deploy`, not a website deploy |
| `docker-digest-drift.yml` | 🟢 **LIVE** (restored 2026-10-24 from `attic/docker-digest-drift.yml.bak`) | schedule (weekly, Monday 05:00 UTC) + `workflow_dispatch` | Docker digest drift check — re-resolves all **12** `image:tag@sha256:` pins and, on drift, **opens an issue** rather than failing a branch. Advisory by design: the images use moving tags (`bookworm-slim`, `2-alpine`, `16-alpine`, `7-alpine`) so their index digest is expected to move — caddy alone moves ~4x a month — and a blocking job would be permanently red, which is the failure this file exists to prevent. One job, `check`; three steps (checkout, run the gate, `if: failure()` open an issue). Restored because pins were rotting with **nothing alerting**: on 2026-10-23 a by-hand run found 7 drifted references across 5 images, the oldest pinned artifact four months stale, and one of them (debian) security-relevant. The gate itself fails closed (exit 2) when its pin pattern matches nothing, so a scan reading zero files cannot report a clean supply chain. |
| `docker-persistence.yml` | 🔴 retired `.bak` | schedule | Docker persistence check |
| `website.yml` | 🟢 **LIVE** (restored 2026-09-24 from `attic/website.yml.bak`, which stays as the historical copy) | `push` → main (path-filtered: `website/**`, `prototypes/**`) + `workflow_dispatch` | Builds the Astro site, runs its typecheck/tests/link/SEO gates, then deploys it with `scripts/release/wrangler-deploy.sh` and verifies one origin per declared route. One job, `deploy`; **no PR trigger** — `dev-ci.yml#website` already gates PRs. The retired copy's docs-portal half (Rust + mdBook into `public/docs-portal`) is deliberately not restored: production does not serve the portal (`/docs-portal/intro.html` → 404) |

> **Why `release.yml.bak` is called out rather than just listed.** Every other retired file has
> no live counterpart, so a stale `.bak` there is dead weight. This one is the retired version
> of a pipeline that RUNS, sitting in the same directory as the live file, differing by 4
> lines (512 vs 516). `release.yml` was restored on 2026-09-04 by `3b10ea3a2` from git history
> rather than by renaming the `.bak` back, so `23c963303`'s retirement copy survived it. Two
> concrete costs: `grep -rn` or tab-completion on `release.yml` hits both files, and anyone
> reviving the retired mobile pipelines from this directory has to notice which of two
> `release.yml*` files they are editing. GitHub itself is unaffected - it only reads
> `*.yml`.
>
> **CODE/CONFIG FINDING, recorded not fixed**: `release.yml.bak` should probably be deleted
> (its content is recoverable from `23c963303`'s parent) or renamed to something that cannot
> collide, like `release.yml.pre-restoration`. Deleting a tracked file in the CI directory is
> not a documentation repair, so it is left to whoever owns the pipeline.

---

## Gate Vocabulary

The gate vocabulary is defined in `scripts/gates.json` and shared by:
- `.github/workflows/dev-ci.yml` (live CI jobs)
- `.github/workflows/release.yml` (live tag jobs)
- `scripts/check.sh` (full local matrix, run by hand — explicitly not what pre-push runs)
- `scripts/checks/check-ui.mjs` (`npm run check:all`)
- `scripts/verify/verify-ci-docs-drift.py` (this document)

Every gate has:
- **id** — stable identifier
- **label** — human-readable name
- **status** — `required` | `advisory` | `required-on-push` | `retired`
- **runners** — which local runners declare it (`check.sh`, `check:all`)
- **ci** — workflow + job mapping (for CI enforcement); **absent when nothing
  enforces the gate**, which is what makes `retired` expressible
- **budget_note** — required on any required gate added after the gate-budget
  baseline freeze (2026-12-25); see "The gate budget" under Adding a new gate

### Status semantics

| Status | Meaning | Workflow enforcement |
|--------|---------|---------------------|
| `required` | Must pass on every PR and push | Job has NO `continue-on-error` |
| `advisory` | Reports status, never blocks merge | Job/step HAS `continue-on-error: true` |
| `required-on-push` | Advisory on PR, required on push | Job has conditional `continue-on-error: ${{ ... }}` |
| `retired` | **Enforces nothing today.** Recorded so the check is not silently forgotten. | No `ci` block at all — the checker REJECTS a `retired` gate that carries one |

`retired` was added when R36-10 closed. Before it, the vocabulary could express
"blocks", "reports" and "blocks on push" but not "does not run", so 16 gates whose
workflow had been retired to `.bak` had nowhere honest to go and stayed marked
`required` — pointing at a file GitHub never executes. Restoring any of them means
adding the job back and flipping the status; the `_note` on each entry records
where it went and what still covers it.

---

## Local runners

### `scripts/check.sh` (bash)

Full local matrix mirroring CI, run by hand (not the pre-push hook). **The numbered list below is a SUMMARY of the load-bearing legs, not the full step set:** the script makes **260** `step` invocations as of 2026-12-25 (re-derive: `grep -cE '^\s*step "' scripts/check.sh` → 260), of which many are the `--self-test` twin of the leg above them. Read the script as the authority and this list as orientation — it named twenty-seven items until 2026-10-11 under the word "Comprehensive", which a reader could reasonably mistake for the whole gate. The legs below are the ones whose failure most often explains a red pre-push:
1. `cargo fmt`
2. `cargo clippy --workspace`
3. No raw params (ADR #7)
4. Architecture boundaries
5. No hardcoded money format
6. `cargo nextest run --workspace`
7. Migration smoke
8. Skill drift guard
9. Skill drift guard self-tests (bats; warn-skips when bats is absent)
10. Panic inventory
11. IPC registration parity
12. IPC invoke payload parity
13. `npm ci` + UI lint/typecheck/test
14. i18n lint
15. FTL dedupe
16. Feature registry parity
17. Topology contract parity
18. Plugin-guide parity
19. Windows config drift
20. Release toolchain self-tests
21. Healthcheck script test
22. CI docs drift
23. Optional: Docker build (`--docker-dry-run`)
24. `cargo deny check` — supply-chain advisories, **advisory**: prints PASS / SKIP / WARN and never fails the matrix (added `dd95374f7`; Rust only, no workflow, not in pre-push)
25. Records index freshness — `node scripts/dev/generate-records-index.mjs --check` (added 2026-09-23 by the documentation audit; its CI twin runs in `ci-docs-drift`, where the companion dead-ref step is blocking Required)
26. ADR status drift — `python3 .agents/skills/docs-auditor/scripts/check-adr-status.py` (added 2026-09-24, audit open item 2; check.sh-only, no workflow — the same local-only shape as the auditor self-tests gate)
27. Website route links — `python3 .agents/skills/docs-auditor/scripts/check-site-links.py` (added 2026-09-24, audit open item 4; check.sh-only, no workflow — local-only like items 24's local leg and 25)

### `scripts/checks/check-ui.mjs` (Node, cross-platform)

`npm run check:all` from `ui/` directory. Runs:
0. Data-testid compliance
1. ESLint
2. TypeScript typecheck
3. Unit tests (vitest)
4. i18n lint
5. FTL dedupe
6. Bundle budget
7. E2E tests (if Docker available)
8. Perf smoke (if Playwright available)

---

## Adding a new gate

### The gate budget

Required gates only ever accumulated — 148 at the 2026-12-25 baseline freeze,
each added for a locally good reason, none asked what it displaced. So a new
required gate (status `required` or `required-on-push`) must name its trade in a
`budget_note` field on its `scripts/gates.json` entry:

- `replaces <gate-id>: <why>` — the named gate stays in the manifest but is no
  longer required (retired or demoted in the same change). The required count
  stays flat and the baseline does not move.
- `net-new: <why nothing existing covers this>` — and `required_gate_count` in
  `scripts/gate-budget-baseline.json` is bumped in the **same commit**, so the
  growth is a reviewed act rather than drift. Do not add the new id to
  `grandfathered_required_ids`: that list is the frozen pre-rule roster, and
  the note is the permanent record of why the count grew.

`scripts/verify/verify-gate-completeness.py` enforces both arms — a required
gate outside the grandfathered roster with no (or a malformed) `budget_note`
fails, and a required count above the baseline fails even with a valid note.
It runs as the existing `gate-completeness` gate (`check.sh` steps
`gate completeness` + self-test, `dev-ci.yml` `static-gates`), so the budget
rule added no gate of its own. Advisory gates owe no note until promoted to
required; retiring a gate without replacement drops the count below the
baseline and does not fail, but lower `required_gate_count` in that commit to
keep the ratchet tight — and any gate later spending the headroom still owes
a `budget_note`.

1. Add entry to `scripts/gates.json` with `id`, `label`, `status`, `runners`, and `ci` mapping — plus a `budget_note` if it will be required (see above)
2. Add the gate declaration to `scripts/check.sh` and/or `scripts/checks/check-ui.mjs`
3. Add the corresponding job to the appropriate workflow (`.github/workflows/*.yml`)
4. Update this document (`docs/operations/ci-pipeline.md`) — the Job Matrix and Pre-Merge Validation Gates tables
5. Update the job list in `docs/records/releases/checklist.md` — it is checked too, and omitting a live job is a finding. ⚠️ **This path read `docs/releases/checklist.md` until 2026-10-11**; the directory was moved to `docs/records/releases/` on 2026-10-02 by the docs restructure, so the instruction pointed at a file that no longer existed. The finding it describes was real — the checklist does carry a job list — but **nothing mechanically grades that list today**: neither `scripts/verify/verify-ci-docs-drift.py` nor `scripts/verify/verify-agents-mirrors.py` carries a checklist job-list rule, so keeping it current is a human obligation.
6. Run `python3 scripts/verify/verify-ci-docs-drift.py` and `python3 scripts/verify/verify-gate-completeness.py` locally to verify — the second grades the gate budget as well as roster completeness

---

## Retiring a gate

A check that no longer runs anywhere must say so. Do **not** leave it `required`
while pointing at a workflow that GitHub never executes — that is the state
`gates.json` was in for 16 of 47 gates, and it is why R36-10 exists.

1. Set `"status": "retired"` and **remove the `ci` block entirely**. The checker
   rejects a `retired` gate that still carries one, so the status cannot be used
   to mute a finding.
2. Add a `_note` saying where the check went and what, if anything, still covers
   it. Retiring is a factual claim about today, not a policy verdict about
   whether the check should exist.
3. Run the checker. `gates.json` should now report the gate under "marked retired
   and claim no CI enforcement".

Restoring a retired gate is the reverse: add the job, put the `ci` block back,
flip the status, and delete the `_note`.

---

## Removing a gate

1. Remove from `scripts/gates.json`
2. Remove from `scripts/check.sh` and/or `scripts/checks/check-ui.mjs`
3. Remove or disable the corresponding workflow job
4. Update this document
5. Update the job list in `docs/records/releases/checklist.md`
6. Run `python3 scripts/verify/verify-ci-docs-drift.py` to verify

---

*Generated and maintained by the kasir.mu team. Last verified by `verify-ci-docs-drift.py`.*

>
> **Dated pointer correction (2026-09-14).** The 2026-09-08 stamp above cites the
> `northflank-deploy` `needs:` list at `dev-ci.yml:656`; that line is `runs-on:
> ubuntu-latest` today and the list reads at `dev-ci.yml:657` (`sed -n '654,657p'
> .github/workflows/dev-ci.yml`). The stamp stands verbatim per this file's convention.
> Three LIVE pointers were repointed in the same pass, each re-read off the workflow: the
> skill-drift-guard step `:472-473` -> `:469-470`, the unified-healthcheck step `:475` ->
> `:471-472`, and the deploy `if:` `:668` -> `:695` (that one moved because `040435d11`
> added 27 comment lines inside that job). Verified still correct and therefore NOT
> touched: `:657` `needs:`, `:658-691` the exclusions comment, `:695` the `if:`, `:6-7` the
> push trigger, `:693-694` the `NORTHFLANK_API_TOKEN` comment, `:407` the drift step's
> `[ "$status" = "PASS" ]`, `:336` inside `i18n`, and `:194-197` in `cargo-check`.
>
> **Dated pointer correction (2026-09-24, time-to-red split).** Every `dev-ci.yml:NNN`
> pointer written above this line is now STALE, and they are deliberately not rewritten
> one by one. The split added a `concurrency:` block, a `rust-fmt` job, and two new jobs
> (`go-gate`, `ipc-parity`) whose comment blocks are themselves long, so the whole file
> shifted by roughly 150 lines — a mechanical rewrite of the numbers would be a claim of
> verification this pass did not perform on each one. Read job and step NAMES as the
> stable reference and re-derive a line number with `grep -n` before citing it; the two
> rows whose *content* changed, not just their pointers, are the `northflank-deploy` row
> (its `needs:` list gained three entries) and the `dev-ci.yml` inventory row (the total
> went eleven -> fourteen at that point in time, and reads nineteen today). Verified by re-reading the workflow: the job set, the deploy `needs:` list,
> the `go` route output and the `all()` helper, all of which `verify-ci-docs-drift.py` and
> `scripts/tests/test-ci-routing.sh` now check mechanically.

> last audited 20-12-26 by docs-auditor

<!-- Audit stamp: 2026-12-18 · updater lane · status: ACCURATE AFTER REPAIR (1) · version lock: 0.0.42 · Repaired 2026-12-18: the draft→published checklist item now notes release-publish waits for android.yml's APK + latest-android.json and cross-checks the Android manifest URLs before publishing. Earlier stamps kept below. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · Full audit; the prior 2026-09-29 body is merged at the bottom as original evidence. · MAJOR — THE DOCKER BUILD COMMAND NAMED AN IMAGE TAG NO SCRIPT IN THE TREE PRODUCES. The build-verification item read `docker build -f ops/docker/Dockerfile.server -t oz-pos-cloud:latest .`, a pre-rebrand tag. Measured: Dockerfile.server:8 documents `kasirmu-cloud:latest` for a prod image, scripts/check.sh:1133 builds `kasir-cloud:local` for the size gate below this very item, and docs/plans/_done/done-todo-rebrand.md:351 records the rename `oz-pos-cloud:local -> kasir-cloud:local`. Repointed to the local gate's tag, with a note that the tag is the operator's choice and naming both of the repo's own spellings. · MINOR 1 — the changelog output path `docs/releases/CHANGELOG-{version}.md` -> docs/records/releases/, the 2026-10-02 move. · MINOR 2 — the same pre-move spelling appeared in the desktop-only banner's changelog reference; it is inside the dated marker and left as evidence. · VERIFIED AND ALL STILL EXACT: release.yml is LIVE with exactly release-validate/release-build/release-publish; release.yml.bak no longer exists (four Tauri targets, updater manifests, checksums, provenance); the five release scripts the pipeline calls all exist; plugins.updater.pubkey is present in tauri.conf.json; verify-release-workflow.py guards the two caveats and is wired at dev-ci.yml:1198; the ten-job list in the Pre-Release item matches dev-ci.yml's job names (now nineteen plus push/run); UPDATER_PRIVATE_KEY is the one required secret. · NOT re-measured: the signing configuration, the provenance attestation, or the checklist steps themselves — a checklist's value is in being followed, and those need a real release. The prior 2026-09-29 body follows. -->
<!-- PRIOR AUDIT BODY (2026-09-29, preserved as plain text; delimiters stripped) — Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file, with a prior marker re-verified rather than replaced. A release checklist is the most operationally load-bearing document class in the repository: everything else here misleads a reader, and this one stops a release or ships a broken artefact. That is why it was checked against the workflow rather than read for prose quality. · THE HEADER LOOKS LIKE A STALE CLAIM AND IS NOT, which is worth recording because this campaign nearly filed it as a false positive. The document opens by saying the release workflow was renamed out of the way and that a tag push triggered nothing for a whole cycle — a description that reads as a live outage until you read the rest, which states it was RESTORED as a desktop-only pipeline, naming the release it landed in, the three Tauri targets, signed updater manifests, checksums, provenance, and the Release publication. All of that verifies: the workflow is live, its jobs are the validate, build and publish sequence the table describes, and the desktop-only framing matches the workflow's own scope statement. A prior auditor had already caught the same thing — that stamp's title records it supersedes a staleness finding caused by an infrastructure change, which is the correct way to record a claim that was temporarily true and was then fixed. · THE ONE ADJACENT STALENESS, recorded rather than repaired because it is out of scope. The live workflow's own header still describes the mobile targets as retired backup files. That is no longer accurate — the Android workflow was restored after this checklist was written, the same restoration this campaign documented when it corrected the Android keystore guide. But the file needing that correction is a workflow rather than a document, and this campaign's scope is the documentation tree. The checklist's DESKTOP-ONLY claim remains correct regardless, because the release workflow still does not build mobile even though a separate workflow now does. · NOT re-measured: the checklist's own steps, the signing configuration, the updater public key it references, or the provenance attestation. Those require a real release, and a checklist's value is in being followed rather than audited. What is established is that the document describes the pipeline that exists rather than the one that briefly did not. · Prior marker retained; footer re-dated to match the new stamp. -->
# Release Checklist — kasir.mu

<!-- Superseded audit marker (2026-09-04 · DSH, body kept verbatim) · retained · status: ACCURATE · version lock: 0.0.36 · supersedes the same-day STALE-BY-INFRA-CHANGE stamp, whose central claim had become false in the other direction: it asserted "the release pipeline is not currently running" and "tagging v* triggers nothing", which was true when written and is not any more -- release.yml was restored desktop-only under R36-11. Re-verified this pass against the workflows rather than against prose: dev-ci.yml has exactly the 10 jobs listed in the Pre-Release item, release.yml has exactly release-validate/release-build/release-publish, the five scripts the pipeline calls all exist (check-release-version.mjs, check-updater-compat.mjs, generate-latest-json.mjs, verify-updater-signature.mjs, verify-windows-config.py), and plugins.updater.pubkey IS present in tauri.conf.json. The two caveats in the warning block are code-falsifiable and are now guarded by scripts/verify-release-workflow.py; mobile automation is NOT, and remains stated as manual. Size targets (<100MB/<80MB/<5MB) and smoke-test steps remain operational, not code-falsifiable  RE-AUDITED 2026-09-09 by DSH (docs-auditor): the version-gate item asserted CI no longer enforces it, citing release.yml as .bak. release.yml is LIVE (470 lines) and its release-validate job runs node scripts/check-release-version.mjs on the tag ref plus --self-test; the retirement was reversed by 3b10ea3a2 on 09-04, the same date this page was last stamped ACCURATE, so the audit was true the moment it was written and false the moment the restoration landed. Corrected in place, with the manual step kept as the first instruction and the reason for reading the live file rather than trusting the .bak sibling. Swept the rest of this page's CI claims against both files at the same time; see the footer date. -->

> Follow these steps in order for every release. Mark each item as completed.

> ## ⚠️ The release pipeline is desktop-only
>
> `release.yml` was renamed to `release.yml.bak` by `23c96330` on 2026-09-02 with
> an empty commit message and nothing replaced it, so for a whole release cycle
> pushing a `v*` tag triggered no workflow at all. It was **restored in 0.0.36 as
> a desktop-only pipeline** (R36-11): three Tauri targets, signed updater
> manifests, checksums, provenance, GitHub Release.
>
> | Checklist step | What actually happens |
> |---|---|
> | `git tag -a vX.Y.Z` + push | runs `release.yml`: `release-validate` → `release-build` → `release-publish` |
> | Desktop installers built + attached | ✅ Linux (AppImage/deb), Windows (NSIS/MSI), macOS (dmg) |
> | `latest.json` / `beta.json` | ✅ generated, signed, verified against the committed pubkey |
> | SHA-256 + provenance attestation | ✅ installers, macOS updater payload, manifests, checksum file and install scripts |
> | **Mobile APK + `latest-android.json`** | ✅ `android.yml` on `v*` tags; **iOS IPA** 🔴 no live workflow — build and attach by hand |
> | **Container images at release time** | 🔴 dropped from this workflow; backend images are built by Northflank on deploy |
>
> **Two things to check before trusting a release:**
>
> 1. **`UPDATER_PRIVATE_KEY` must be configured as a repository secret.** Without
>    it `release-build` hard-fails: the bundler signs the updater payload during
>    `cargo tauri build` and will not emit it unsigned. That is deliberate, and
>    the static gate (`scripts/verify-release-workflow.py`) exists partly to
>    stop anyone making it optional again. `release-publish` never sees the key.
> 2. **A `v*` tag refuses to build unsigned (G7.2 pilot signing gate).**
>    `release-validate` fails the tag before any build unless Windows has
>    one complete signing route (`UPDATER_CERT` or the full SignPath
>    token + variables), macOS has the Developer ID pair, and one complete
>    notarization route is configured. If SignPath is the only Windows
>    route and it fails, the Windows leg fails rather than uploading
>    unsigned installers.
> 3. **A `v*` tag also refuses an unsigned Android APK.** `android.yml`
>    fails before building unless `ANDROID_KEYSTORE_BASE64`,
>    `KEYSTORE_PASSWORD` and `KEY_ALIAS` are all set, and verifies the
>    built APK with `apksigner` (a debug certificate fails too). Only a
>    `workflow_dispatch` compile check may build unsigned from this
>    workflow; the separate manual `desktop-package-dev.yml` unsigned
>    desktop installers and Android debug APK may be published only to
>    the labelled rolling `dev-builds` prerelease, never to a versioned
>    release (ADR-79 amendment 2026-12-29).
>
> The build/sign/publish path itself **cannot be verified without a real tag
> push**, so treat the first release after any change to this file as a dry run.
> What *is* verified automatically, on every change to the release toolchain or
> the updater pubkey, is `dev-ci.yml#release-readiness` — it proves the
> signatures this pipeline emits are accepted by the real Tauri client verifier
> and that a tampered installer is rejected. That check previously ran nowhere.


## Pre-Release

- [ ] All CI jobs pass — `dev-ci.yml` jobs are `changes` (path router),
      `website`, `rust-fmt` (cargo fmt --check, in a job of its own so a
      formatting nit reports in ~20s), `cli-build` (release CLI build + black-box suite, ubuntu/macos/windows matrix) (advisory since the owner ruling of 2026-12-28; no aggregator grades the matrix, a red CLI leg is signal to read before release, not a merge gate), `ops-validate` (compose/installer validation), `dependency-audit` (advisory dependency auditing), `cargo-check` (runs cargo check with
      all targets and all features), `cargo-clippy` (runs cargo clippy across
      the workspace with all targets and denies warnings; added 2026-09-25 by
      C25 — the old text here said clippy was local-only and not a CI step,
      which stopped being true when the job landed),
      `rust-doc` (runs `cargo doc --workspace --no-deps` under the
      `RUSTDOCFLAGS: -D warnings` env line; added 2026-09-28 by P2-4. Rustdoc
      does not read `RUSTFLAGS`, so a broken intra-doc link had never been a CI
      failure even though `RUSTFLAGS: -D warnings` had been set since P2-1 —
      measured 2026-09-28, the command failed with 295 errors across 20 crates.
      The job and the env var landed in ONE commit on purpose: setting the
      variable with no `cargo doc` invocation would have been a dead setting
      that reads like a gate),
      `fuzz-typecheck` (compiles the eleven targets under `tools/fuzz` with
      `--all-features`; added 2026-09-27 by P0-3. It does NOT run the fuzzers —
      libFuzzer + AddressSanitizer has no MSVC runtime in the nightly toolchain,
      so the linked build is Linux-only and a fuzz run needs a budget this gate
      does not claim. It exists because all four of the fuzz crate's path
      dependencies had been pointing at a directory that does not exist, which
      killed `cargo fuzz build` at manifest load and left every target
      uncompiled with nothing to report it),
      `coverage-floors` (six shards running the instrumented suite and uploading profraw; grading moved to `coverage-floors-gate` below, against
      `scripts/coverage-floors.json`; added 2026-09-27 by P1-2. Coverage
      instrumentation had existed for a long time while enforcement did not —
      `scripts/coverage.sh` printed a percentage and exited 0 whatever it was.
      The floors are a ratchet two points below the 2026-09-27 measurement, and
      they are PER-CRATE because a workspace average hides the risky crate),
      `coverage-floors-gate` (merges the six coverage shard profraw sets
      and grades the floors under the required Coverage Floors context),
      `cargo-nextest`,
      `cargo-nextest-gate`,
      `rls-cutover-acceptance` (builds a throwaway database from the generated
      Postgres schema, runs both cutover scripts, logs in as the application
      role and requires an enforced posture; superuser service role required),
      `ui-test` (typecheck → lint → vitest → tz-invariance), `i18n`,
      `release-bridge-test` (push-only; runs `cargo nextest run -p
      kasirmu-bridge --release`. Since the 19-09-26 ruling the release profile
      is where a `BOOTSTRAP_FREE`-signed row on a paid tier stops verifying — a
      free-tier one loads in both profiles — so a debug-green run says nothing
      about the paid fixtures),
      `ci-docs-drift`, `static-gates` (architecture boundaries, money format,
      windows config, skill drift, healthcheck, panic inventory, release
      workflow validation, and the other cheap Python/shell gates; the Go and
      IPC steps left this job on 2026-09-24),
      `go-gate` (gofmt, go vet, go test -short on license-server; path-gated on
      the new apps/license-server/ route), `ipc-parity` (the IPC parity checker
      and its self-test; path-gated on rust or ui),
      `release-readiness` (updater signing chain), `northflank-deploy`, `migration` (SQLite migrate-up smoke + idempotency on a scratch database).
      `release.yml` is live again as of 0.0.36 (desktop-only): `release-validate`
      → `release-build` → `release-publish`. It runs on a `v*` tag, not on a PR,
      so nothing here proves it works — see its header comment for what is and is
      not verified. `verify-ci-docs-drift.py` checks this list against the
      workflows.
- [ ] `cargo nextest run --workspace --all-features --profile ci` passes locally
- [ ] `cd ui && npm run typecheck && npm run lint && npm run test` passes locally
- [ ] `bash scripts/lint-i18n.sh` clean (no duplicate FTL keys, no verbatim ID bundles)
- [ ] Changelog generated at `docs/records/releases/CHANGELOG-{version}.md` with all changes since last release
- [ ] `## [{version}]` heading present in canonical `CHANGELOG.md` (the release version gate `node scripts/check-release-version.mjs v{version}` passes locally)
- [ ] Version bumped in: `Cargo.toml` (workspace), `ui/package.json`, `tauri.conf.json` files (via `scripts/bump-version.ps1 {version}`)
- [ ] Breaking changes documented with migration guide if needed

## Build Verification

- [ ] Docker image builds: `docker build -f ops/docker/Dockerfile.server -t kasir-cloud:local .`
      (the tag is the operator's choice — `Dockerfile.server:8` documents `kasirmu-cloud:latest` for a
      prod image and `scripts/check.sh:1133` builds `kasir-cloud:local` for the size gate. The earlier
      text here said `oz-pos-cloud:latest`, a pre-rebrand tag no script in the tree produces.)
- [ ] Docker image size < 100 MB
- [ ] Desktop **installers** build (raw `cargo build --release` is not a release artifact):
  - Linux: `cargo tauri build --bundles appimage,deb` (needs `TAURI_SIGNING_PRIVATE_KEY`; wrap the seed with `scripts/updater-key-from-seed.py`)
  - Windows: `cargo tauri build --bundles nsis,msi` (code-signed when `UPDATER_CERT` is set; also needs `TAURI_SIGNING_PRIVATE_KEY`)
  - macOS: `bash scripts/build-dmg-macos.sh` — wraps `cargo tauri build --bundles app,dmg`
    with `CI=true` (the bundler's own non-interactive path, which makes create-dmg skip
    its Finder AppleScript) and then verifies the DMG: hdiutil checksum, mount, bundle id,
    version parity, Applications symlink, exec arch, and signing posture. The raw command
    fails at the last step on any host that has not granted Automation access to Finder
    (`AppleEvent timed out (-1712)`), after spending the full compile. The bundle list
    includes `app` on purpose: with `dmg` alone the bundler builds the .app but emits no
    updater payload (`*.app.tar.gz`), so `latest.json` would have nothing to point at.
    The script fails closed before compiling when `TAURI_SIGNING_PRIVATE_KEY` is unset
    (wrap the seed with `scripts/updater-key-from-seed.py`) and checks the signed payload
    exists after the build; `--skip-updater-signing` builds a DMG-only local copy with
    `createUpdaterArtifacts` disabled.
    Locally the build is ad-hoc signed and not notarized unless you export a Developer ID
    (`APPLE_SIGNING_IDENTITY`; notarization additionally needs either the
    `APPLE_API_KEY`/`APPLE_API_ISSUER`/`APPLE_API_KEY_PATH` trio or
    `APPLE_ID`/`APPLE_PASSWORD`/`APPLE_TEAM_ID`). CI now consumes the same variables
    through repository secrets — see the "Desktop (`release.yml`)" table in
    `first-release-runbook.md` — and fails closed if signing is configured without
    notarization credentials.
- [ ] Desktop binary size < 80 MB
- [ ] UI bundle builds: `cd ui && npm run build`
- [ ] UI bundle size < 5 MB

## Updater Manifest (RELEASE-04)

- [ ] Release contains `latest.json` + `beta.json` (matching `tauri.conf.json` updater endpoints)
- [ ] `node scripts/generate-latest-json.mjs --self-test` and `node scripts/verify-updater-signature.mjs --self-test` pass
- [ ] `node scripts/verify-updater-signature.mjs latest.json <platform> <payload>` verifies for every shipped platform — the **payload**, i.e. `kasir.mu.app.tar.gz` on macOS (not the `.dmg`), the `.AppImage` for `linux-x86_64`, the `.deb` for `linux-x86_64-deb`, the `.msi` for `windows-x86_64-msi`, and the `.exe` for `windows-x86_64`
- [ ] The macOS updater payload `kasir.mu.app.tar.gz` is attached to the release (both `darwin-*` keys point at it; without the file every Mac's update URL 404s)
- [ ] `UPDATER_PRIVATE_KEY` secret derives to the pubkey embedded in `tauri.conf.json` — the build signs with it and fails when it is missing (the workflow fails otherwise)
- [ ] Release contains `SHA256SUMS.txt` and provenance attestations covering the exact installers, the macOS updater payload, both manifests, `SHA256SUMS.txt` itself and the install scripts

## Smoke Test

- [ ] App launches without errors
- [ ] Login flow works (PIN entry → workspace picker → POS screen)
- [ ] Basic sale works (add product → pay → receipt)
- [ ] Settings page loads and saves
- [ ] Offline mode works (disable network, complete sale)

## Release

- [ ] Git tag created: `git tag -a vX.Y.Z -m "Release vX.Y.Z"`
- [ ] Version gate verified **manually**: `node scripts/check-release-version.mjs vX.Y.Z`
      passes locally. Do this anyway even though CI now enforces it: the gate is a
      `release-validate` job in the **live** `.github/workflows/release.yml`, which runs
      `node scripts/check-release-version.mjs "${{ github.ref_name }}"` on a tag push (and
      its `--self-test` alongside).

      > ⚠️ **This item was wrong until 09-09-26.** It claimed the job "used to" enforce the
      > gate and that "pushing the tag does not run it," because `release.yml` had been
      > retired to `release.yml.bak` by `23c96330`. That is no longer the state of the repo:
      > `3b10ea3a2` restored `release.yml` on 09-04 as desktop-only (R36-11), so the
      > automation this checklist describes **is** live again — which is also why the file
      > carries two near-identical release workflows today (`release.yml` 470 lines,
      > `release.yml.bak` 512 lines, and the version step appears in both). Reading the
      > `.bak` and concluding the gate is dead, or reading the live file and concluding the
      > mobile builds are back, are the same mistake in opposite directions; the DROPPED-vs
      > header comment in the live file is what distinguishes them.

      A stale "CI does not check this" claim is not a safe default: it teaches the releaser
      that the version lock is unpoliced, when a mismatched tag now fails the pipeline.
- [ ] GitHub Release created (draft → published only after asset inventory passes and the Android APK + `latest-android.json` are attached and cross-checked)
- [ ] Desktop installers built + attached (AppImage/deb, NSIS/MSI, DMG, macOS updater payload)
- [ ] Mobile APK + `latest-android.json` attached by `android.yml`; iOS IPA attached by hand (no live iOS workflow)
- [ ] Rollback verified: previous version installer reinstalls cleanly on a test terminal (see `release-process.md`)
- [ ] Release announced to team/channel

> last audited 18-12-26 by docs-auditor

> The static verifier (`scripts/verify/verify-release-workflow.py`, incl. `--self-test` mutations) pins the G7.2 signing gate: softening it to a warning, dropping a route check, moving it out of `release-validate`, or dropping the Android `apksigner`/debug-cert refusal all fail verification.

# Dev-machine audit — macOS, 2026-12-24

<!-- Audit stamp: 2026-12-24 · lead · status: MACHINE CAPABLE, FOUR GAPS (one fixed here) · Branch 0.0.43.
Scope: prove this Mac can run every kasir.mu CI gate and both app builds, measured from the
WORST shell (non-login, no profile sourced) rather than from an interactive terminal.
Method: raw measurement only — every row below was executed on this host; nothing is inferred
from docs. Code-state findings (F3, F4) are reported, not repaired: they belong to the owning
lanes. Host: macOS 26.5, Apple M4 Pro (12 cores), 24 GB RAM, 321 GiB free internal, 1.8 TiB
external SSD (APFS). Original audit measured at HEAD d7035f7f5; HEAD moved to ca119c0ad during
that pass. Follow-up configuration checks ran in the shared tree at HEADs 67b8ed1f1a5a and
712168903215; the latter still omits the KDS test source. -->

## Verdict

The machine demonstrated that it can run the original audited gates, including the full
E2E suite (612 tests), the Tauri desktop bundle, and an Android APK. Cold builds were fast
(2m17s cold workspace check) and the external SSD was not a bottleneck. This follow-up
revalidated the current shared working tree: `cargo check --workspace --all-targets
--all-features` and `cargo clippy --workspace --all-targets -- -D warnings` pass with the
current uncommitted files; these results are not clean-HEAD proof. Node 26 is now selected by
`.nvmrc` and all seven live workflow selectors; Android preflight now discovers the installed
JDK/SDK/pinned NDK from a clean non-login shell. Rust changes belong to a concurrent lane and
were not edited here. Hooks remain disabled because the current HEAD lacks the KDS test file.

The original machine gaps and remaining validation are tracked below:

| # | Gap | Severity | Status |
|---|---|---|---|
| F1 | Rust toolchain invisible to non-login shells (hooks, agent shells, editors) | **Blocker** | **Fixed** — shims symlinked into `/opt/homebrew/bin` |
| F2 | Pre-commit step 9 failed from any shell without a hand-exported PATH | Blocker | Fixed by F1, re-verified |
| F3 | Current HEAD omits `kds_lines_tests.rs`, so a clean checkout cannot compile | **High (code)** | Still open at HEAD `712168903215`; owned by the concurrent Rust lane |
| F4 | Clippy was red at the historical audit HEAD (23 lints) | High (code) | Current shared worktree Clippy passes; clean-HEAD status remains unverified while F3 is open |
| F5 | Android env discovery in non-login macOS shells | Medium | Fixed in `scripts/android/android-preflight.sh`; clean-env test passes |
| F6 | `core.hooksPath` unset in this clone | Medium | Intentionally disabled: the exact blocker is still missing from HEAD, and enabling hooks could reject other agents' commits |

## Environment baseline

| Item | Value | Matches pins? |
|---|---|---|
| macOS / CPU / RAM | 26.5 · Apple M4 Pro 12c · 24 GB | — |
| rustup / toolchain | 1.29.4 · active 1.98.1-aarch64-apple-darwin | ✅ `rust-toolchain.toml` = 1.98.1 |
| Rust targets | aarch64-apple-darwin, x86_64-apple-darwin, aarch64-linux-android, x86_64-pc-windows-msvc | ✅ |
| Rust components | clippy, rustfmt, llvm-tools, rust-docs | ✅ |
| Node | v26.15.1 (Homebrew `/opt/homebrew/bin/node`) | ✅ `.nvmrc` and all seven live CI selectors = 26 |
| npm / pnpm | 11.21.3 / 12.30.1 | ✅ engines |
| Python | 3.9.6 (`python3`) · 3.12.16 (`python3.12`) | ✅ gates need 3.12 |
| JDK | 21.0.13.1 (`/opt/homebrew/opt/openjdk@21`) | ✅ |
| Android SDK / NDK | `/Volumes/External/sdk` · NDK 30.0.14904198 | ✅ matches `android.yml:92` |
| Go | 1.27.5 | ✅ |
| Docker | client 29.10.2 / server 29.8.2 (OrbStack) | ⚠️ minor client/server skew |
| Xcode | CommandLineTools only; `xcodebuild` absent | ⚠️ fine for desktop/dmg, blocks iOS |
| Missing utilities | `cmake`, `pkg-config`, `nasm`, `psql`, `pg_config`, `timeout` | ✅ not needed by any gate executed |

Shell matrix (tools resolved, `command -v`): login+interactive zsh **all**; non-login
interactive zsh **all**; `zsh -c` **no `cargo-nextest`**; agent bash **no cargo/rustc**;
clean-env bash **only `/usr/bin/java` (the stub that errors)**.

## Gate parity — what was run, what it cost

| CI job (`dev-ci.yml`) | Local command | Result | Time |
|---|---|---|---|
| `rust-fmt` | `cargo fmt --all -- --check` | PASS | 6.6 s |
| `cargo-check` | `cargo check --workspace --all-targets --all-features` (clean HEAD) | PASS | 16.7 s warm · **2 m 17 s cold** (no sccache) |
| `cargo-clippy` | `cargo clippy --workspace --all-targets -- -D warnings` (follow-up, current shared tree) | PASS — clean-HEAD result unverified while F3 is open | 1.01 s warm |
| `rust-doc` | `cargo doc --workspace --no-deps` | PASS | 38.1 s |
| `cargo-nextest` | `cargo nextest run --workspace --all-features --partition hash:1/3` | PASS 4172/4172 | 4 m 17 s (74 s tests) |
| doctests | `cargo test --doc --workspace` | PASS 14/14 | 1 m 14 s |
| `release-bridge-test` | `cargo nextest run -p kasirmu-bridge --release` | PASS 1672/1672 | 1 m 56 s |
| `fuzz-typecheck` | `cargo check --bins --all-features` in `tools/fuzz` | PASS | 34.1 s |
| `coverage-floors` | `cargo llvm-cov -p kasirmu-logging --summary-only` (tool proof only) | PASS, 76.78 % lines | 9.7 s |
| `migration` | `kasirmu-cli migrate` twice (fresh DB) | PASS, 84 migrations, 2nd run "up to date" | ~2 s |
| `rls-cutover-acceptance` | `bash scripts/db/rls-cutover-acceptance.sh` | PASS — "enforced 31/31 protected tables, 31 granted, as oz_app" | 1.0 s |
| `go-gate` | `go vet ./...` in `apps/license-server` | PASS | 12.2 s |
| `ipc-parity` | `python3.12 scripts/verify/verify-ipc-parity.py` | PASS | ~1 s |
| `ci-docs-drift` | `verify-ci-docs-drift.py` + `verify-agents-mirrors.py` + `test-runner-labels.py` + `test-ci-routing.sh` | PASS, 0 drift / 25-25 routing | ~10 s |
| PG schema drift | `generate-pg-migration.py --check` | PASS (129 tables, 169 indexes) | ~1 s |
| `ui-test` | `npm run lint` · `typecheck` · `test` | PASS — eslint 28.6 s, tsc 2.8 s, **13 740 vitest tests** 117 s | — |
| UI build | `npm run build` · `bundle:check` · `lint:i18n` · `testid:check` | PASS — built 4.2 s, all budgets satisfied | — |
| `i18n` | `bash scripts/dev/lint-i18n.sh` | PASS | ~1 s |
| `website` | `npm run build` (astro) | PASS | 11.3 s |
| `release-readiness` | 4 node `--self-test` scripts (version, updater sig, latest-json, android manifest) | PASS | ~2 s |
| E2E (local suite) | `npm run e2e -- --build` | **PASS 612 / 48 skipped** | 19 m 21 s |

Not executed (and therefore not certified): `static-gates` in full (163 gate entries in
`scripts/gates.json`), the coverage FLOORS comparison (`scripts/coverage-floors.json`), a
from-scratch `npm ci` on Node 26, Windows-target builds, iOS, notarization, and the
`northflank-deploy` job (a deploy, not a local gate).

## App builds

| Build | Result | Time | Artefacts |
|---|---|---|---|
| Tauri desktop, debug | **PASS** | 2 m 01 s | `kasir.mu.app` 155.5 MiB, `.dmg` 35.8 MiB, updater `.tar.gz` 36.9 MiB |
| Android APK, `--apk --target aarch64` | **PASS** | 7 m 49 s | `kasirmu-v0.0.43-universal-release-unsigned.apk` 35 MiB |

Notes. The desktop bundler finishes with `A public key has been found, but no private key …
TAURI_SIGNING_PRIVATE_KEY` — expected locally (release signing lives in CI secrets); the
bundles are still produced. The Android output is **unsigned**, also expected: `android.yml`
decodes a keystore from secrets and an absent keystore yields an unsigned APK (its own comment
says so). Tauri's success banner prints a stale path (`app-universal-release.apk`); the actual
file is the renamed `…-unsigned.apk`.

## Findings in detail

**Follow-up on 2026-12-24:** Node 26 was selected in `.nvmrc` and all seven active workflow selectors; the compatibility floors were left unchanged. Active Node 24 claims in the plan were marked historical/superseded, while full-matrix validation remains open. Android preflight now discovers JDK 21, a valid local SDK and the exact pinned NDK from a clean macOS shell; it supports `-- <command>` for builds under those values. Verified clean discovery, explicit SDK-root handoff, invalid explicit path and invalid project `sdk.dir` rejection, conflicting roots, malformed args, and child exit propagation. Hooks were not enabled because HEAD `ee4cadf78708` still omits `kds_lines_tests.rs`, preventing clean-checkout proof. Rust files are shared-lane work and were not changed.

### F1 — Toolchain invisible to non-login shells (fixed)

`.cargo/config.toml` sets `rustc-wrapper = "sccache"`; cargo invokes `sccache rustc …` and
sccache resolves `rustc` on its own PATH. Homebrew puts the rustup shims in
`/opt/homebrew/opt/rustup/bin`, which only `~/.zprofile`/`~/.zshrc` add — so a hook or agent
shell without that PATH failed with `could not execute process 'sccache rustc -vV'` /
`No such file or directory (os error 2)`, and with sccache off PATH,
`sccache: error: failed to execute compile / caused by: cannot find binary path`.

Fix applied (all guarded, nothing overwritten): symlinks in `/opt/homebrew/bin` →
`/opt/homebrew/opt/rustup/bin/{cargo,rustc,rustfmt,rustdoc,cargo-fmt,cargo-clippy,clippy-driver}`
and `cargo-nextest` → `~/.cargo/bin/cargo-nextest`. `/opt/homebrew/bin` is on the login PATH,
the agent PATH, and the cargo `[env]` PATH. Verified afterwards: a plain agent shell resolves
`cargo 1.98.1`, `rustc 1.98.1`, `cargo-nextest`; `cargo check -p kasirmu-logging` succeeded in
0.99 s with no PATH export.

### F2 — Pre-commit step 9 (fixed by F1)

`env -i … bash .githooks/pre-commit` failed step 9 on the staged crate with
`error: could not execute process 'sccache rustc -vV'`. After F1 the same hook, run from an
agent shell with no exports, passed (`rc=0`, compiled `kasirmu-core` in 3.83 s). The hook's own
Python/rustfmt/cargo lookups already fall back to absolute paths; the missing piece was the
toolchain directory, not the hook logic.

### F3 — HEAD does not compile (code, not machine)

`git show HEAD:crates/kasirmu-core/src/db/kds_lines.rs` declares
`#[path = "kds_lines_tests.rs"] mod tests;` (line 521), but
`crates/kasirmu-core/src/db/kds_lines_tests.rs` is **not in HEAD** — `git cat-file -e` reports
"exists on disk, but not in 'HEAD'", `git log --all -- <file>` is empty, and the commit that
introduced the `mod` (`0626278ca`) never added the file. A fresh checkout therefore fails with
`couldn't read crates/kasirmu-core/src/db/kds_lines_tests.rs`. HEAD had moved to `ca119c0ad`
by the end of the audit and it still does not carry the file. The local tree compiles only
because the file sits in the shared index/worktree. **Owner action: commit that file (it is an
`A` entry in `git status`).**

### F4 — clippy red at HEAD (code, not machine)

At `d7035f7f5`, `cargo clippy --workspace --all-targets -- -D warnings` fails with 23 errors
across the lib and lib-test targets: 12 × `variables can be used directly in the format! string`,
4 × `clone` on `Copy` `Currency`, 3 × `empty String is being created manually`,
2 × `redundant guard`, plus 2 in the lib target. Locations:
`crates/kasirmu-core/src/db/kds_lines.rs`, `kds_orders.rs`,
`sales_tax_tests.rs` (5), `workspaces_lifecycle_tests.rs` (14). The machine runs the gate in
18 s; the red is source state.

### F5 — Android env only in login shells (fixed)

The prior test showed the clean non-login shell lacked `JAVA_HOME`, `ANDROID_HOME`,
`ANDROID_NDK_HOME`, and `cargo-ndk` on PATH. `scripts/android/android-preflight.sh` now discovers
JDK 21, a valid SDK with platform 36 and NDK 30.0.14904198, and the corresponding NDK when vars
are unset; it never overrides explicit values. It adds known tool directories to its own PATH,
prints macOS-shaped remediation, and can run `-- <command>` under the discovered values because
a child process cannot export variables into its parent shell. Verified with `env -i` clean PATH,
explicit SDK-root handoff, explicit-invalid and conflicting-root rejection, malformed-argument early
exit, and child exit propagation. A configured but invalid project `sdk.dir` is rejected rather
than silently replaced by a different SDK.

### F6 — Hooks not enabled in this clone

`git config --get core.hooksPath` is empty and `.git/hooks/pre-commit` does not exist, so the
nine pre-commit steps have never run here. Enabling (`git config core.hooksPath .githooks`) is
the documented opt-in; it was left off because multiple agents commit from this clone and the
gate set is red for code reasons (F3/F4) — enabling it now would block every commit. Enable
after F3/F4 close.

### F7 — Node runtime baseline (resolved)

At the original audit, local Node 26.15.1 passed the UI/E2E/website gates while `.nvmrc` and
five then-counted CI selectors still used Node 24. Follow-up selected Node 26 consistently:
`.nvmrc=26`, all seven live selectors in `dev-ci.yml`, `android.yml`, `website.yml`, and
`release.yml` now say 26. The package engine floors remain `>=22`/`>=22.6` intentionally;
this changes the standard CI/dev runtime, not the declared compatibility floor. A fresh
Node-26 `npm ci` and GitHub-hosted workflow run remain unmeasured.

### F8 — Storage and cache placement (verified, no action)

`sccache` was moved to `/Volumes/External/cache/sccache` (50 GiB cap) earlier today and the old
10 GiB `~/Library/Caches/Mozilla.sccache` was deleted; the cargo target dir is
`/Volumes/External/cache/cargo-target`. Measured here: external volume writes at 1.54 GB/s and
reads at 2.85 GB/s (internal: 3.85 GB/s write). A cold `cargo check -p kasirmu-logging` was
**6.39 s on external vs 7.95 s on internal** — the external target dir costs nothing measurable,
so the earlier "10× slower" figure was noise, not I/O. External is APFS on SSD and is safe for
this workload.

### F9 — utilities absent (informational)

`cmake`, `pkg-config`, `nasm`, `psql`, `pg_config` and GNU `timeout` are not installed. No gate
run here needed them (all native crates built: ring, libsqlite3-sys, zstd, libusb, mlua, bzip2,
lzma, libwebp). `psql` is worth adding only if DB work happens outside Docker.

## Remediation applied in this pass

1. Symlinked the rustup shims and `cargo-nextest` into `/opt/homebrew/bin` (F1) — the single
   change that makes gates runnable from hooks and agent shells.
2. Follow-up changes are recorded below. Rust ownership was explicitly left with the existing
   lane; no Rust files were changed by this audit. Hooks remain disabled because F3 is still
   absent from current HEAD, so a clean-checkout build is not yet proven.

## Reproduce

```bash
# from a NON-login shell, the way a hook or agent sees the world
bash scripts/android/android-preflight.sh          # autodiscovers macOS JDK/SDK/NDK in a clean shell
bash scripts/android/android-preflight.sh -- bash -c 'cd apps/mobile-tauri && cargo tauri android build --apk --target aarch64'
cargo check --workspace --all-targets --all-features   # needs ui/dist*, see ci-pipeline.md
cd ui && npm run lint && npm run typecheck && npm run test
python3.12 scripts/verify/verify-ci-docs-drift.py
cd apps/mobile-tauri && cargo tauri android build --apk --target aarch64
```

`cargo check`/`clippy`/`doc` need `ui/dist`, `ui/dist-mobile` and `ui/dist-desktop` to exist;
CI stubs them (`dev-ci.yml:315,409,469`), and the local recipe is documented in
`docs/operations/ci-pipeline.md:53`. Missing stubs surface as
`The frontendDist configuration is set to "../../ui/dist" but this path doesn't exist`.

> last audited 24-12-26 by lead

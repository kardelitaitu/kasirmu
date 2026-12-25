# Agents Configuration & Rules

<!-- Amendment 2026-12-14 (BK): §2 now names **nine** pre-commit steps. Step 9,
     **Rust compile (affected crates)**, runs `cargo check --all-targets` over the
     crates a commit stages. It was added because `HEAD` sat unbuildable for 207
     commits: `43c81ba43` grew `insert_sale_line`'s signature and missed two call
     sites, and none of steps 1-8 ran `cargo` at all — the repository's one
     `cargo check --workspace` lives in pre-push, and a branch with no upstream
     never pushes. The dated stamps below still describe the hook as it stood on
     their own dates and are left as records; the live count is this one. -->

<!-- Amendment 2026-10-09 (BK): §2 gained an EIGHTH step — **Rust format
     (staged)**, a check-only `rustfmt --check` over the .rs files a commit
     stages. The stamp below formerly named a "seven-step gate count", which was right
     when written and is right no longer: the step was added because the
     workspace-wide `cargo fmt --all -- --check` was red at HEAD almost daily
     from other lanes' hunks, so enforcing it at pre-push failed every
     Rust-touching push for drift it did not introduce (measured 2026-10-08).
     The step never auto-formats — see the hook header for why that matters. -->

<!-- Audit stamp: 2026-09-27 · BK · status: ACCURATE · version lock: 0.0.43
     change: roundtrip-economy rewrite — quick card (§0), economy protocol (§1),
     task playbook folded into §1; chunk-read rule replaced by whole-file reads (E4);
     gate count named explicitly at §2 (eight at the time; nine since 2026-12-14);
     discovery directive gains fallback order. -->

<!-- Correction 2026-09-29 (docs-auditor, round 6): the stamp above claimed ACCURATE
     while §4 named four variables the code does not read — KASIRMU_ADMIN_KEY,
     KASIRMU_API_SECRET, KASIRMU_ENFORCE_PLANS, KASIRMU_LICENSE_PRIVATE_KEY. All four
     have ZERO hits under apps/; the server reads the OZ_ spellings. Setting a KASIRMU_
     name did nothing, and the server fell back to its default — which for
     OZ_ENFORCE_PLANS means plan gating silently off, the worst direction to fail.
     Fixed to the OZ_ names, and §0/§4 headings corrected: there is no single prefix.
     KASIRMU_MASTER_KEY was already right and is unchanged. Names verified against
     apps/cloud-server/src/config.rs and apps/license-server; the OZ_ side became
     visible to check-env-docs.py only after that checker's scope was widened to the
     Rust cloud server in round 5. -->

<!-- Amendment 2026-10-07 (docs-auditor, round 52): §7.4 gains a clause the file
     already implied but did not state — a BULK rename cannot earn `done-`. The rule
     itself was correct and unchanged; what was missing is that nothing said a
     batch classification is not an acceptance, which is how `68cecff21` archived ten
     plan files under one commit subject with an R100 each and no command run. Seven of
     the ten refuse the prefix in their own text. §7.4 now requires an ARCHIVED, NOT
     EARNED note in any file archived that way, and the seven carry one. §0's Plan docs
     row is left as written: "done- is earned only when the file's acceptance command
     ran and passed" remains the whole of the earning rule. Verified with
     `python scripts/verify/verify-agents-mirrors.py` (exit 0, every policed mirror agrees)
     and all eight docs checkers (exit 0). -->

<!-- Audit 2026-10-11 (docs-auditor, full audit): status ACCURATE — 0 findings, no
     edit made to any rule. Every truth anchor re-verified against the tree: §0's version
     lock (Cargo.toml `version = "0.0.41"`, branch `0.0.41` — both readings are now
     `0.0.42`; this stamp records what that pass measured, not the current lock), §2's eight step names
     (exact match to `.githooks/pre-commit`'s eight `# ──` section headings, and
     `scripts/verify/verify-agents-mirrors.py` re-run → exit 0, "every policed mirror (1)
     agrees with the repo"), §4's eleven env-var spellings (each traced to its reader:
     the six KASIRMU_* deploy names, the four OZ_* server knobs in
     apps/cloud-server/src/config.rs, and KASIRMU_MASTER_KEY as
     `crates/kasirmu-crypto/src/lib.rs:122` with `OZ_MASTER_KEY` the legacy alias at
     :125), §5.2's clippy claim (`dev-ci.yml#cargo-clippy` runs
     `cargo clippy --workspace --all-targets -- -D warnings` — no `--all-features`,
     exactly as written), §7.2's eleven accepted commit types (`.githooks/commit-msg:58`
     is the enforced copy and the two agree), and every path the file names, which all
     resolve. §5.2's "Pre-push / final only" list is guidance to the agent, not a claim
     about the hook: `.githooks/pre-push` runs `cargo check --workspace`, `rustfmt --check`
     (diff) and an advisory `cargo fmt --all --check`, and no clippy — which the wording
     does not contradict, so it is left alone. Footer re-dated to this pass. -->

<!- - Correction 2026-10-19 (docs-auditor): the 2026-10-11 audit above reported §4
     "ACCURATE" on the strength of twelve spellings "each traced to its reader". That
     trace was not performed for the deploy half, and those six names have NO reader in
     this repository: `scripts/release/wrangler-deploy.sh:52-53` (the `CLOUDFLARE_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID` defaults) reads the bare
     CLOUDFLARE_API_TOKEN / CLOUDFLARE_ACCOUNT_ID and exits 1 without them (:67-70);
     `git grep -n 'KASIRMU_CLOUDFLARE_API_TOKEN|KASIRMU_NORTHFLANK_API_TOKEN' --
     scripts apps .github website` returns nothing. The R2 triple and
     KASIRMU_NORTHFLANK_API_TOKEN were worse than useless: nothing reads them at any
     layer, in or out of this repo. §4 now lists the two bare names and the four OZ_
     server knobs. A SECOND falsehood in the same block was corrected with it: "which
     fails open" was asserted of all four OZ_ names, but only OZ_ENFORCE_PLANS fails
     open — OZ_ADMIN_KEY and OZ_API_SECRET return Err from validate_production
     (config.rs:481-497) and OZ_LICENSE_PRIVATE_KEY is a log.Fatal
     (apps/license-server/main.go:75-78), i.e. fail closed. Both defects share a cause
     worth naming: the claim was written from the migration's INTENT (the rename plan
     lists these KASIRMU_ names) rather than from what the tooling reads, and a plan is
     not a reader. The lesson is the file's own E3/F rule in a new place — trace the
     name to its reader, not to the document that proposed it. -->

<!-- Amendment 2026-12-07 (BK): the development host moved to macOS (Apple Silicon),
     so §4 and §5 are re-framed host-first: macOS is the CURRENT machine, Windows is the
     LEGACY dev box and stays in the file because release.yml still builds and ships the
     Windows installers. No rule changed where it is host-neutral; the shell spellings,
     the setup entry points and the WSL warnings gained a host scope. The
     Git-bash-by-full-path rule is NOT deleted — it is true on Windows and false on
     macOS, where bare `bash` is /usr/bin/bash 3.2. Measured on this machine
     2026-12-07: `sccache` at /opt/homebrew/bin/sccache (required, because
     .cargo/config.toml sets `rustc-wrapper = "sccache"`), system `python3` 3.9.6,
     which cannot parse scripts/verify/verify-ipc-parity.py (3.12 f-string rule), and
     `rustup target list --installed` = aarch64-apple-darwin only (no Android target). -->

<!-- Amendment 2026-12-08 (BK): the Android toolchain was installed on the macOS host, so
     §5's Android row no longer says "absent on this machine". The split is deliberate and
     measured: the bulky, disposable parts (SDK 3.1 GiB incl. NDK 30.0.14904198, plus the
     Gradle cache) live on /Volumes/External, while cargo/rustup and the
     aarch64-linux-android target stay on the internal disk so `cargo build` never depends
     on the enclosure. NDK 30.0.14904198 is chosen to match .github/workflows/android.yml:148,
     NOT the kasirmu-mac-patch/README-MAC-SETUP.md pin (30.0.16248370, a different revision).
     Verified by `bash scripts/android/android-preflight.sh` -> exit 0; no APK build was run, so
     the cross-compile itself is unverified. -->

## 0. Quick card — read this first

Every value measured 2026-09-27 on branch `0.0.43`. Do not probe to orient (E3); if a
value smells stale, refresh via §7.5 folded into a call you already need.

| Need | Answer |
|---|---|
| Branch | Stay on the checked-out branch. NEVER create or switch branches. |
| Version | Locked at `0.0.43`. NEVER modify version numbers in any manifest. |
| Commit | ONE permitted form: `git commit -m "<type>(<area>): <subject>" -- path/one path/two`. New files: one chained line `git add -- <paths> && git commit -m "..." -- <paths>`. Full policy + shared-index warnings: §7. |
| Push | Only on the user's explicit order. Never otherwise. |
| Gates | Opt-in per clone: `git config core.hooksPath .githooks` — nine steps, §2. |
| UI work | All npm scripts from inside `ui/`. Never bare `tsc`/`eslint` (§5). |
| Rust work | `cargo check -p <crate>` for iteration. Clippy/workspace tests: pre-push only (§5). |
| Secrets | user-scope env vars (§4) — mixed `KASIRMU_*` / `OZ_*` prefixes, copy the name verbatim. Never hardcode; never commit `.env`. |
| Plan docs | Filename keeps the `todo-`/`plan-`/`prd-` token. The tracked plan corpus lives under `docs/plans/` (`_active/`, `_backlog/`, `_done/`) — moved out of the root 2026-12-07 (`ded55d5a3`), which keeps only the owner's `todo.md`. `done-` is earned only when the file's acceptance command ran and passed (§7.4). |
| Paths | Forward slashes in tool args. Never hardcode the checkout root — resolve with `git rev-parse --show-toplevel`. |
| Money / DB | `Money` (`i64` minor units), never float. SQLite writes only inside a rusqlite transaction. |
| Docs lookup | Search `docs/index.json` (generated: path, class, title, lines, headings, audited, token for every `docs/**/*.md`; filter `class: claims` first — records are 69% of entries and shadow live claims) before grepping the tree. Regenerate with `node scripts/dev/generate-docs-index.mjs`; `--check` gates drift. |

## 1. Economy protocol — roundtrips are the scarce resource

The account is rate-limited on **requests** (5-hour / daily windows). Every assistant
turn that fires tools and waits for results spends against it; tokens do not. Behave
accordingly.

- **E1 — Batch.** All independent tool calls go in ONE message. Never serialize what
  can run in parallel.
- **E2 — Chain.** Dependent shell steps go in ONE call joined with `&&` (or `;` where
  a failure is tolerable): `cargo check -p x && cargo test -p x <name>`. Never one
  check per call.
- **E3 — Trust the card.** §0 values are measured. Do not run `git rev-parse`,
  `git log`, or `git status` just to orient. Suspect staleness → refresh via §7.5,
  folded into a call you already need.
- **E4 — Read whole files.** One read per file, up to 2,000 lines. The old
  ≤500-line chunk rule is retired: requests are scarce, context is not.
- **E5 — Brief completely, wander never.** Exploration order: Grep/Glob → ONE Explore
  subagent for open-ended searches. A subagent's prompt carries the question, candidate
  paths, and the exact output shape; its internal calls are billed too, so a wandering
  agent is worse than none.
- **E6 — Assume, don't ask (reversible only).** Local, reversible decisions: pick the
  most reasonable option, note the assumption inline, proceed. Money, migrations,
  branches, plan filenames, the shared index: ask first. When asking is unavoidable,
  batch ALL open questions into ONE message.
- **E7 — Don't re-read.** Context already injects this file and the project layout —
  never read what is injected. Never re-read a file just to edit it; the edit tool
  matches against disk itself.
- **E8 — Verify once.** At the end, with the narrowest applicable gate, chained per
  E2. Do not re-verify intermediate steps.

**Roundtrip budget** (expected, not enforced — a task that blows past its row stops
and re-plans instead of grinding):

| Task type | Canonical path | Budget |
|---|---|---|
| Doc / plan edit | Edit → commit, with `git show --stat` chained into the same call | 2–3 |
| Single-crate change | Batched whole-file reads → edit (code + `*_tests.rs`) → `cargo check -p && cargo test -p` → commit | 5–8 |
| UI change | Read → edit → `npm run lint && npm run typecheck` (from `ui/`) → commit | 4–6 |
| Migration change | Edit `*.sql` + registry in `migrations.rs` → `python3 scripts/db/generate-pg-migration.py` → commit both paths | 5–8 |

## 2. Pre-commit gates — nine steps

Opt in per clone: `git config core.hooksPath .githooks`. Each step fires only on the
paths it cares about:

1. **Line-ending normalization**
2. **Bundle parity**
3. **FTL dedupe dry-run**
4. **Migration column-type lint**
5. **PG schema drift guard** (+ records/docs index freshness, journal-rotation warning)
6. **Go gate**
7. **FTL orphan lint**
8. **Rust format (staged)**
9. **Rust compile (affected crates)**

The labels are bold for a reason: `scripts/verify/verify-agents-mirrors.py` grades this list
(`N. **name**`) against the hook's own section names, and an unbolded list is read as a
numeral alone, which leaves the names ungraded.

Per-step commands and CI backstops: `docs/operations/agent-gates.md`. `cargo fmt` is
not a pre-commit step (removed 2026-09-13); formatting is check-only via pre-push,
`dev-ci.yml#rust-fmt`, `scripts/check.sh`, and `scripts/release/release.sh`.

Step 9 was added 2026-12-14 after `HEAD` sat unbuildable for 207 commits (see §7.3):
steps 1–8 above are content gates and none of them compiled anything. It runs
`cargo check --all-targets` over the crates the commit stages, never the workspace.

## 3. Critical directives (MUST FOLLOW)

| Rule | Direct instruction | Why / context |
|---|---|---|
| **Branching** | **NEVER create new branches. NEVER switch branches.** | Always work directly on the currently active branch unless specifically requested by the user. |
| **Commits** | **ALWAYS commit with format `<type>(<area>): <description>`.** | Conventional commits, after each logical task — the permitted *form* is the Commit Writing row below and §7. |
| **Commit Writing** | **NEVER `git add` (sole exception: the §7.3 one-line new-file chain), NEVER `git stage`, NEVER `git commit -a`, NEVER `git commit --amend`, NEVER `git stash`. Only ONE line with an explicit pathspec: `git commit -m "<type>(<area>): <subject>" -- path/one path/two`.** | The shared checkout's index is a single racing object — see §7.3. |
| **Pushing** | **NEVER run `git push` without an explicit direct order.** | Even after all checks pass, wait for the user to say "push". |
| **Working Tree Reset** | **NEVER run `git clean -x…` (or any `-x` variant) in this checkout.** `-x` means *also delete ignored files*, and `.env` — the source of truth for every credential in §4 — is ignored. | Measured 2026-10-27: `git clean -xdn` names **82** removable entries including `.env` and live agent scratch under `.agents/`; `git clean -dn` **without `-x`** names **0** and touches nothing. The whole hazard is the one flag. `git clean -xdf` is routine "reset the tree" advice and there is **no `pre-clean` hook** in git 2.50 to catch it, `clean.requireForce` only refuses the force-less form nobody types. Full measurement and what is unrecoverable: [`GH-CLEAN-01`](docs/records/findings/audit-open-findings.md). |
| **Version Lock** | **Version is locked at `0.0.43`. NEVER modify version numbers.** | `Cargo.toml`, `package.json`, `tauri.conf.json`, etc. |
| **File Paths** | **ALWAYS use forward slashes (`/`) in path arguments (all hosts — on Windows they avoid escaping bugs). NEVER hardcode the checkout root** — resolve via `git rev-parse --show-toplevel` or script-relative (`$PSScriptRoot` / `__file__` / `import.meta.url`). | Escaping bugs; multi-root worktree layout. |
| **File Reading** | **ALWAYS read whole files in ONE call (≤ 2,000 lines). Never chunk-read.** | Roundtrips are the scarce resource, not context (E4). |
| **Discovery** | **ALWAYS start with Grep/Glob; for open-ended searches use ONE Explore subagent (E5).** | A targeted search beats a wandering agent, and the subagent is billed too, so brief it completely. |
| **Currency** | **ALWAYS use `Money` struct (`i64` minor units). NEVER use float.** | Monetary values must never be `f32`/`f64`. Agent-enforced; no gate. |
| **DB Writes** | **ALWAYS use `rusqlite` transactions for database writes.** | Never write to SQLite outside an explicit transaction. Agent-enforced; no gate. |

## 4. Global environment variables (mixed prefixes — read the list)

The source of truth is the gitignored `.env` at the repo root; the shell is how it
reaches a process. **macOS (current dev machine):** `export NAME=…` in `~/.zshrc` and
open a new login shell. **Windows (legacy dev box):** **user-scope environment
variables** (HKCU\Environment) — they survive reboots and appear only in a NEW
PowerShell session, so the session that set them must be reopened.

**There is no single prefix.** The rename to `KASIRMU_*` is mid-migration: the deploy
tooling in this repo reads the **bare** names (`CLOUDFLARE_API_TOKEN`,
`CLOUDFLARE_ACCOUNT_ID`), the server's own knobs are still `OZ_*`, and at-rest
encryption has moved to `KASIRMU_MASTER_KEY` with `OZ_MASTER_KEY` still read as a
legacy alias. Copy the names below verbatim; do not normalise them to one prefix.

```bash
# Same NAMES on both hosts; only the syntax differs (Windows form: last block in §4).
# Deploy tooling: the BARE names. scripts/release/wrangler-deploy.sh reads these
# (:52-53) and exits 1 without them (:67-70); .github/workflows/website.yml
# reads the same two from secrets. The KASIRMU_CLOUDFLARE_* / KASIRMU_NORTHFLANK_*
# spellings this file used to list have ZERO readers anywhere in the repo
# (verified 2026-10-19: `git grep -n KASIRMU_CLOUDFLARE_API_TOKEN -- scripts apps
# .github website` returns nothing) -- setting them makes the deploy fail closed.
export CLOUDFLARE_API_TOKEN="<token>"      # Cloudflare Workers deploy token
export CLOUDFLARE_ACCOUNT_ID="<account>"   # Cloudflare account id
# The four below are the SERVER's names. Setting a KASIRMU_ spelling of one of
# these does nothing -- the server reads OZ_ and falls back to its default.
# VERIFIED FAIL DIRECTION (2026-10-19), because this note previously said
# "which fails open" of all four and that is true of only the first:
#   OZ_ENFORCE_PLANS    -> fails OPEN  (env_bool false; plan gating silently off)
#   OZ_ADMIN_KEY        -> fails CLOSED (validate_production Err under OZ_PRODUCTION=1)
#   OZ_API_SECRET       -> fails CLOSED (same)
#   OZ_LICENSE_PRIVATE_KEY -> fails CLOSED (license server log.Fatal)
# Proof: apps/cloud-server/src/config.rs:481-497, apps/license-server/main.go:75-78.
# KASIRMU_MASTER_KEY below IS correct: kasirmu-crypto reads it.
export OZ_ADMIN_KEY="<key>"               # admin dashboard API key
export OZ_API_SECRET="<secret>"           # JWT signing secret
export OZ_ENFORCE_PLANS="true"            # plan gating flag
export OZ_LICENSE_PRIVATE_KEY="<pem>"     # RSA license signing key (PEM, multiline)
export KASIRMU_MASTER_KEY="<64 hex>"      # at-rest master key; OZ_MASTER_KEY is the legacy alias, still read
```

Windows (legacy dev box) — the same seven names, PowerShell spelling:

```powershell
$env:CLOUDFLARE_API_TOKEN
$env:CLOUDFLARE_ACCOUNT_ID
$env:OZ_ADMIN_KEY
$env:OZ_API_SECRET
$env:OZ_ENFORCE_PLANS
$env:OZ_LICENSE_PRIVATE_KEY
$env:KASIRMU_MASTER_KEY
```

- Use them in commands instead of hardcoding secrets (example: the website deploy
  reads `CLOUDFLARE_API_TOKEN`/`CLOUDFLARE_ACCOUNT_ID` — the bare names, not a
  `KASIRMU_*` pair — then `npm run deploy` from `website/`).
- Update `.env` → variables by re-running the save step (same names/prefix); never commit `.env`.
- ⚠️ Plaintext on both hosts — the Windows user registry and macOS `.env`/`~/.zshrc`
  alike. Local-dev convenience, not a secrets manager.

## 5. Running CLI tools — macOS (current) and Windows (legacy)

The development machine is macOS (Apple Silicon). Everything below splits by host only
where the host actually differs; the Windows column is kept because the release pipeline
still builds and ships Windows installers.

| Concern | macOS (current) | Windows (legacy) |
|---|---|---|
| Running `scripts/*.sh` | `bash scripts/check.sh` — `/usr/bin/bash` is **3.2**, so no `mapfile`, `declare -A` or `${x^^}`. The hooks are written to that floor; keep them there. One tracked script is the exception: `.agents/skills/skill-drift-guard/scripts/detect.sh` uses `declare -A`, so it re-execs into `/opt/homebrew/bin/bash` when that exists and otherwise refuses with the `brew install bash` line (exit 2) instead of dying on 3.2. Homebrew bash is installed here (5.3.20), so the guard runs. | Git's bash **by full path**; bare `bash` is WSL and hangs (§5.0) |
| Env vars | `export NAME=…` in `~/.zshrc`, then a new login shell (§4) | `$env:NAME` / HKCU (§4) |
| `python3` for gate scripts | needs **≥ 3.12**: installed as `python3.12` (3.12.16, Homebrew) — the system `python3` stays 3.9.6 and cannot parse `scripts/verify/verify-ipc-parity.py`, so call `python3.12` explicitly. Checks that only need 3.9 (e.g. `check-dead-refs.py`, which falls back to `cargo metadata`) run under either. | whatever `python`/`python3` resolves to |
| `sccache` | **required**: `.cargo/config.toml` sets `rustc-wrapper = "sccache"`, so a missing binary fails every cargo command | same |
| Hooks | `git config core.hooksPath .githooks` | same |
| Android builds | **installed 2026-12-08**: JDK 21 (`/opt/homebrew/opt/openjdk@21`), `sdkmanager`/`adb` from the `android-commandlinetools` cask, and the **SDK + NDK 30.0.14904198 + `GRADLE_USER_HOME` on the external enclosure** (`/Volumes/External/sdk`, `/Volumes/External/cache/gradle`) — so an Android build needs that volume **mounted**; `cargo`, `rustup` and the `aarch64-linux-android` target stay on the internal disk, so non-Android Rust work never does. Preflight: `bash scripts/android/android-preflight.sh` | per `apps/mobile-tauri` setup |

### 5.0 Windows legacy — the WSL trap (does not apply on macOS)

> 🛑 **On Windows, run shell scripts through Git's bash by full path** — `& 'C:\Program Files\Git\bin\bash.exe' -c 'bash scripts/dev/wtree-guard.sh check'`. Bare `bash` resolves to WSL there and hangs until killed; under WSL, `npx vitest` also crashes against Windows-built `ui/node_modules`. A `bash` call that times out with no output is a shell-resolution problem, not a broken script. On macOS `bash` is `/usr/bin/bash`, so prefixing any script path with `bash` is the correct call — none of this applies.

### 5.1 UI & front-end (TypeScript / ESLint / Vite)

> ⚠️ `tsc` and `eslint` are **project-local** in `ui/node_modules/.bin/`, NOT on PATH.
> **ALWAYS run npm scripts from inside `ui/` (`npm run <script>`).** Never bare `tsc`/`eslint`.

| Task | Command (from `ui/`) | Description |
|---|---|---|
| **All UI gates** | `npm run check:all` | Chained: testid → lint → typecheck → test → i18n → FTL dedupe → bundle budgets → perf smoke → E2E |
| **Type check** | `npm run typecheck` | TypeScript project type-check |
| **Lint** | `npm run lint` | ESLint (a11y + React rules) |
| **Lint auto-fix** | `npm run lint:fix` | ESLint with auto-fix |
| **Unit tests** | `npm run test` | Vitest |
| **Build bundle** | `npm run build` | Validates bundle compilation |
| **E2E** | `npm run e2e` | Docker backend + Vite + Playwright + cleanup |
| **E2E UI subset** | `npm run e2e:ui` | Playwright UI spec subset |
| **E2E + rebuild** | `npm run e2e -- --build` | Rebuilds stale images first |

> **Stale-image guard:** `run-e2e.mjs` refuses to start when a locally-built image
> predates its sources (exit 3) — re-run with `--build`; skipped under `CI`.

*Missing `node_modules`: `cd ui && npm ci --no-audit --no-fund`.*

- **No linter sees `.css`** — never cite `eslint` for a stylesheet. Verify with the
  five walker suites; command and caveats: `docs/records/audits/frontend/css-verification.md`.

### 5.2 Rust backend

- **Iteration:** quick check `cargo check -p <crate>`; single test
  `cargo test -p <crate> <test_name>`.
- 🛑 **NOT during routine iteration:** `cargo clippy`, `cargo test --workspace`.
- **Pre-push / final only:** `cargo fmt --all`; then
  `cargo clippy --all-targets --all-features -- -D warnings` (must resolve all
  warnings — CI's `dev-ci.yml#cargo-clippy` job runs `--workspace --all-targets`
  and fails on any warning, but it does **not** pass `--all-features`, so that
  lane is yours alone);
  then full workspace tests. Those are agent-run — `.githooks/pre-push` itself
  runs Tier-0 static gates always, plus path-routed tiers (Rust check/fmt,
  UI, website, i18n) per `scripts/run-pre-push.py:492,:523`.

## 6. Architecture & coding standards

### 6.1 Rust
- Every public function/struct/enum/trait carries a doc comment (`///`).
- Every production `.rs` file starts with a module doc (`//!`, 5–15 lines: purpose,
  key types, main functions, invariants).
- `thiserror` for error types; `anyhow` for application-level propagation.
- **Money:** integer minor units (`i64`) via `Money`. Never `f32`/`f64`.
- **DB writes:** inside a `rusqlite` transaction.

### 6.2 Test file organization
- Production `.rs` files under 1,000 lines (preferably < 600).
- **Never put unit tests inside production `.rs` files.** Sibling `*_tests.rs`
  (`sales.rs` → `sales_tests.rs`), wired at the bottom of the production file:
  `#[cfg(test)] #[path = "sales_tests.rs"] mod tests;` — and `use super::*;` at the
  top of the test file. Integration tests live in the crate's top-level `tests/`.

### 6.3 Tauri & UI
- Tauri IPC commands live in `apps/desktop-tauri/src/commands/` or
  `apps/mobile-tauri/src/commands/`, registered in the shell's `lib.rs`.
- Front-end calls route through `ui/src/api/` — **never `invoke(...)` inside React
  components**.
- **"Settings" disambiguation:** the Tauri Settings page is
  `ui/src/features/settings/SettingsPage.tsx` (route `settings`, master–detail, top-right
  Save). Not `ui/src/api/settings.ts`, not `SettingsContext.tsx`, not `settings.rs` IPC,
  not the core settings service/DB, not `modules/settings/` (a kernel lifecycle stub).
- **Dead-screen checks need three greps, not one.** Screens register lazily
  (`lazy(...)` + `registerPage`/`registerNavItem` in `ui/src/features/*/register.tsx`),
  so an import search finds nothing on a live screen. Check the screen name, then
  `route: '<route>'`, across `ui/src` — and never trust a truncated hit list, since
  `ui/src/__tests__/` sorts before `ui/src/features/`.
- **⚠️ A `:!` pathspec built by inline string concatenation silently matches nothing**
  in PowerShell argument position (Windows legacy). Build exclusion pathspecs as their
  own variable on every host — the quoting lesson outlives the shell — and sanity-check
  any zero-reference dead-code claim with one unfiltered `git grep`.
- **Accessibility:** ARIA labels on components; pass `eslint-plugin-jsx-a11y`.
- **Localization:** all user-visible strings via `@fluent/react`; no hardcoded English.

### 6.4 Database & hardware
- **HAL drivers:** every driver has a mock in `crates/kasirmu-hal/src/drivers/mock.rs`.
- **SQLite is the schema source of truth:** `crates/kasirmu-core/migrations/*.sql` +
  the registry in `migrations.rs` (registry order canonical). See
  `docs/records/sqlite-pg-roles.md`.
- **`init.pg.sql` is generated, never hand-edited:** after any migration change run
  `python3 scripts/db/generate-pg-migration.py` and re-stage
  `crates/kasirmu-core/migrations/20260813_init.pg.sql`. Pre-commit step 5 and
  `dev-ci.yml#static-gates` fail on drift.
- **Postgres drift:** when modifying PG schemas, re-sync the shared dev container with
  `scripts/db/reset-dev-pg.sh` — `bash scripts/db/reset-dev-pg.sh` on macOS; on the legacy
  Windows box run it through Git's bash by full path (§5.0) or use
  `pwsh scripts/db/reset-dev-pg.ps1`.

## 7. Git & Commit Policy

### 7.1 Branch policy
- **Never create new branches unless specifically asked. Never switch branches.**
- Naming (only when explicitly requested): `feat/<name>`, `fix/<name>`, `docs/<name>`,
  `chore/<name>`, `test/<name>`, `refactor/<name>`.

### 7.2 Commit format
`<type>(<area>): <description>` — subject enforced by `.githooks/commit-msg` (bodies
free-form; `Merge …`/`Revert …`/`fixup!`/`squash!`/`amend!`/empty pass through (hook is wider than this policy: scope optional there, required here); hook needs
`core.hooksPath`). Types: `feat` `fix` `docs` `chore` `test` `refactor` `style`
`perf` `ci` `audit` `build`. Area: domain/crate/component, lowercase. Description:
imperative, present tense ("add gift card tender"). `build` covers build-system and
dependency-packaging changes (Docker stages, cache priming) and joined 2026-10-01,
when `c5fee807` landed with it and could not be amended; the list in
`.githooks/commit-msg` is the enforced copy and the two must stay identical.

### 7.3 Cadence & push rule — and the shared-index protocol
- **Commit after each logical task once verified locally.**
- **Never `git push` without an explicit, direct order** — even after all checks pass.
- Never commit secrets, `.env`, or SQLite databases (`*.db`, `*.sqlite`).
- **⚠️ Multiple agents commit to this branch concurrently. The ONLY permitted form is
  ONE line with an explicit pathspec** — `git commit -m "<type>(<area>): <subject>" -- path/one path/two`. Never bare `git commit`, never `-a`, never `git add`/`git stage` as a
  separate step. A pathspec commit takes tracked files from the working tree (no prior
  `add` needed) and cannot collect what another session staged. If `git commit` reports
  nothing to commit, **your work may already be in someone else's commit** — check
  `git show --stat HEAD` before concluding anything was lost.
  ```bash
  git commit -m "<type>(<area>): <subject>" -- path/one path/two   # one line, no prior add, only your files
  git show --stat                                                   # prove the file list is exactly yours
  git status --porcelain                                            # after committing: confirm leftovers are theirs
  ```
- **⚠️ New files are the one case the no-staging rule needs its own form.** A bare
  pathspec commit rejects untracked paths; new files go through ONE chained line:
  `git add -- new/one new/two && git commit -m "<type>(<area>): <subject>" -- new/one new/two`.
  The `add` lists **only untracked new paths**; the commit pathspec is a superset of the
  add list. If the commit half fails (usually `index.lock` held by a concurrent agent),
  **re-run the whole line, never the commit alone.** Verify with `git show --stat` that
  the `create mode` entries are exactly your files.
- **⚠️ Never leave anything staged, even your own.** Inspect paths immediately before
  naming them (`git --no-optional-locks status --porcelain -- path/one path/two`). A
  pathspec commit records the working-tree copy — if another session has uncommitted
  edits in the same file, your commit sweeps them in. A path that is dirty with content
  that is not yours: stop and say so.
- **⚠️ Never `git commit --amend`, `git reset`, or `git stash` on a shared branch.**
  An amend re-commits the whole index and inherits whatever another agent staged since
  you last looked — the index is a racing value. Stashing removes their uncommitted work
  with no trace. The recovery for a bad commit is a NEW commit that undoes it
  (`git revert`, recorded with a pathspec line); to tell committed apart from in-flight,
  compare `git show HEAD:<path>` against the file on disk.
- **⚠️ Not every ` M` is content.** Under `text=auto` a file can show modified while its
  bytes equal the HEAD blob — compare `git hash-object <path>` with `git rev-parse :<path>`;
  matching hashes mean nothing to commit.

### 7.4 Plan-doc naming is a checker token, not just a convention
- **`done-todo-*` is earned ONLY when that file's own acceptance command was RUN and
  PASSED.** Anything else stays `todo-`. Parked/superseded states belong in a dated
  header line, never the filename. Renames happen in place, wherever the file lives —
  the tracked plan corpus moved from the root to `docs/plans/` on 2026-12-07
  (`ded55d5a3`), and the root now holds only the owner's `todo.md`, so a rename at the
  root is the exception `verify-root-policy.py` flags, not the rule.
- **A tool reads the name:**
  `.agents/skills/docs-auditor/scripts/check-dead-refs.py` exempts any doc whose name
  contains `todo-`, `plan-`, or `prd-` — keep the token wherever the file lives.
- **Never rename or move another session's uncommitted plan file** — the name is shared
  state, like the index.
- **`done-` is earned by an acceptance, and a BULK rename does not earn it.** This clause was
  added 2026-10-07 after `68cecff21` archived ten plan files in one commit under the subject
  *"archive completed pre-rebrand todo files to .agents/ with done- prefix"*, with an `R100` on
  each and no acceptance run — seven of the ten argue against the prefix in their own text.
  The rule above was already correct and was simply not read: a rename that classifies a batch
  cannot have run each file's own command. **If a file is archived without its acceptance
  being satisfied, say so in the file** (an *ARCHIVED, NOT EARNED* note naming the commit that
  renamed it) rather than leaving the prefix to be read as a pass. Archival and acceptance are
  different facts and the filename carries only one of them.

### 7.5 Orientation & freshness (the only sanctioned probes)
When §0/§2 values must be re-verified, run these — chained (E2) into a call you already
need, never as standalone orientation:
```bash
git rev-parse --abbrev-ref HEAD      # current branch (expect: 0.0.43)
git config --get core.hooksPath      # gates enabled? (expect: .githooks)
git rev-parse --show-toplevel        # repo root
```

> last audited 08-12-26 by docs-auditor
>
> roundtrip-economy rewrite; prior stamp 08-09-26. The line above IS the audit footer and is
> shape-checked by the skill drift guard, so it stays exactly `> last audited DD-MM-YY by <name>`:
> trailing detail on that line fails Check 10.

<!-- Audit 2026-12-08 (docs-auditor, full repair pass): status ACCURATE AFTER REPAIR — 70 findings
     repaired across 49 commits (72 files, +944/-251); NO golden rule changed. PLACEMENT: this record sits at EOF,
     after the footer, on purpose — seven `.agents/` records cite AGENTS.md by line
     (:42, :45, :60, :73, :198, :255, :274) and a header insertion would have shifted every one
     of them. · §7.4's 2026-10-07 amendment says "and the seven carry one": measured now, SIX
     files carried the ARCHIVED, NOT EARNED note when that stamp was written and TEN carry it
     today — every file `68cecff21` renamed — so the count was stale by one then and is complete
     now. The rule itself is unchanged. · §5.2's pre-push list now names what the hook itself
     runs (`scripts/run-pre-push.py:431,:184`), which is what the 2026-10-11 stamp said the
     wording did not contradict but a reader could still misread. · §0's Plan docs row and §7.4's
     rename clause were corrected for the 2026-12-07 move of the plan corpus into `docs/plans/`
     (`ded55d5a3`), which had left both clauses pointing at the root. · Re-verified against the
     tree this pass: 0.0.42 in all four manifests, branch 0.0.42, eight pre-commit steps matching
     `.githooks/pre-commit`'s eight banners, 11 commit types, the no-`--all-features` clippy
     carve-out, all 20 named paths, all 8 npm scripts, all 7 env names with readers (and the
     KASIRMU_CLOUDFLARE_*/KASIRMU_NORTHFLANK_* negative claim still true),
     `verify-agents-mirrors.py` exit 0, and §4's fail-direction anchors re-pointed to
     `config.rs:481-497` — `validate_production` moved, and the directions hold unchanged
     (OZ_ADMIN_KEY/OZ_API_SECRET fail CLOSED, OZ_ENFORCE_PLANS fails OPEN). -->

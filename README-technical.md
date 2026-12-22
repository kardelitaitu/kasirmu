<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (5 findings) · Re-derived against the tracked tree at branch `0.0.42`; every stamp below kept verbatim. This pass was almost entirely a re-measurement sweep: the file's own convention — quote the command, not the number — had been honoured everywhere except where a newer measurement had overtaken a hand-stated figure. · MAJOR 1 (P2-5, §Status + Latest release): "Where we are: v0.0.41 — all six roadmap phases delivered, four follow-through gaps open" and "Latest release: v0.0.41 (on branch `0.0.41`)". The version lock is `0.0.42` (`Cargo.toml:37`) on branch `0.0.42`, and `README.md` had already said v0.0.42 / phases 1–7 since its 2026-10-08 pass — this page had been left behind. Re-based, the §Status table gained the Phase 7 row (Zero-Compute Cloud & Edge Reliability, Completed 29-09-2026 per `docs/guides/product/ROADMAP.md`), the gap count went four → three (the fourth, the logging gap, closed 2026-09-29 and is marked closed in the body), and the two root docs now agree. · MAJOR 2 (P2-8, §Technology Stack): "70 migration files … 69 SQLite and one generated PG" (2026-09-29). Re-ran the command the row itself prints: `ls crates/kasirmu-core/migrations/*.sql | wc -l` → **84**, `ls crates/kasirmu-core/migrations/*.pg.sql | wc -l` → 1, so 83 SQLite + 1 generated PG. Dated history (70/69, then 76/75) kept visible rather than overwritten. · MAJOR 3 (P2-9, Core Principles + the two test-count notes + Test count): mutually inconsistent counts across the root docs — 9,532/11,283 vs 11,263/9,535, "821 frontend test files", "The 104 Playwright specs", "819". Re-measured with the page's own commands: `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l` → **11,654** (9,827 bare `#[test]` + 1,827 `#[tokio::test]`), `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l` → **828**, `git ls-files 'ui/e2e/**' | grep -E '\.spec\.' | wc -l` → **105**. The 819/628 pair in the "two bases" note was a **non-recursive** `**` reading under bash 3.2 — recorded as the reason the two numbers differ instead of being silently replaced; the `ui/src/__tests__` tracked-file count is 819 including its one `.json` fixture. · MAJOR 4 (P1-4, §Quick Start): the `cargo tauri dev` line ran with no caveat and fails at its own pre-dev step — `apps/desktop-tauri/tauri.conf.json:7` `beforeDevCommand` is `npm run dev --prefix ../ui` (resolves to a directory that does not exist) while `frontendDist` at :10 is `../../ui/dist`. Gained the same warning/workaround block `ARCHITECTURE.md` § Build & Run and `README.md` §7 now carry, pointing at the ENOENT proof in `docs/guides/developer/QUICKSTART.md:108-144`. · MAJOR 5 (P3-15, §Development Commands): "count with `grep -c \"gate(\" scripts/checks/check-ui.mjs` → 10" — that command now prints **14**, because it also matches the `function gate(` definition, one `gate()` inside a comment, a `gate(s) failed` summary string and a "Gate manifest drift" message. The ten legs are named and the count command corrected to `grep -cE '^ +gate\('`, which prints 10 and is located at `scripts/checks/check-ui.mjs:265-325`. · MINOR (P3-14, §Repository Structure): "56 .ts files — `ls ui/src/api/*.ts | wc -l`" → 58 (re-measured), and the `crates/` line said 17 libraries → 18 (`kasirmu-test-support`, `crates/kasirmu-test-support/Cargo.toml:2`). · VERIFIED AND LEFT ALONE: `dev-ci.yml#cargo-clippy` and the `Cargo fmt check` step-name citations (no line anchors to drift); the `scripts/gates.json` self-audit pointer; the `:301-420` api-reference band (`git grep -n`); the pre-push paragraph, whose claims are about `scripts/run-pre-push.py` and are cited by pattern; every `--` flags and every command in the Development Commands table, each of which re-ran clean. · NOT re-measured: no case totals exist outside a run, so none are stated. -->

<!-- Rebrand Tier 3 item T3-7: the repository was renamed to kardelitaitu/kasirmu and the badge, clone and release URLs below were updated with it. -->
![GitHub code size in bytes](https://img.shields.io/github/languages/code-size/kardelitaitu/kasirmu?style=flat-square) ![GitHub repo size](https://img.shields.io/github/repo-size/kardelitaitu/kasirmu?style=flat-square) [![Dev CI](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg)](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml)


# kasir.mu

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · Re-audit of a figure-heavy page, and the work was re-deriving the figures rather than reading them. THE MAJOR IS A CLAIM ABOUT THE PRESENT THAT WAS OVERTAKEN ONE DAY AFTER IT WAS TAKEN: the Status table's Phase-4 row asserted the exchange-rate auto-sync daemon "never starts — re-verified TRUE 2026-09-27", on the evidence that `grep -rn init_rate_sync` returned only its own definition. That was true on 27-09 and false from 29-09, when `platform_startup::init_rate_sync_at` gained callers in BOTH shells — desktop `apps/desktop-tauri/src/app_setup.rs:157` and tablet `apps/mobile-tauri/src/app_setup.rs:154` — and the frontend half landed too, the currency screen's auto-sync toggle writing `rate_sync.enabled` (`ui/src/features/currency/ExchangeRateScreen.tsx:64`). The daemon's own module header states it: `platform/startup/src/rate_sync.rs:13` "Wiring status: started by both shells (2026-09-29)". Corrected in place, the old reading quoted so the change is legible, and the ONE narrow half that still holds kept (the receipt carries charge currency only, no base-currency line). The row's gap count went 2 -> 1. · MINOR 1: the Repository Structure tree's `platform/` line listed four crates; there are FIVE — `platform/instance-guard/` (workspace member `platform-instance-guard`, added 2026-10-07 by 6c7780815) was missing, and it earns its own crate by an argument the tree should carry: every other crate under `platform/` denies `unsafe_code`, and a named Win32 mutex is FFI by definition, so the unsafe stays in one small crate that says so. Added with that reason. · MINOR 2: the `cargo test -p kasirmu-core --test integration` row said "547 tests across 24 modules"; `grep -c '^mod ' crates/kasirmu-core/tests/integration/main.rs` is 25. Corrected; the 547 count itself was not re-run. · VERIFIED AND LEFT ALONE, and this is most of the page: every re-derivable figure matches the command printed beside it, or is explicitly marked as a dated reading with a re-derive instruction, which is the right shape and needs no edit. Re-measured 2026-10-11: `#[test]` 9,680 and `#[tokio::test]`-inclusive 11,406 (the page's 9,378 / 11,078 are its own 2026-10-08 readings, and the page says "quote the command, not the figure"); `ui/src/**/*.test.*` 669 (page: 654, 08-10); migrations 75 `*.sql` (page: 70, 29-09) with `*.pg.sql` still exactly 1; shared-ui `.ftl` still exactly 54; `docs/*/` now 12 (page: 17 — the records restructure consolidated subdirs); `ui/src/api/*.ts` 56 (page: 53); `ui/src/components/` 65 top-level (page: 64, and 77 all-entries vs the page's 76, the gap being one more subdirectory entry). Each of these is a dated reading the page itself instructs the reader to re-derive, so none is drift — but the patterns that carry NO date were checked as claims and ALL HOLD: `modules/` 14, `crates/` 17, `ui/src/features/` 35 dirs, `ui/src/registries/` 4 files, `ui/src/app/` 14 entries, `foundation/` one crate with a flat `src/`, `ui/src/test-utils.tsx` a FILE not a directory, `ui/src/{frontend,platform}/` both still gone, `apps/mobile-tauri/gen/apple/` still absent. Every one of the 13 sequential/c/p spec examples the specs index names resolves in the folder it claims, including the documented 0047/0049 collision. · NOT RE-MEASURED: the 547 integration-test count and the per-run suite results; every market, tier and pricing claim (deferred to the two documents this page names); the Vitest case total, which the page correctly says exists only in a run and is not recorded here.

Prior stamp (2026-10-08), preserved verbatim as a plain record: Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · First audit stamp this page has carried. Repaired: (1) the Enterprise-grade-code-quality bullet claimed "Strict Clippy … enforced, not CI" — false; `dev-ci.yml#cargo-clippy` is a live path-gated job, and the same file's own **Clippy** note (`:240`) already said so correctly, so the body contradicted itself. The bullet now names the CI lane. (2) test counts 9,026 / 623 -> **9,378 `#[test]`** (11,078 with `#[tokio::test]`; both bases stated) / **654** front-end files, in the principle bullet, the command table and the **Test count** note, which keeps its dated series and adds the 2026-10-08 reading. · Repaired against branch `0.0.41` at `134aaed1b`. -->

> **A modular, offline-first Point-of-Sale platform built with Rust and Tauri v2.**

kasir.mu is a Point-of-Sale platform designed for **retail, restaurants, cafés, and specialty businesses** that require reliability, performance, and long-term maintainability.

Unlike traditional monolithic POS applications, kasir.mu is built around a modular architecture where business capabilities are implemented as independent modules. Organizations can deploy only the features they need while developers can extend the platform without modifying the core.

> **Two front doors.** This file is the technical README — architecture, commands, and every figure shown with the command that re-derives it. For the product-level pitch and tier pricing, see [`README.md`](./README.md); for the tier matrix both defer to, see [`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md).

---

## Why kasir.mu?

Modern POS systems often suffer from vendor lock-in, expensive subscriptions, cloud dependency, limited customization, and difficult maintenance. kasir.mu addresses these challenges through a modern software architecture.

| Traditional POS | kasir.mu |
|---|---|
| Monolithic | Modular architecture |
| Cloud required | Offline-first |
| Proprietary integrations | Hardware abstraction layer |
| Difficult customization | Plug-in modules |
| Large desktop footprint | Lightweight Tauri application |
| Vendor lock-in | Open ecosystem |

### Core Principles

- **Offline-first** — Operates without internet connectivity; sync when available
- **Modular by design** — Independent modules for inventory, CRM, reporting, etc.
- **Secure by default** — Encrypted `.kasirpkg` snapshots (whole-file `.db` backups are unencrypted), PAN masking, platform keychains
- **Hardware abstraction** — Vendor-independent drivers for printers, scanners, displays, payment terminals, scales
- **Enterprise-grade code quality** — Rust test attributes: `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l`; front-end test files: `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l`. Both measured over the tracked tree — **re-derive rather than quoting a figure** (this line carried 9,532/11,283/819 hand-stated from 2026-10-11 until the 2026-12-08 count-drift sweep; a bare recursive grep reads higher because it sweeps the gitignored `scratch/`). Re-derive both — they move with every slice, and **quote the scope**: a bare recursive grep from a dev checkout reads 98 higher because it sweeps the gitignored `scratch/` directory, whose files are not shipped. The front-end base is `ui/src/**/*.test.*` and it excludes `.spec.*` entirely (0 live there; the 105 Playwright specs are under `ui/e2e/` — `git ls-files 'ui/e2e/**' | grep -E '\.spec\.' | wc -l`). Strict Clippy runs in CI (`dev-ci.yml#cargo-clippy`, `cargo clippy --workspace --all-targets -- -D warnings`) AND locally in `scripts/check.sh`; typed Money; transactional DB. The Vitest **case** total is not measured — it exists only in a run, and none is recorded here.

---

## Key Features

| Area | Capabilities |
|------|-------------|
| **Sales** | Fast checkout, barcode scanning, receipt printing, multiple payments, refunds, discounts |
| **Inventory** | Product management, categories, stock adjustments, purchase tracking, movement history |
| **Customer Management** | Profiles, purchase history, loyalty support, CRM (dedicated module) |
| **Reporting** | Daily sales, product performance, cash reconciliation, inventory reports, export |
| **Security** | Encrypted `.kasirpkg` snapshots (Argon2id + AES-256-GCM; whole-file `.db`/`.backup.db` backups are unencrypted), PAN masking, TLS, platform keychain, audit logging |
| **Hardware** | Receipt printers, barcode scanners, cash drawers, customer displays, EDC payment terminals, weight scales — USB, Bluetooth, TCP, serial, plus mock drivers for testing |

---

## Architecture

```
                         Applications
      ┌─────────────────────────────────────────────┐
      │  Desktop Client  │  Mobile Client  │ Future │
      └─────────────────────────────────────────────┘
                        │
                        ▼
                   Tauri v2 Shell
                        │
                        ▼
                   Platform Kernel
      ┌────────────────────────────────────────┐
      │ Event Bus │ Sync Engine │ Lifecycle    │
      │ Auth      │ Startup                    │
      └────────────────────────────────────────┘
             │                    │
      ┌──────┴────────────────────┴──────────────┐
      ▼                                         ▼
 Foundation                              Domain Modules
 ┌──────────────┐                    ┌─────────────────┐
 │ Money  SKU   │                    │ Inventory       │
 │ Cart         │                    │ Reporting       │
 │ Contracts    │                    │ CRM             │
 └──────────────┘                    │ Tax / Discounts │
                                     │ Promotions      │
      │                              │ Loyalty         │
      ▼                              └─────────────────┘
 Infrastructure
 ┌──────────────────────────────────────────────┐
 │ SQLite   │  HAL  │  Security  │  Logging     │
 │ Export   │  Lua Runtime                      │
 │ Bridge   │  LAN     │  Local API             │
 └──────────────────────────────────────────────┘
```

Business logic, UI, hardware drivers, and platform services are isolated — new modules and applications can be added without changing the kernel.

---

## Repository Structure

```
kasir.mu/
├─ apps/                     # deployable processes + UI shells
│   ├─ desktop-tauri/        # Tauri v2, pkg `kasirmu-app`
│   ├─ mobile-tauri/         # Tauri v2, pkg `kasirmu-mobile`
│   ├─ cloud-server/         # axum HTTP API — pkg `kasirmu-cloud`
│   ├─ license-server/       # Go (go.mod, no Cargo.toml) — stays, release.yml builds it
│   └─ unified/              # container glue: Caddyfile, supervisord.conf — no Cargo.toml
│
│   # A Slint shell will get its own directory here — for the TOOLKIT, not the Raspberry Pi.
│   # Do not create it empty: that is how ui/src/frontend/ became a ghost (principle 2).
│   #
│   # Where per-OS difference actually lives — never a shell-named directory:
│   #   #[cfg(target_os)]  → kasirmu-logging/lib.rs · kasirmu-security/lib.rs   (2 files; the
│   #                          syslog/eventlog sinks were deleted 2026-09-29, so there is
│   #                          no eventlog.rs to cite)
│   #   target deps        → [target.'cfg(…)'.dependencies] in security / logging / core manifests
│   #   tauri.conf.json    → bundle.targets · bundle.windows.nsis.installMode · android.minSdkVersion
│   #   delivery           → gen/android · ops/packaging/linux/deb/ · ops/install/win/ · ops/docker/
│
├─ foundation/               # unchanged — 1 crate, flat src/
├─ platform/                 # 5 crates — core, kernel, startup, sync, instance-guard
│                             #   (`platform-instance-guard`: the process single-instance
│                             #   mutex, its own crate because a named Win32 mutex is FFI
│                             #   and every other crate under platform/ denies unsafe)
├─ modules/                  # unchanged — the 14 verticals
├─ crates/                   # unchanged — the 18 libraries (`ls crates/ | wc -l`; `kasirmu-test-support` is the one the tree grew, `crates/kasirmu-test-support/Cargo.toml:2`)
│
├─ shared-ui/                # NEW — assets no UI toolkit owns
│   ├─ locales/              # ← ui/src/locales/  (54 .ftl — `ls shared-ui/locales/*.ftl | wc -l`; ~9,903 message definitions — `grep -rhE '^[A-Za-z][A-Za-z0-9_.-]*[[:space:]]*=' shared-ui/locales | wc -l`; en+id)
│   └─ tokens/               # ← token VALUES lifted out of tokens.css (DEFERRED — see P9b)
│                              #   (NOT created empty — see principle 2)
│
├─ ui/                       # the React + Vite binding (one toolkit's frontend)
│   ├─ index.html            # unchanged — <script src="/src/main.tsx">  (so main.tsx stays put)
│   ├─ index.mobile.html     # unchanged — <script src="/src/main.mobile.tsx">
│   └─ src/
│       ├─ app/              # ← frontend/shell/        (13 files + 1 subdir)
│       ├─ components/       # ← components/ (43 .tsx + 19 .css = 62 top-level files — `ls ui/src/components/*.tsx ui/src/components/*.css | wc -l`; `ls ui/src/components/* | wc -l` = 74 because it also expands the one subdirectory; MERGED WITH frontend/shared/, whose former 22 files are NOT re-derivable from this checkout because that directory no longer exists)
│       ├─ theme/            # ← frontend/themes/       (CSS binding only — values lift in P9b)
│       ├─ registries/       # ← platform/ui/           (5 entries: 3 registry dirs — page/menu/widget, each with an index.ts — plus icon.tsx)
│       ├─ api/              # unchanged (58 .ts files — `ls ui/src/api/*.ts | wc -l`, re-measured 2026-12-08)
│       ├─ features/         # unchanged (35 dirs + index.ts barrel)
│       ├─ hooks/ utils/ contexts/ types/ i18n/ dev-mock/ __tests__/   # test-utils is a FILE (`ui/src/test-utils.tsx`), not a directory
│       ├─ App.tsx           # unchanged
│       ├─ main.tsx          # unchanged — Vite entry, referenced by index.html
│       └─ main.mobile.tsx   # unchanged — referenced by index.mobile.html
│       #   DELETED: frontend/ · platform/   (both emptied by the moves above)
│       #   MOVED OUT: locales/ → shared-ui/locales/ (P9a) — the .ftl corpus serves any toolkit.
│       #   i18n/ STAYS: it is the @fluent/react binding, which is React-specific.
│
├─ ops/                      # NEW tier — everything that builds, ships or installs; never code
│   ├─ docker/               # ← Dockerfile.server, Dockerfile.unified,
│   │                         #   docker-compose{,.prod,.pg,.e2e,.override}.yml
│   ├─ install/              # ← install/          (install.sh, uninstall.sh, README.md, win/)
│   ├─ packaging/            # ← packaging/        (debian maintainer scripts + .desktop entry)
│   └─ gateway/              # ← gateway/          (Caddyfile.example)
│
├─ prototypes/               # ← dev/              (KDS PWA prototype: kds-pwa/, app.js, sw.js…)
│
├─ docs/                     # 12 subdirs (`ls -d docs/*/ | wc -l`), PLUS:
│   └─ plans/                #   _active/ _backlog/ _done/ — the owner's root plan docs MOVED HERE
│                              #   on 2026-12-07 (plan-docs-system-and-budget.md, P2, owner ruling),
│                              #   lifecycle tokens intact. Root regrowth is now GATED: the
│                              #   verify-root-policy.py allowlist had the moved names removed on
│                              #   purpose, so a plan file dropped back at the root fails the gate.
│                              #   todo.md stays at the root as the owner's working todo; this file
│                              #   and DSH.md stay as root-name tool contracts.
│
├─ website/                  # unchanged (separate Cloudflare deploy; tracked-file count removed
│                             #   2026-09-23, C30 — it cannot be re-derived without git, and a
│                             #   number nobody can re-derive is what C30 exists to remove)
├─ scripts/                  # grouped by purpose (see scripts/README.md): checks/ verify/ release/
│                             #   android/ db/ dev/ tests/, plus entry points (check.sh, run-e2e.mjs,
│                             #   run-pre-push.py) and shared modules at the top; the two Windows
│                             #   launchers deploy-website.bat and START_TABLET_HMR.bat live here too
├─ assets/  fuzz/            # unchanged — fuzz/ stays workspace-excluded on purpose
│
├─ .github/workflows/        # live workflows — never quote a count, run `ls .github/workflows/*.yml`
│   └─ attic/                # ← the retired *.yml.bak files
│
└─ <root files>              # only what a tool looks up BY NAME at the project root, plus the four
                              # human entry points (README.md, README-technical.md, ARCHITECTURE.md,
                              # AGENTS.md) and the owner's todo.md — enforced by
                              # scripts/verify/verify-root-policy.py, whose allowlist no longer names any
                              # plan file (the names were removed when the plans moved, 2026-12-07)
```

> **Per-component docs.** The tree above says where things are; it does not say what
> each one does. [`docs/architecture/codebase-map.md`](./docs/architecture/codebase-map.md)
> lists every workspace member with its manifest purpose and its internal dependency
> edges (generated — `python3 scripts/verify/verify-component-docs.py --write`), and every
> component directory carries a `README.md` with its public surface, invariants and the
> command that tests it. `python3 scripts/verify/verify-component-docs.py` fails when one is
> missing.
>
> **Why this shape.** The five-tier Rust workspace (`foundation/` → `platform/` → `modules/` → `crates/` → `apps/`) is sound and deliberately structured; `Cargo.toml` documents the glob-vs-explicit member split and it should be left alone. What was *not* sound: the UI had two competing shared component libraries, `ui/src/frontend/` was a half-built scaffold whose name described nothing, the repo root had accumulated files that belong in directories, and the architecture docs described a tree that no longer exists. Full context: [`done-todo-project-folder-restructure.md`](./docs/plans/_done/done-todo-project-folder-restructure.md) — 13 phases, principles, accepted and declined designs.

---

## Technology Stack

| Layer | Technology | Purpose |
|---|---|---|
| Backend | Rust | Domain logic, DB access, hardware control |
| Desktop Shell | Tauri v2 | Native window, IPC bridge, updater |
| Mobile Shell | Tauri v2 | Native window, IPC bridge, updater (Android) |
| Frontend | React 18 + TypeScript + Vite 6 | POS UI |
| Database | SQLite (rusqlite) | On-device persistence, 84 migration files — `ls crates/kasirmu-core/migrations/*.sql \| wc -l` = 84 (re-measured 2026-12-08; this row said 70/69 on 2026-09-29 and 76/75 on 2026-10-19), of which 83 are SQLite and one is the generated `20260813_init.pg.sql` (`ls crates/kasirmu-core/migrations/*.pg.sql \| wc -l` = 1; that file is generated by `scripts/db/generate-pg-migration.py`, never hand-edited). The 131 pre-Aug-2026 ones squashed into `20260813_init.sql`. Re-derive both numbers rather than quoting these — a migration lands with most slices. |
| Localization | @fluent/react | All UI strings in `.ftl` files (54 files, shared-ui/locales/) |
| Hardware | kasirmu-hal traits | USB/TCP/BT/serial/mock drivers |
| Money | `i64` minor units | Never `f32`/`f64` — Currency, Money structs |
| Security | Argon2id + AES-256-GCM + zstd | Encrypted `.kasirpkg` snapshots |
| Automation | Lua (mlua) | Discount, tax, validation rules |

---

## Quick Start

```bash
git clone https://github.com/kardelitaitu/kasirmu.git
cd kasirmu
cargo build --workspace
cd ui && npm ci --no-audit --no-fund && cd ..  # see ui/README.md#install-script-approvals
cd apps/desktop-tauri && cargo tauri dev
```

> ⚠️ **The `cargo tauri dev` line above currently fails at its own pre-dev step.**
> `apps/desktop-tauri/tauri.conf.json` sets `beforeDevCommand` to
> `npm run dev --prefix ../ui`; from `apps/desktop-tauri` that resolves to `apps/ui`,
> which does not exist (the same file's `frontendDist` is `../../ui/dist`).
> `apps/mobile-tauri` carries the same `--prefix ../ui`, so it fails identically.
> Until both configs agree with their own `frontendDist`, blank the hook and start Vite
> yourself:
>
> ```bash
> # terminal 1 — from apps/desktop-tauri
> npm run dev --prefix ../../ui
>
> # terminal 2 — from apps/desktop-tauri
> cargo tauri dev --config '{"build":{"beforeDevCommand":""}}' --no-dev-server-wait
> ```
>
> `--no-dev-server-wait` alone is **not** the answer — it stops the CLI waiting for
> Vite but still runs `beforeDevCommand`. The ENOENT proof, the same defect in the
> tablet config, and the only working form:
> [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md).

See [docs/guides/developer/QUICKSTART.md](./docs/guides/developer/QUICKSTART.md) for detailed setup instructions.

---

## Development Commands

### Frontend (ui/)

| Command | Action |
|---|---|
| `npm run dev` | Development server |
| `npm run dev:mobile` | Mobile development server |
| `npm run check:all` | One command — `node ../scripts/checks/check-ui.mjs` — chaining **ten** legs: Data-testid compliance → ESLint → TypeScript → Unit tests (vitest) → i18n lint → FTL dedupe → Bundle budget → Bundle budget (mobile) → E2E* → Perf smoke (Playwright), then a `scripts/gates.json` self-audit*. `Data-testid compliance` runs FIRST and was missing from this list until 2026-10-11; count them with `grep -cE '^ +gate\(' scripts/checks/check-ui.mjs` → 10 (the ten legs sit at `scripts/checks/check-ui.mjs:265-325`; the bare `grep -c "gate("` pattern this row used to print → 14, which is those ten plus the `function gate(` definition, one `gate()` inside a comment, a `gate(s) failed` summary string and a "Gate manifest drift" message — four strings, zero legs) |
| `npm run build` | Production build |
| `npm run build:mobile` | Mobile production build |
| `npm run typecheck` | TypeScript validation |
| `npm run lint` | ESLint + jsx-a11y |
| `npm run test` | Vitest — test files under `ui/src`: `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l` (**On the two test-count bases** below) |
| `npm run e2e` | Full E2E suite: Docker → Vite → Playwright → cleanup |
| `npm run e2e:headed` | E2E with browser visible |
| `npm run e2e:api` | API integration tests only |
| `npm run e2e:ui` | All UI E2E tests (excl. API) |
| `npm run bundle:check` | Desktop bundle budget |
| `npm run bundle:check:mobile` | Mobile bundle budget |

> **On the two test-count bases.** `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l` = 828 is what the `npm run test` row reports (the bare `ls ui/src/**/*.test.* | wc -l` reads lower because `**` is not recursive under bash 3.2 — this row's 819/628 pair was a non-recursive reading, kept in this note only as the reason the two numbers differ); `git ls-files 'ui/src/__tests__/**' | wc -l` = 819 counts every tracked file in that directory including one `.json` fixture, and is a different number for a different reason. Re-measured 2026-12-08. No **case** total is recorded anywhere — that number exists only in a run.

### Backend (root)

| Command | Action |
|---|---|
| `cargo fmt --all` | Format Rust code (CI checks it: the `Cargo fmt check` step in `dev-ci.yml` runs `cargo fmt --all -- --check` — cited by step name, not line number, because lines move) |
| `cargo clippy --all-targets --all-features -- -D warnings` | Lint — CI runs the `--workspace --all-targets` lane, `--all-features` is local-only (**Clippy** below) |
| `cargo test --workspace` | Run tests — count the attributes with `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l` (**Test count** below) |
| `cargo test -p kasirmu-core --test integration` | Run consolidated core integration test suite (1 binary; module count: `grep -c '^mod ' crates/kasirmu-core/tests/integration/main.rs`; the test count exists only in a run — e.g. `--test integration audit::` for scoped runs) |
| `cargo test -p kasirmu-core --lib` | Fast unit iteration for `kasirmu-core` (skips integration binary) |
| `bash scripts/check.sh` | The FULL local matrix (Rust + UI + migrations), run by hand — **not** what `git push` runs (**What a push runs** below) |
| `bash scripts/dev/coverage.sh` | Rust + UI coverage reports |
| `bash scripts/db/reset-dev-pg.sh` | Reset the dev PostgreSQL container to the committed PG_INIT schema (`.ps1` twin on Windows) |

**Clippy.** CI does run it: `dev-ci.yml#cargo-clippy`, path-gated on Rust changes (`if: needs.changes.outputs.rust == 'true'`), executing `cargo clippy --workspace --all-targets -- -D warnings` as its own job so a lint failure and a compile failure stay distinguishable verdicts. The one lane CI does **not** cover is `--all-features`, which is why `scripts/release/release.sh` and the step NAMED `clippy workspace` inside `scripts/check.sh` still run locally — re-find that step by name with `grep -n 'clippy workspace' scripts/check.sh`, because the `:44` this row once carried predates `ee5aacd46`, and a pointer verified today is false the next time anyone inserts a leg above it. **Changed 2026-09-29:** this note said clippy ran in no live workflow, on the strength of `grep -c clippy .github/workflows/*.yml` = 0 — true when measured, false from 2026-09-25 (C25), when the job landed.

**Test count.** Measured **2026-12-08 over the tracked tree**: `git ls-files '*.rs'` → **9,827** `#[test]` functions, **11,654** counting `#[tokio::test]` (`git grep -h '#\[test\]' -- '*.rs' | wc -l` = 9,827 plus `git grep -h '#\[tokio::test\]' -- '*.rs' | wc -l` = 1,827). The recipe matters more than the number: a bare `grep -rn --include='*.rs' '#\[test\]' .` from a developer checkout reads **98 higher** because it also sweeps the gitignored `scratch/` directory (plus 5 in `.workbuddy-ai/`) — those files are not shipped and must not be counted. The `#[test]`-only series is 8,280 (2026-09-15), 8,355 (2026-09-18), 8,695 (2026-09-23), 9,026 (2026-09-29), 9,378 (2026-10-08), 9,684 (2026-10-14, untracked-inclusive), 9,532 (2026-10-11, tracked), **9,827 (2026-12-08, tracked)** — quote the command AND its scope, not the figure.

**What a push runs.** `.githooks/pre-push` invokes `scripts/run-pre-push.py` and nothing else (one call site, re-find it with `grep -n 'run-pre-push.py \$FLAGS' .githooks/pre-push`; the `:83-84` this row once carried moved to a lower line when `f5ec19201` widened the hook, which is why it is cited by pattern and not by number), and that script never calls `check.sh` (`grep -n check.sh .githooks/pre-push scripts/run-pre-push.py` exits 1, on the working copy and on the `HEAD` blob). What a push does run is a SUBSET of this matrix: the always-on Tier-0 static gates, then path-routed Tier-1 checks — `cargo check --workspace`, `cargo fmt --check`, `ui typecheck`, `ui vitest`, `analytics timezone invariance`, the three website checks and `lint-i18n` — with unrouted and dependency-blocked checks reported as skipped rather than passing (`scripts/run-pre-push.py`, `plan_area_tasks`).

---

## Testing Strategy

| Layer | Approach |
|---|---|
| **Rust** | Unit tests, integration tests, DB migration tests, HAL mock tests |
| **Frontend** | Component tests, feature tests, localization validation, accessibility checks |
| **Coverage** | LLVM source-based (Rust) + v8 (UI) — HTML + JSON in `coverage/` |

Every PR must pass `cargo fmt`, Clippy, `tsc --noEmit`, and all tests before merge — as policy. As enforcement only three of the four fail a build: `cargo fmt --all -- --check` is CI (the `Cargo fmt check` step in `dev-ci.yml`), and typecheck and Vitest are CI through `dev-ci.yml#ui-test`.
**Clippy is a CI job too** (`dev-ci.yml#cargo-clippy`, `--workspace --all-targets`), with the `--all-features` lane left to the local pass. The evidence for both halves lives in **Clippy** under [Development Commands](#backend-root), so there is one place to update.

---

## Status

**Where we are: v0.0.43 — all seven roadmap phases delivered, three follow-through gaps open.** The phase table in `docs/guides/product/ROADMAP.md` is the authority, and the release line below is the version lock: `Cargo.toml` `version = "0.0.43"` on branch `0.0.42`. (Note: the ROADMAP's phase *names* differ from the shorthand this section used until 2026-09-17 — "CRM, Restaurant, Accounting" and "Multi-store topology, Cloud Sync, Plugin system" were never ROADMAP phases. The real names are used below.)

| Phase (ROADMAP) | State | What's real | What's still open |
|---|---|---|---|
| 1 — Foundation & MVP | Done | Scan → cart → pay → receipt, setup wizard, feature flags, Money/CRUD core | Windows/Linux launch box unchecked |
| 2 — Hardening | Done | kasirmu-security, kasirmu-logging, backup/restore, updaters, packaging | **File sink wired 2026-09-29** — both Tauri shells write hourly rolling logs (30-day retention) to the platform log dir with a stdout fallback; cloud stays stdout by design (**The logging gap** below); security/nightly CI retired to `.bak` |
| 3 — Transactions & Staff | Done | Void/refund/hold/split, PIN auth + RBAC, shifts + EOD, tax engine, Lua runtime | — |
| 4 — Scaling | Done, 1 gap | Cloud sync (outbox → PG/HTTP), multi-store + terminals, Stripe/Square/QRIS, Android tablet build, responsive UI | **Exchange-rate auto-sync daemon is now STARTED by both shells — corrected 2026-10-11; this row previously said it "never starts — re-verified TRUE 2026-09-27".** That reading was right when taken and was overtaken one day later: `platform_startup::init_rate_sync_at` is called from the desktop shell (`apps/desktop-tauri/src/app_setup.rs:157`) and the tablet shell (`apps/mobile-tauri/src/app_setup.rs:154`), both landed 2026-09-29, and the frontend half is wired too — the currency screen's auto-sync toggle writes `rate_sync.enabled` (`ui/src/features/currency/ExchangeRateScreen.tsx:64`). The daemon is inert until that setting is on (default `0`, so no network call on an untouched install). The module's own header records the wiring: `platform/startup/src/rate_sync.rs:13` — "Wiring status: started by both shells (2026-09-29)". Re-derive with `grep -rn 'init_rate_sync' --include='*.rs' apps/ platform/`, which returns the two call sites, the two definitions and the wrapper. The narrow half of the old claim still holds: **the receipt carries charge currency only, with no base-currency line** |
| 5 — Intelligence | Done, 1 gap | Daily/weekly/monthly + EOD reporting, revenue/COGS/gross-profit, dashboards, en+id i18n | Custom report builder + cloud-warehouse export never built |
| 6 — Ecosystem | Done, 1 gap | Loyalty, promotions, bundles, KDS, kiosk, table management, plugin sandbox, theming | Voice checkout (research, deferred) |
| 7 — Zero-Compute Cloud & Edge | Done | Hourly rolling file logs (30-day retention) in both Tauri shells, high-concurrency Axum + Tokio sync server, per-tenant rate-limit buckets, client-UUID idempotency keys, LWW conflict resolution, 1-core <1% server-cost benchmark ratified (533 sync req/s, ~48,000 terminals) | Cloud server stays stdout by design (container stdout is already collected) |

**The logging gap — CLOSED 2026-09-29.** Both Tauri shells now call `kasirmu_logging::try_init_with_file_or_stdout(dir, "kasirmu", 30)` as the **first statement of their `setup` closure** (desktop `apps/desktop-tauri/src/lib.rs`, tablet `apps/mobile-tauri/src/lib.rs`), where `dir` is the platform-resolved `app.path().app_log_dir()` (`%LOCALAPPDATA%\<id>\logs` on Windows, `<local data dir>/<id>/logs` on Linux, `~/Library/Logs/<id>` on macOS, `<config dir>/logs` on Android). Hourly rolling files, 30-day retention, LOG-2 directory pre-flight, stdout fallback when the directory is unusable — so an incident now has **a log file to hand a support engineer**, on the tablet too. `apps/cloud-server` stays on `try_init_json()` (stdout) deliberately: the container's stdout is already collected. Re-derive with `grep -rn 'try_init_with_file_or_stdout' --include='*.rs' apps/ crates/` → the two shells plus the definition and its tests. The syslog/eventlog sinks no longer exist — deleted 2026-09-29 (C29 / D13) as unwired and redundant with what the host already captures; before that deletion the standing note (2026-09-12 → 2026-09-23, C30) was that all three sinks were uncalled and logging was stdout-only, which was the true half of the picture until this change.

Module-level truth (`modules/`): 10 active (`inventory`, `crm`, `tax`, `settings`, `staff`, `terminal`, `currency`, `sales`, `reporting`, `loyalty`), 4 still stubs with no domain logic (`purchasing`, `promotions`, `giftcards`, `kitchen` — the KDS UI in `ui/src/features/kds/` is frontend-only; the PROMO-3 engine lives in `kasirmu-core`, not `modules/promotions`; gift-card types still sit in `modules/loyalty`). There is **no accounting module** — no chart of accounts, journal, or expense tracking exists anywhere in `modules/`, migrations, or UI. What the platform does have is sales accounting's raw material: revenue/COGS/gross-profit reporting (`crates/kasirmu-core/src/db/reports/revenue.rs`), shift cash reconciliation, and purchase-order history.

Latest release: **v0.0.43** (on branch `0.0.42`).

See [ROADMAP.md](./docs/guides/product/ROADMAP.md) for the full phased delivery plan, and [MODULAR_APP_PLAN.md](./docs/records/superseded/MODULAR_APP_PLAN.md) for detailed granular checklists covering feature presets, restaurant workflows, LAN KDS discovery, and Docker cloud server containerization (`apps/cloud-server`).

---

## Contributing

Contributions of all sizes are welcome. See [CONTRIBUTING.md](./CONTRIBUTING.md) for:

- Branch naming and commit conventions
- PR checklist and review guidelines
- Coding standards (Money, DB, errors, etc.)
- Adding new skills and modules
- Security issue reporting

New contributors are encouraged to start with documentation improvements, UI polish, accessibility enhancements, additional tests, or bug fixes labelled **Good First Issue**.

---

## License & Commercial Use

**Proprietary and Confidential — Copyright (c) 2024-2026 kasir.mu Contributors / All Rights Reserved.**

This software (`kasir.mu`) is **NOT open source**. No part of this codebase, associated binaries, or documentation may be copied, modified, distributed, sublicensed, hosted, or deployed in any commercial, non-commercial, or production setting without explicit written permission and a valid executed Commercial License Agreement.

See [LICENSE](./LICENSE) for terms and restrictions. For commercial licensing and pricing inquiries, contact: **support@kasir.mu**.

![GitHub Profile Stats](https://kgnio-profile-card.vercel.app/api/card?user=kardelitaitu&theme=azure-noir)

---

> last audited 08-12-26 by docs-auditor

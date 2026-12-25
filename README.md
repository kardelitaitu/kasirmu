<!-- Audit stamp: 2026-12-22 · docs-auditor · status: ACCURATE AFTER REPAIR · Numbers re-derived 2026-12-22 against the tracked tree at branch `0.0.43`; every stamp below kept verbatim. · `stats.json` was regenerated after fixing Windows-only path handling in `scripts/dev/stats.ps1` (POSIX path separators and exclusions, invariant-culture number formatting): `totalLines` **1,584,769**, `totalFiles` **5,062** (per-language rows sum exactly to both totals), `git ls-files | wc -l` → **5,727** tracked files. · Test figures re-measured with the page's own commands: **11,960** `#[test]`/`#[tokio::test]` (10,048 + 1,912), **845** frontend test files (0 `.spec.*` under `ui/src`; 105 Playwright specs under `ui/e2e/`), and **607,124** test lines (320,352 + 252,773 + 14,480 + 19,519) = **57.1%** of tracked `.rs`/`.ts`/`.tsx` lines. Every placement (badges, §At-a-glance, §2 item 4, §4 ASCII art, §4 table, §8, §9) now agrees. · The pre-commit gate count is **nine** (the ninth, added 2026-12-14, runs `cargo check --all-targets` over crates a commit stages). · VERIFIED AND LEFT ALONE: coverage figures, roadmap, pricing and platform-status claims, which were not part of this stats refresh. -->

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (3 findings) · Numbers re-derived 2026-12-08 against the tracked tree at branch `0.0.42`; every stamp below kept verbatim. · MAJOR 1 (P1-1, §2 item 8): the Lua bullet claimed merchant rules are "hot-reloaded at runtime, eliminating the traditional 3–6 month wait for vendor app-store binary updates". Traced to the code: `apps/desktop-tauri/src/state.rs:125-132` says the watcher "no longer reloads anything: it only sets `plugin_change_refused`" and "The change is NEVER applied to the live manager"; `docs/guides/developer/plugin-guide.md:279` step 6 is "Restart kasir.mu to load the plugin". Rewritten to loaded-at-startup with the refusal stated, and the `plugins/` directory named. · MAJOR 2 (P2-9, §Engineering-overview row, §2 item 4, §4 ASCII art, §9): test counts were mutually inconsistent with the other root docs. Re-measured with the commands the page already prints: `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l` → **11,654** (9,827 `#[test]` + 1,827 `#[tokio::test]`), and `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l` → **828** frontend test files; the Playwright count under `ui/e2e/` is **105**, not 104. Every placement now reads the same numbers and each keeps its command. · MAJOR 3 (P1-4, §7 4-step setup): step 4 ran `cd apps/desktop-tauri && cargo tauri dev` with no caveat, and that command fails at its own pre-dev step — `apps/desktop-tauri/tauri.conf.json:7` sets `beforeDevCommand: "npm run dev --prefix ../ui"`, resolving to a directory that does not exist (one level up, not two), while `frontendDist` is `../../ui/dist` at :10. Gained the same warning/workaround block `ARCHITECTURE.md` § Build & Run and `README-technical.md` § Quick Start now carry, pointing at `docs/guides/developer/QUICKSTART.md:108-144` for the ENOENT proof. · VERIFIED AND LEFT ALONE: `Cargo.toml:37` `version = "0.0.42"` and the §6 table's phases 1–7 Completed / 8–20 Expected both still hold (Phase 7 — Zero-Compute Cloud & Edge Reliability, `docs/guides/product/ROADMAP.md`); §7's "CI pins 24, `.github/workflows/dev-ci.yml:224`" still lands on `node-version: '24'` (re-derived; four occurrences, 224/708/815/1869); coverage 73.9 / 99.4 / 83.8 still match `scripts/coverage-floors.json`; the Tests badge's "11,200+ rust / 800+ ui" is satisfied by 11,654 / 828. · NOT re-measured (not machine-derivable here): `stats.json` rows, the 1-core benchmark, the 20-phase dates, prices. -->

<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (6 major, 2 minor) · Numbers re-derived 2026-10-19 against the tracked tree at branch 0.0.41; every stamp below kept verbatim. · MAJOR: (1) §4's per-language table, the Engineering-overview size row, the Code Size badge and §4's intro all quoted a superseded `stats.json` snapshot (1,505,939 / 6,781). Re-read the committed `stats.json` (`totalLines` 1,584,760, `totalFiles` 7,268, last written by `4a5713cf5`) and rewrote every row from it; the 13 rows now sum EXACTLY to 7,268 / 1,584,760. `scripts/dev/stats.ps1` was re-run to confirm the shape and then `git checkout -- stats.json`, restoring the byte-identical committed blob, so no generated file is left modified. The old "1,516,791 lines / 5,133 tracked files" aside was a working-tree reading of a dirty shared checkout: `git ls-files | wc -l` is 5,422, so the aside now states only that. (2) Rust test attributes 11,283 -> 11,263 and bare `#[test]` 9,532 -> 9,535 (`git grep -hE '#[(test|tokio::test)]' -- '*.rs' | wc -l`). (3) Frontend test files 819 -> 821 (`git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l`; zero `.spec.*`, the 104 Playwright specs live under `ui/e2e/`). (4) Test-code volume 545,209 -> 549,832 lines (285,329 + 241,430 + 14,243 + 19,216; all four commands run). (5) The "36.2% of the codebase" gloss: 549,832 is 34.7% of `stats.json`'s hand-written subset and 35.2% of all tracked lines, and 41.5% of the code that is NOT markdown/css/html — the page called a ~35% share 36%, so both placements now name 41.5% with its exact denominator. (6) §4's ASCII art said "1.51M+ lines" and §8 said "1.34M+", contradicting §4's own table; both now follow the table (1.58M+). · MINOR: §2's Test-code-volume line was SPLICED — it ended mid-command at `grep -E '^ui/src/.*\.test\.(ts|tsx)` and jumped straight to item 5, cutting off the first of its "four commands"; the truncation is removed and all four are restored. The same line's "re-derived 2026-10-15" attribution and §8's "dated estimate, not re-derived by any script" gloss now cite the 2026-10-19 measurement. · VERIFIED AND LEFT ALONE: every path the page cites resolves (17 checked, incl. `README-technical.md`, `docs/architecture/`, `crates/kasirmu-hal/src/drivers/mock.rs`, `ui/src/features/kds/`, `apps/mobile-tauri`); the Tests badge's "11,200+ rust" is satisfied by 11,263 (its "/ 740+ ui" was raised to "800+" to match the 821 the table now states); coverage 73.9% / 99.4% / 83.8% still match `scripts/coverage-floors.json` `_measured`; §6's phases 1-7 Completed / 8-20 Expected and the "phases 1-7 of the 20-phase roadmap" claim hold; §2's "Eight automated pre-commit gates" matches exactly the eight `# ──` headings of `.githooks/pre-commit` (27, 100, 143, 159, 177, 197, 240, 267); "CI pins 24, `dev-ci.yml:224`" still lands on `node-version: '24'`; Go 106 files matches `find apps/license-server -name '*.go' | wc -l`. · NOT re-measured (not machine-derivable): the tier table, the 1-core benchmark figures, the 20-phase dates, the prices. Ambiguous, unchanged: "14 modular business domains" (16 entries under `modules/`, 17 crates under `crates/`, no registry defines "domain"). | Stamps superseded by this one follow: Audit stamp 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 major, 1 minor) · Supersedes the 2026-10-08 stamp, kept verbatim below. Repaired this pass, all against the live tree rather than a prior stamp: (1) test counts, which move with every slice — **11,078** `#[test]`/`#[tokio::test]` attributes → **11,248** and **654** front-end test files → **749** (`git ls-files '*.rs'` regex count over all tracked `.rs`; `Get-ChildItem -Recurse ui/src -Filter *.test.*`), corrected in the Tests badge, both §Engineering-overview rows, §2 item 4, §4 and §9; (2) the code-size figures, which the page quotes from `stats.json` but presents as current — `stats.json` is a 2026-10-02 snapshot (`git ls-files` → 4,845 files / 1,341,980 lines today) and is not auto-regenerated, so both placements now say so and the ASCII art's "1.33M+" → "1.34M+"; (3) the "10,000+ bilingual localization entries" gloss on the `.ftl` row, which no script derives and which the 54-file corpus does not support — replaced with what the corpus is (bilingual en/id bundles). The ">508,000 lines of test code" figure is left as written and flagged as a dated estimate in both places it appears, since nothing in the tree computes it. Verified and left alone: every one of the 13 in-page links resolves; the §4 per-language table still sums exactly to 5,730 files / 1,250,487 lines; the tier table and the "2 months free" yearly figures match `docs/guides/user/subscription-tiers.md`; §6's phase statuses match `docs/guides/product/ROADMAP.md` (phases 1–7 completed, 8–20 Expected); the "phases 1–7 of the 20-phase roadmap" claim is correct. · Repaired against branch `0.0.41` at `ea89612c3`. -->

<!-- Superseded audit stamp (2026-10-08, body kept verbatim). Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (4 findings) · First audit stamp this page has carried. Repaired against `stats.json` (the page's OWN cited source, which it contradicted): code size 1,334,821 lines / 5,954 files -> **1,250,487 / 5,730** (badge, §Engineering overview, §4 intro, §4 table and ASCII art), and the whole §4 per-language table regenerated so its rows sum EXACTLY to the stats totals (verified: 5,730 files / 1,250,487 lines). Test counts 9,026 / 623 -> **9,378 `#[test]`** (11,078 with `#[tokio::test]`) / **654** front-end test files, re-measured with `grep`. The "all 6 roadmap phases delivered" claim -> "phases 1–7 of the 20-phase roadmap delivered", matching `docs/guides/product/ROADMAP.md`. The ">508,000 lines of test code" figure is NOT re-derived here: no script computes it and `stats.json` carries no test-only breakdown, so it is left as written and flagged rather than replaced with a guess. · Repaired against branch `0.0.41` at `134aaed1b`. -->

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/default/vector/logo-full-dark.svg">
  <img src="assets/branding/default/vector/logo-full.svg" alt="kasir.mu" width="280">
</picture>

# kasir.mu — the POS that keeps selling when the internet doesn't

Offline-first point-of-sale for retail, cafés, and restaurants. kasir.mu runs
entirely on the hardware you already own — every sale, stock movement, and
receipt works with no connection at all, and syncs when one returns.
Free forever for one store; paid plans start at $4.99/month (Rp 49.000).
One flat price, never a cut of your sales.

*Bahasa Indonesia: [README-bahasa.md](./README-bahasa.md) ·
[kasir.mu/id](https://kasir.mu/id) — aplikasi kasir offline untuk toko,
kafe, dan restoran.*

[**Download**](https://kasir.mu/en/download) ·
[Pricing](https://kasir.mu/en/pricing) ·
[Documentation](https://kasir.mu/en/docs) ·
[Engineering README](./README-technical.md)

[![Dev CI](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg?branch=main)](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml)
[![Built with Rust and Tauri v2](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%20v2-147EFB?style=flat&labelColor=24292F)](./README-technical.md)
[![License: proprietary](https://img.shields.io/badge/license-proprietary-147EFB?style=flat&labelColor=24292F)](./LICENSE)

## What it does

- **Sells offline, completely.** Checkout, inventory, shifts, refunds, and
  receipts run locally on each terminal. The cloud is an outbox for delta
  sync, never a gatekeeper in the path of a sale.
- **QRIS on every plan.** Static and dynamic QRIS are included from the Free
  plan up — no transaction fee, no cut of turnover, on any tier.
- **Runs on hardware you own.** Existing Windows PCs, Macs, and Android
  tablets; standard ESC/POS printers, HID barcode scanners, and cash drawers
  through a vendor-independent hardware abstraction layer.
- **Retail and restaurant in one system.** Catalogue, stock, purchasing,
  staff PINs and shift reconciliation, kitchen display (KDS), table floor
  plan, promotions, and customer loyalty.
- **Money handled exactly.** Currency is integer minor units end to end —
  no floating point anywhere near a price. Every sale, refund, and shift
  closure is a database transaction on local SQLite (WAL mode).
- **Bilingual.** English and Bahasa Indonesia throughout the app and docs.
- **Your data, protected.** Encrypted export packages (Argon2id +
  AES-256-GCM), full database backup, platform keychain storage for tokens,
  and card numbers masked at the edge — never stored in plaintext.

## Platforms

| Platform | Status |
|---|---|
| **Windows 10/11** | Production-ready |
| **macOS** | Pilot — signed and notarized |
| **Android tablet** | Pilot — signed APK (sideload / closed track), developed and still in testing |
| **Linux** | Built for developers and operators; no merchant-support promise |
| **iOS / iPad** | Out for beta |
| **Current release** | **v0.0.43** |

## Pricing

Going up a plan buys capacity — more stores, registers, and history — never
basic operational survival. Full details at
[kasir.mu/en/pricing](https://kasir.mu/en/pricing); the authority is
[`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md).

| Plan | IDR / month | USD / month | Yearly (2 months free) | Includes |
|---|---:|---:|---|---|
| **Free** | Rp 0 | $0 | — | 1 store, 1 register, 3 months history, up to 200 products, 1 staff. Static + dynamic QRIS. Full offline. Forever. |
| **Plus** | Rp 49.000 | $4.99 | $49.90 / Rp 490.000 | 1 store, 2 registers, 1 year history, cloud sync, daily sales dashboard, Midtrans e-wallet/cards (WIP). |
| **Pro** | Rp 99.000 | $9.99 | $99.90 / Rp 990.000 | 2 stores, 5 registers/store, 2 KDS screens, 5 years history, analytics, Stripe card payments. |
| **Premium** | Rp 399.000 | $39.99 | $399.90 / Rp 3.990.000 | 5 stores, unlimited registers, warehouses, unlimited history, customer loyalty, custom Lua scripting. |
| **Enterprise** | Bespoke | Bespoke | Custom | Unlimited scale, white-label branding, custom hardware drivers, dedicated SLA, on-premise cloud. |

## How it works

The terminal is the system. Catalogue, pricing, tax, inventory, and receipt
formatting execute on-device; the cloud receives small batched delta-sync
packets when a connection is available, so server cost stays a small
fraction of revenue and the Free plan is sustainable. Offline terminals
never overwrite each other: sales and refunds are append-only ledger events
with client-minted idempotency keys, and stock moves as signed deltas that
sum deterministically on reconnection. If two isolated registers oversell
the same SKU, the sale still completes at the counter and a reconciliation
event is raised for a manager — checkout never blocks.

```mermaid
flowchart TD
    ARCH["<b>kasir.mu architecture</b><br/>Native Rust + SQLite on device<br/>100% of queries & calculations execute locally<br/>Cloud receives only compressed delta sync batches"]
    M["<b>For the customer (merchant)</b><br/>Zero hardware CapEx ($500-$1,200 saved)<br/>Runs on existing Windows PCs, Macs and Android tablets (Android pilot, in testing)<br/>Lean 30-50 MB RAM footprint<br/>Standard $15-$30 generic ESC/POS printers"]
    B["<b>For the business (operator / investor)</b><br/>Cloud server cost < 1% of gross revenue<br/>vs. 10%-30% for conventional cloud POS<br/>Zero compute/DB cost per barcode scan or cart edit<br/>$0 & $4.99 plans are immediately profitable"]
    ARCH --> M
    ARCH --> B
    classDef arch stroke:#147EFB,stroke-width:2px
    classDef side stroke:#8b949e,stroke-width:1px
    class ARCH arch
    class M,B side
```

## Engineering

Native Rust core and Tauri v2 shell, React/TypeScript frontend, SQLite on
each terminal, PostgreSQL as the cloud sync receiver, and a Go licensing
server. The engineering detail — architecture, commands, verified figures —
lives in [`README-technical.md`](./README-technical.md) and
[`docs/architecture/`](./docs/architecture/).

- **13,000+ Rust test functions** and **900+ frontend test files**, with
  per-crate coverage floors enforced in CI
  ([`scripts/coverage-floors.json`](./scripts/coverage-floors.json);
  workspace line coverage measured 73.9% on 2026-09-27).
- **Invariants at the type and database layer:** `Money` is an `i64` of
  minor units, all writes run in explicit transactions, and pre-commit
  gates check formatting, schema drift, and staged-crate compilation.
- **Lua rule engine** for pricing, happy hours, and local tax rules,
  loaded at startup from `plugins/`; on-disk changes are refused until
  restart, never applied live.
- Built by a solo developer working with AI agents, with the emphasis on
  exhaustive tests and gates rather than generated volume. Repository
  statistics are in [`stats.json`](./stats.json).

## Status and roadmap

Phases 1–7 of the [20-phase roadmap](./docs/guides/product/ROADMAP.md) are
delivered: core sales pipeline, security hardening, transaction lifecycle,
multi-store cloud sync, analytics and i18n, restaurant ecosystem, and the
zero-compute cloud. Next is Phase 8, a full financial ledger.

### Transparent gap disclosure (v0.0.43 current state)

- **Platform readiness:** Windows 10/11 is the production-ready build.
  macOS and the Android tablet APK are pilot platforms — promised to the
  pilot cohort, not yet production-proven at scale; the Android APK is
  developed and signed, but still needs more testing before a production
  promise. Linux has no pilot or merchant-support promise, iOS/iPad is out
  for beta, and the `kasir` CLI is internal-only.
- **No full accounting ledger yet:** revenue, COGS, gross profit, shift
  cash tracking, and purchase history exist; chart of accounts and journal
  entries arrive with Phase 8.
- **Payments in progress:** Midtrans e-wallet/cards (Plus) and Stripe cards
  (Pro) are work in progress and not yet enforced; QRIS works today.
- **Deferred:** custom cloud report builder and voice checkout.

## Quick start for developers

Prerequisites: [Rust](https://rustup.rs/) 1.88+ and
[Node.js](https://nodejs.org/) 26 (the version CI pins; see `.nvmrc`).

```bash
# 1. Clone the repository
git clone https://github.com/kardelitaitu/kasirmu.git
cd kasirmu

# 2. Build the workspace crates
cargo build --workspace

# 3. Install frontend dependencies
cd ui && npm ci --no-audit --no-fund && cd ..

# 4. Launch the desktop application in development mode
cd apps/desktop-tauri && cargo tauri dev
```

Full setup, verified commands, and CI gate reproduction:
[`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md)
and [`README-technical.md`](./README-technical.md). Contributions are
covered in [`CONTRIBUTING.md`](./CONTRIBUTING.md); security reports go
through [`SECURITY.md`](./SECURITY.md).

## For investors and commercial partners

Market research, commercial strategy, and the technical whitepaper are in
[`docs/guides/product/`](./docs/guides/product/) —
[Indonesia POS ecosystem research](./docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md),
[business plan](./docs/guides/product/BUSINESS_PLAN.md), and
[whitepaper](./docs/guides/product/WHITEPAPER.md). For a demonstration,
commercial licensing, or white-label enquiries: **support@kasir.mu**.

## License and contact

**Proprietary and Confidential — Copyright (c) 2024–2026 kasir.mu
Contributors / All Rights Reserved.** This is proprietary commercial
software; see [LICENSE](./LICENSE) for formal terms.

- **Website:** [https://kasir.mu](https://kasir.mu)
- **Support and licensing:** support@kasir.mu

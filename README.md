<!-- Audited — full stamp history: docs/records/audits/root-README-audit-stamps.md -->

<p align="center">
  <picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/branding/default/vector/logo-full-dark.svg">
  <img src="assets/branding/default/vector/logo-full.svg" alt="kasir.mu" width="280">
  </picture>
</p>

<h1 align="center">kasir.mu — the POS that keeps selling when the internet doesn't</h1>

<p align="center">
Offline-first point-of-sale for retail, cafés, and restaurants. kasir.mu runs entirely on the hardware you already own — every sale, stock movement, and receipt works with no connection at all, and syncs when one returns. Free forever for one store; paid plans start at $4.99/month (Rp 49.000). One flat price, never a cut of your sales.
</p>

<p align="center">
  <em>Bahasa Indonesia: <a href="./README-bahasa.md">README-bahasa.md</a> ·
<a href="https://kasir.mu/id">kasir.mu/id</a> — aplikasi kasir offline untuk toko,
kafe, dan restoran.</em>
</p>

<p align="center">
  <a href="https://kasir.mu/en/download"><strong>Download</strong></a> · <a href="https://kasir.mu/en/pricing">Pricing</a> · <a href="https://kasir.mu/en/docs">Documentation</a> · <a href="./README-technical.md">Engineering README</a>
</p>

<p align="center">
<a href="https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml"><img src="https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg?branch=main" alt="Dev CI"></a>
<a href="https://github.com/kardelitaitu/kasirmu/blob/stats-badge/stats.json"><img src="https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkardelitaitu%2Fkasirmu%2Fstats-badge%2Fstats.json&style=flat&labelColor=24292F" alt="Lines of code"></a>
<a href="https://github.com/kardelitaitu/kasirmu/releases/latest"><img src="https://img.shields.io/github/v/release/kardelitaitu/kasirmu?style=flat&labelColor=24292F&color=147EFB" alt="Release"></a>
<a href="./README-technical.md"><img src="https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%20v2-147EFB?style=flat&labelColor=24292F" alt="Built with Rust and Tauri v2"></a>
<a href="./LICENSE"><img src="https://img.shields.io/badge/license-proprietary-147EFB?style=flat&labelColor=24292F" alt="License: proprietary"></a>
</p>
<br>

## What it does

- **Retail and restaurant in one system.** Catalogue, stock, purchasing,
  staff PINs and shift reconciliation, kitchen display (KDS), table floor
  plan, promotions, and customer loyalty.
- **The full counter workflow.** Checkout, inventory, shifts, refunds, and
  receipts — all local, all offline-capable.
- **Bilingual.** English and Bahasa Indonesia throughout the app and docs.
- **Your data, protected.** Encrypted export packages (Argon2id +
  AES-256-GCM), full database backup, platform keychain storage for tokens,
  and payment card numbers are never stored or displayed — card
  payments run through the terminal/gateway, so no PAN reaches the
  database (the `mask_pan` helper exists but has no production caller).


## Platforms

**Windows 10/11** primary pilot platform · **macOS** pilot (Apple Silicon) ·
**Android tablet** pilot, still in testing · **Linux** developer/operator
only · **iOS / iPad** out for beta.

v0.0.43 is the latest published release and publishes only the unsigned
macOS arm64 DMG — no Windows, Android, or Linux build is attached, and
Gatekeeper will warn on first launch. v0.0.44 is in development.

**Current release** | **v0.0.44** (in development; v0.0.43 is the latest published release)


## Pricing

Going up a plan buys capacity — more stores, registers, and history — never
basic operational survival. Full details at
[kasir.mu/en/pricing](https://kasir.mu/en/pricing); the authority is
[`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md).

<p align="center">
  <img src="./assets/pricing.svg" width="920" alt="Pricing: Free Rp 0, Plus Rp 49.000, Pro Rp 99.000, Premium Rp 399.000 per month; stores, registers, history, offline checkout, QRIS with no fee, cloud sync">
</p>



## Core strengths

- **Checkout never blocks.** No connection, no cloud, no permission needed
  to sell — every sale completes on the terminal.
- **Money is exact.** Integer minor units end to end, no floating point
  near a price, every sale a database transaction.
- **QRIS with no cut.** Static and dynamic QRIS on every plan including
  Free. No transaction fee, no percentage of turnover.
- **Hardware you already own.** Existing PCs, Macs, and Android tablets;
  standard printers, scanners, and cash drawers. Nothing proprietary to
  buy.
- **Registers can't overwrite each other.** Offline sales merge
  deterministically on reconnection — conflicts become manager
  reconciliation events, never blocked checkouts.

## How it works

The terminal is the system. Catalogue, pricing, tax, inventory, and receipt
formatting execute on-device; the cloud receives small batched delta-sync
packets when a connection is available. Offline terminals
never overwrite each other: sales and refunds are append-only ledger events
with client-minted idempotency keys, and stock moves as signed deltas that
sum deterministically on reconnection. If two isolated registers oversell
the same SKU, the sale still completes at the counter and a reconciliation
event is raised for a manager — checkout never blocks.

<p align="center">
  <img src="./assets/how-it-works.svg" width="920" alt="A POS transaction online and offline: same checkout, same SQLite ledger, same receipt; sync happens now when online, or queues in the outbox until the connection returns">
</p>

## Engineering

<p align="center">
  <img src="./assets/engineering-stack.svg" width="920" alt="Engineering stack: Tauri v2 shells, React + TypeScript, Rust core, SQLite on device, PostgreSQL sync — guarded by 18,000+ tests, coverage floors, and CI gates">
</p>

Native Rust core with Tauri v2 shells for desktop and Android tablet, a
React/TypeScript frontend, SQLite on each terminal, PostgreSQL as the
cloud sync receiver, and a Go licensing server. Terminals sell offline
first and sync when a connection returns; registers on the same LAN can
also work against each other locally. The engineering detail —
architecture, commands, verified figures — lives in
[`README-technical.md`](./README-technical.md) and
[`docs/architecture/`](./docs/architecture/).

- **18,000+ Rust test functions** and **1,000+ frontend test files**, with
  coverage floors enforced in CI: per-crate for Rust
  ([`scripts/coverage-floors.json`](./scripts/coverage-floors.json)) and
  per-file (95%) plus total (96%) for the Go licensing server
  ([`scripts/go-coverage-floors.json`](./scripts/go-coverage-floors.json)).
  The floors and their measurement protocols live in those files, not in
  prose that can drift.
- **Invariants at the type and database layer:** `Money` is an `i64` of
  minor units, never a float; multi-statement writes run in explicit
  transactions, and a census gate baselines every write site without
  transaction evidence so a new one cannot land silently. Pre-commit
  gates grade the materialized commit tree — formatting, schema drift,
  staged-crate compilation, and identity, holder-liveness, redirect, and
  write-transaction censuses.
- **Lua rule engine** for pricing, happy hours, and local tax rules,
  loaded at startup from `plugins/`; a changed on-disk plugin set is
  refused until restart, never applied live.
- Built by a solo developer working with AI agents in parallel lanes,
  with the emphasis on exhaustive tests and gates rather than generated
  volume. Repository statistics are published to the [`stats-badge`](https://github.com/kardelitaitu/kasirmu/blob/stats-badge/stats.json) branch on every push to `main`.

## Status and roadmap

Phases 1–7 of the [20-phase roadmap](./docs/guides/product/ROADMAP.md) are
delivered: core sales pipeline, security hardening, transaction lifecycle,
multi-store cloud sync, analytics and i18n, restaurant ecosystem, and the
zero-compute cloud. Phase 8, the financial ledger, has started: the
general-ledger foundation (chart of accounts, balanced double-entry
journals, reversals, trial balance, account balances, statements incl.
opening balances, account hierarchy, and income statement / balance sheet /
cash flow queries in `kasirmu-core`), a standard 16-account
chart seeded at first-run provisioning with six tender mappings (posting
still opt-in until a revenue mapping is activated), persisted account
mappings, accounting-period close/reopen over IPC, a Settings → General Ledger screen
(seed, mappings, trial balance, income statement, balance sheet, and
journal list/detail/reversal), and opt-in automated sale posting have
landed. Posting is off until an active revenue mapping exists; then a
completed sale writes a balanced journal (debit each tender account,
credit revenue — gross, or total − tax when an active tax mapping splits
recorded tax to tax payable; an active COGS+inventory mapping pair adds
the cost pair, and exactly one of that pair active refuses the sale) and a
missing tender mapping rolls the sale back. Automated cash-payout posting
(opt-in expense+cash mapping pair) and receivable/payable settlement
posting (opt-in control mapping, fail-closed on a missing tender
mapping) have also landed; automated refund/void posting and any ledger
HTTP API surface have not.

### Transparent gap disclosure (v0.0.44 in development; v0.0.43 latest published)

- **Platform readiness:** Windows 10/11 is the primary pilot platform;
  macOS and the Android tablet are also pilot-promised. None is
  production-proven at scale yet, and signing/notarization is still a
  pilot-entry gate to meet: no signed Windows/macOS installer and no
  signed Android APK (sideload or closed track, not Play Store) has been
  published. Linux is developer/operator only, with no pilot or
  merchant-support promise; iOS/iPad is out for beta, and the `kasir` CLI
  is internal-only. v0.0.43 publishes only the unsigned macOS arm64 DMG
  (+checksum); Windows, Android and Linux builds are not attached and
  there is no auto-update in that build.
  Unsigned desktop and Android debug test builds may appear on the
  rolling `dev-builds` prerelease; they are not pilot builds.
- **Ledger posting is mapping-gated, seeded on for new installs; accounting still partial:**
  revenue, COGS, gross profit, shift cash tracking, purchase history,
  and receivables/payables exist, and Phase 8's core foundation is in
  (tenant-scoped chart of accounts, atomic balanced journal posting
  with idempotent source keys, reversals, trial balance, signed
  account balances and statements, account hierarchy, income statement,
  balance sheet and cash flow queries,
  SQLite + Postgres-mirrored schema). First-run provisioning seeds the
  mappings active, so a newly provisioned store posts from its first
  transaction; existing installs are not backfilled and post only once
  the relevant mappings are activated in Settings → General Ledger
  (revenue for sales, expense+cash for cash payouts,
  receivable/payable control for settlements, COGS+inventory as a pair
  and tax for the sale split); refunds and voids do not
  post automatically yet, the income statement and balance sheet have a
  screen but cash flow does not, and there is no ledger HTTP API surface.
- **Payments in progress:** QRIS (static and dynamic) works today, free on
  every plan including Free. In-store Midtrans e-wallet/cards (Plus+) and
  Stripe cards (Pro+) are not live yet — webhook hardening has landed,
  tender and tier enforcement have not. Paddle global checkout is
  disabled and fails safe until it is enabled.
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

<p align="center">
  <img src="./assets/comparison.svg" width="920" alt="kasir.mu compared with other POS systems: offline checkout, no QRIS fee, existing hardware, flat pricing, data on your device">
</p>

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
</p>
<br>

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
  *Bahasa Indonesia: [README-bahasa.md](./README-bahasa.md) ·
[kasir.mu/id](https://kasir.mu/id) — aplikasi kasir offline untuk toko,
kafe, dan restoran.*
</p>

<p align="center">
  [**Download**](https://kasir.mu/en/download) · [Pricing](https://kasir.mu/en/pricing) · [Documentation](https://kasir.mu/en/docs) · [Engineering README](./README-technical.md)
</p>

<p align="center">
[![Dev CI](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml/badge.svg?branch=main)](https://github.com/kardelitaitu/kasirmu/actions/workflows/dev-ci.yml)
[![Lines of code](https://img.shields.io/endpoint?url=https%3A%2F%2Fraw.githubusercontent.com%2Fkardelitaitu%2Fkasirmu%2Fmain%2Fstats.json&style=flat&labelColor=24292F)](./stats.json)
[![Release](https://img.shields.io/github/v/release/kardelitaitu/kasirmu?style=flat&labelColor=24292F&color=147EFB)](https://github.com/kardelitaitu/kasirmu/releases/latest)
[![Built with Rust and Tauri v2](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri%20v2-147EFB?style=flat&labelColor=24292F)](./README-technical.md)
[![License: proprietary](https://img.shields.io/badge/license-proprietary-147EFB?style=flat&labelColor=24292F)](./LICENSE)
</p>
<br>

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
| **Windows 10/11** | Production-ready engine; **no Windows installer is attached to v0.0.43** |
| **macOS** | Pilot (Apple Silicon) — v0.0.43 DMG published **unsigned and not notarized**; Gatekeeper will warn on first launch |
| **Android tablet** | Pilot — signed APK via sideload/closed track only, still in testing; **not attached to the v0.0.43 release** |
| **Linux** | Developer/operator build only; **no Linux package in v0.0.43**, no merchant-support promise |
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
  <img src="./assets/how-it-works.png" width="920" alt="A POS transaction online and offline: same checkout, same SQLite ledger, same receipt; sync happens now when online, or queues in the outbox until the connection returns">
</p>

## Engineering

<p align="center">
  <img src="./assets/engineering-stack.png" width="920" alt="Engineering stack: Tauri v2 shell, React + TypeScript, Rust core, SQLite on device, PostgreSQL sync — guarded by 13,000+ tests, coverage floors, and CI gates">
</p>

Native Rust core and Tauri v2 shell, React/TypeScript frontend, SQLite on
each terminal, PostgreSQL as the cloud sync receiver, and a Go licensing
server. The engineering detail — architecture, commands, verified figures —
lives in [`README-technical.md`](./README-technical.md) and
[`docs/architecture/`](./docs/architecture/).

- **13,000+ Rust test functions** and **900+ frontend test files**, with
  per-crate coverage floors enforced in CI
  ([`scripts/coverage-floors.json`](./scripts/coverage-floors.json);
  per-crate floors and measurement protocol in that file).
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
  for beta, and the `kasir` CLI is internal-only. v0.0.43 publishes only
  the unsigned macOS arm64 DMG (+checksum); Windows, Android and Linux
  builds are not attached and there is no auto-update in this build.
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
</p>
<br>

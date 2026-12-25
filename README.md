<!-- Audit stamp: 2026-12-22 · docs-auditor · status: ACCURATE AFTER REPAIR · Numbers re-derived 2026-12-22 against the tracked tree at branch `0.0.43`; every stamp below kept verbatim. · `stats.json` was regenerated after fixing Windows-only path handling in `scripts/dev/stats.ps1` (POSIX path separators and exclusions, invariant-culture number formatting): `totalLines` **1,584,769**, `totalFiles` **5,062** (per-language rows sum exactly to both totals), `git ls-files | wc -l` → **5,727** tracked files. · Test figures re-measured with the page's own commands: **11,960** `#[test]`/`#[tokio::test]` (10,048 + 1,912), **845** frontend test files (0 `.spec.*` under `ui/src`; 105 Playwright specs under `ui/e2e/`), and **607,124** test lines (320,352 + 252,773 + 14,480 + 19,519) = **57.1%** of tracked `.rs`/`.ts`/`.tsx` lines. Every placement (badges, §At-a-glance, §2 item 4, §4 ASCII art, §4 table, §8, §9) now agrees. · The pre-commit gate count is **nine** (the ninth, added 2026-12-14, runs `cargo check --all-targets` over crates a commit stages). · VERIFIED AND LEFT ALONE: coverage figures, roadmap, pricing and platform-status claims, which were not part of this stats refresh. -->

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (3 findings) · Numbers re-derived 2026-12-08 against the tracked tree at branch `0.0.42`; every stamp below kept verbatim. · MAJOR 1 (P1-1, §2 item 8): the Lua bullet claimed merchant rules are "hot-reloaded at runtime, eliminating the traditional 3–6 month wait for vendor app-store binary updates". Traced to the code: `apps/desktop-tauri/src/state.rs:125-132` says the watcher "no longer reloads anything: it only sets `plugin_change_refused`" and "The change is NEVER applied to the live manager"; `docs/guides/developer/plugin-guide.md:279` step 6 is "Restart kasir.mu to load the plugin". Rewritten to loaded-at-startup with the refusal stated, and the `plugins/` directory named. · MAJOR 2 (P2-9, §Engineering-overview row, §2 item 4, §4 ASCII art, §9): test counts were mutually inconsistent with the other root docs. Re-measured with the commands the page already prints: `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l` → **11,654** (9,827 `#[test]` + 1,827 `#[tokio::test]`), and `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l` → **828** frontend test files; the Playwright count under `ui/e2e/` is **105**, not 104. Every placement now reads the same numbers and each keeps its command. · MAJOR 3 (P1-4, §7 4-step setup): step 4 ran `cd apps/desktop-tauri && cargo tauri dev` with no caveat, and that command fails at its own pre-dev step — `apps/desktop-tauri/tauri.conf.json:7` sets `beforeDevCommand: "npm run dev --prefix ../ui"`, resolving to a directory that does not exist (one level up, not two), while `frontendDist` is `../../ui/dist` at :10. Gained the same warning/workaround block `ARCHITECTURE.md` § Build & Run and `README-technical.md` § Quick Start now carry, pointing at `docs/guides/developer/QUICKSTART.md:108-144` for the ENOENT proof. · VERIFIED AND LEFT ALONE: `Cargo.toml:37` `version = "0.0.42"` and the §6 table's phases 1–7 Completed / 8–20 Expected both still hold (Phase 7 — Zero-Compute Cloud & Edge Reliability, `docs/guides/product/ROADMAP.md`); §7's "CI pins 24, `.github/workflows/dev-ci.yml:224`" still lands on `node-version: '24'` (re-derived; four occurrences, 224/708/815/1869); coverage 73.9 / 99.4 / 83.8 still match `scripts/coverage-floors.json`; the Tests badge's "11,200+ rust / 800+ ui" is satisfied by 11,654 / 828. · NOT re-measured (not machine-derivable here): `stats.json` rows, the 1-core benchmark, the 20-phase dates, prices. -->

# kasir.mu — the POS that keeps selling when the internet doesn't

<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (6 major, 2 minor) · Numbers re-derived 2026-10-19 against the tracked tree at branch 0.0.41; every stamp below kept verbatim. · MAJOR: (1) §4's per-language table, the Engineering-overview size row, the Code Size badge and §4's intro all quoted a superseded `stats.json` snapshot (1,505,939 / 6,781). Re-read the committed `stats.json` (`totalLines` 1,584,760, `totalFiles` 7,268, last written by `4a5713cf5`) and rewrote every row from it; the 13 rows now sum EXACTLY to 7,268 / 1,584,760. `scripts/dev/stats.ps1` was re-run to confirm the shape and then `git checkout -- stats.json`, restoring the byte-identical committed blob, so no generated file is left modified. The old "1,516,791 lines / 5,133 tracked files" aside was a working-tree reading of a dirty shared checkout: `git ls-files | wc -l` is 5,422, so the aside now states only that. (2) Rust test attributes 11,283 -> 11,263 and bare `#[test]` 9,532 -> 9,535 (`git grep -hE '#[(test|tokio::test)]' -- '*.rs' | wc -l`). (3) Frontend test files 819 -> 821 (`git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l`; zero `.spec.*`, the 104 Playwright specs live under `ui/e2e/`). (4) Test-code volume 545,209 -> 549,832 lines (285,329 + 241,430 + 14,243 + 19,216; all four commands run). (5) The "36.2% of the codebase" gloss: 549,832 is 34.7% of `stats.json`'s hand-written subset and 35.2% of all tracked lines, and 41.5% of the code that is NOT markdown/css/html — the page called a ~35% share 36%, so both placements now name 41.5% with its exact denominator. (6) §4's ASCII art said "1.51M+ lines" and §8 said "1.34M+", contradicting §4's own table; both now follow the table (1.58M+). · MINOR: §2's Test-code-volume line was SPLICED — it ended mid-command at `grep -E '^ui/src/.*\.test\.(ts|tsx)` and jumped straight to item 5, cutting off the first of its "four commands"; the truncation is removed and all four are restored. The same line's "re-derived 2026-10-15" attribution and §8's "dated estimate, not re-derived by any script" gloss now cite the 2026-10-19 measurement. · VERIFIED AND LEFT ALONE: every path the page cites resolves (17 checked, incl. `README-technical.md`, `docs/architecture/`, `crates/kasirmu-hal/src/drivers/mock.rs`, `ui/src/features/kds/`, `apps/mobile-tauri`); the Tests badge's "11,200+ rust" is satisfied by 11,263 (its "/ 740+ ui" was raised to "800+" to match the 821 the table now states); coverage 73.9% / 99.4% / 83.8% still match `scripts/coverage-floors.json` `_measured`; §6's phases 1-7 Completed / 8-20 Expected and the "phases 1-7 of the 20-phase roadmap" claim hold; §2's "Eight automated pre-commit gates" matches exactly the eight `# ──` headings of `.githooks/pre-commit` (27, 100, 143, 159, 177, 197, 240, 267); "CI pins 24, `dev-ci.yml:224`" still lands on `node-version: '24'`; Go 106 files matches `find apps/license-server -name '*.go' | wc -l`. · NOT re-measured (not machine-derivable): the tier table, the 1-core benchmark figures, the 20-phase dates, the prices. Ambiguous, unchanged: "14 modular business domains" (16 entries under `modules/`, 17 crates under `crates/`, no registry defines "domain"). | Stamps superseded by this one follow: Audit stamp 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 major, 1 minor) · Supersedes the 2026-10-08 stamp, kept verbatim below. Repaired this pass, all against the live tree rather than a prior stamp: (1) test counts, which move with every slice — **11,078** `#[test]`/`#[tokio::test]` attributes → **11,248** and **654** front-end test files → **749** (`git ls-files '*.rs'` regex count over all tracked `.rs`; `Get-ChildItem -Recurse ui/src -Filter *.test.*`), corrected in the Tests badge, both §Engineering-overview rows, §2 item 4, §4 and §9; (2) the code-size figures, which the page quotes from `stats.json` but presents as current — `stats.json` is a 2026-10-02 snapshot (`git ls-files` → 4,845 files / 1,341,980 lines today) and is not auto-regenerated, so both placements now say so and the ASCII art's "1.33M+" → "1.34M+"; (3) the "10,000+ bilingual localization entries" gloss on the `.ftl` row, which no script derives and which the 54-file corpus does not support — replaced with what the corpus is (bilingual en/id bundles). The ">508,000 lines of test code" figure is left as written and flagged as a dated estimate in both places it appears, since nothing in the tree computes it. Verified and left alone: every one of the 13 in-page links resolves; the §4 per-language table still sums exactly to 5,730 files / 1,250,487 lines; the tier table and the "2 months free" yearly figures match `docs/guides/user/subscription-tiers.md`; §6's phase statuses match `docs/guides/product/ROADMAP.md` (phases 1–7 completed, 8–20 Expected); the "phases 1–7 of the 20-phase roadmap" claim is correct. · Repaired against branch `0.0.41` at `ea89612c3`. -->

<!-- Superseded audit stamp (2026-10-08, body kept verbatim). Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (4 findings) · First audit stamp this page has carried. Repaired against `stats.json` (the page's OWN cited source, which it contradicted): code size 1,334,821 lines / 5,954 files -> **1,250,487 / 5,730** (badge, §Engineering overview, §4 intro, §4 table and ASCII art), and the whole §4 per-language table regenerated so its rows sum EXACTLY to the stats totals (verified: 5,730 files / 1,250,487 lines). Test counts 9,026 / 623 -> **9,378 `#[test]`** (11,078 with `#[tokio::test]`) / **654** front-end test files, re-measured with `grep`. The "all 6 roadmap phases delivered" claim -> "phases 1–7 of the 20-phase roadmap delivered", matching `docs/guides/product/ROADMAP.md`. The ">508,000 lines of test code" figure is NOT re-derived here: no script computes it and `stats.json` carries no test-only breakdown, so it is left as written and flagged rather than replaced with a guess. · Repaired against branch `0.0.41` at `134aaed1b`. -->

[![Code Size](https://img.shields.io/badge/code%20size-1%2C584.8k%20lines-blue?style=flat-square)](./stats.json)
[![Server Cost](https://img.shields.io/badge/server%20cost-%3C1%25%20of%20revenue-success?style=flat-square)](#side-a-slashing-server-costs-to-under-1-of-gross-revenue-for-the-business)
[![Rust Coverage](https://img.shields.io/badge/rust%20coverage-73.9%25-brightgreen?style=flat-square)](./scripts/coverage-floors.json)
[![Tests](https://img.shields.io/badge/tests-11%2C200%2B%20rust%20%7C%20800%2B%20ui-orange?style=flat-square)](./README-technical.md)
[![Built with AI](https://img.shields.io/badge/development-solo%20dev%20%7C%2095%25%20AI%20written-purple?style=flat-square)](#4-engineering-scale--the-ai-native-development-model)

> **Point-of-sale software that runs on the hardware you already own and needs no connection
> to take money. Free forever for one store. Paid plans start at $4.99/month — one flat price,
> never a cut of your sales.**
>
> **How to read this page.** This is the product and technical overview: what kasir.mu does for a merchant,
> how the architecture and economics work, and what is deliberately not built yet. The engineering README is
> [`README-technical.md`](./README-technical.md) — architecture, commands, and verified
> figures. *(Renamed from `README-3.md` on 2026-10-02: that name was a merge-conflict suffix and
> **nothing in the repository linked to it** — it is the only home of the Technology Stack table and
> the repo-root Repository Structure tree, and it was unreachable. Its content is current and
> actively maintained; only the name was wrong.)*
> Pricing and quotas below are quoted exactly as
> [`docs/guides/user/subscription-tiers.md`](./docs/guides/user/subscription-tiers.md)
> writes them, and that file is the authority when the two ever disagree.

---

## At a glance

### Product & commercial overview

| Dimension | Specification |
|---|---|
| **What it is** | Offline-first point-of-sale for retail, cafés, restaurants, and multi-location chains |
| **Server infrastructure cost** | **Under 1% of gross revenue** (vs. 10%–30% for conventional cloud POS / inventory SaaS) |
| **Supported platforms** | Pilot: **Windows 10/11 (production-ready)**, **macOS** (signed+notarized) and **Android tablet** (signed APK, sideload/closed track) — ADR-79 D-PLATFORM. Linux is built/published for developers/operators, not pilot-promised; iOS/iPad out for beta |
| **Merchant hardware CapEx** | **$0** — Bring Your Own Device (BYOD); runs on existing Windows PCs, Macs and Android tablets |
| **Monetization model** | Flat-rate SaaS (Free forever, $4.99 Plus, $9.99 Pro, $39.99 Premium); capacity-gated, zero feature hostage-taking |
| **Sales commission** | **0%** — we never charge a transaction fee or a cut of merchant turnover |
| **Payment integrations** | Static and dynamic QRIS on every plan (including Free); Midtrans e-wallet/cards from Plus (WIP, not yet enforced); Stripe cards from Pro (WIP) |
| **Network requirement** | **100% offline-capable.** Every transaction, inventory movement, shift, and receipt runs locally |
| **Core target market** | 64M+ MSMEs across Indonesia and Southeast Asia facing unreliable network infrastructure |

### Engineering & operational overview

| Dimension | Specification | Reference |
|---|---|---|
| **Codebase size** | **1,584,769 lines of code** across **5,062 files** (`stats.json`, the generator's own output; re-run [`scripts/dev/stats.ps1`](./scripts/dev/stats.ps1) whenever the figure matters — `git ls-files | wc -l` → 5,986 tracked files (re-derived 2026-12-25)) | [`stats.json`](./stats.json) |
| **Core technology stack** | Native Rust backend + Tauri v2 native shell + React 18 / TypeScript frontend | [`README-technical.md`](./README-technical.md) |
| **Local database** | SQLite (rusqlite WAL mode) on each terminal; zero server round-trips during checkout | [`docs/architecture/`](./docs/architecture/) |
| **Cloud database** | PostgreSQL sync receiver with asynchronous outbox delta replication | [`crates/kasirmu-core/`](./crates/kasirmu-core/) |
| **Test coverage** | **73.9% Rust workspace line coverage (measured 2026-09-27; per-crate floors/targets in `scripts/coverage-floors.json`)** (99.4% in `foundation`, 83.8% in `kasirmu-core`) | [`scripts/coverage-floors.json`](./scripts/coverage-floors.json) |
| **Automated test suite** | **12,762 Rust `#[test]`/`#[tokio::test]` attributes** and **910 frontend test files** | [`README-technical.md`](./README-technical.md) |
| **Test code volume** | **607,124 lines of test code** across Rust `*_tests.rs` / `tests/`, `ui/src/**/*.test.ts(x)`, `ui/e2e/` specs and `website/src/**/*.test.ts(x)` — **57.1%** of tracked `.rs`/`.ts(x)` lines (re-derived 2026-12-22; the commands are in §2) | [`README-technical.md`](./README-technical.md) |
| **Development model** | **Solo developer — 95% of code authored and verified with AI** | [Section 4 below](#4-engineering-scale--the-ai-native-development-model) |
| **Current release** | **v0.0.43** (phases 1–7 of the 20-phase roadmap delivered) | [Status below](#6-20-phase-strategic-platform-roadmap) |

---

## 1. The two-sided cost revolution

The core breakthrough of kasir.mu is an architectural inversion: **the terminal is the system, and the cloud is just an outbox**. This slashes costs on both sides of the retail counter:

```mermaid
flowchart TD
    subgraph M["FOR THE CUSTOMER (MERCHANT)"]
        direction TB
        M1["Zero hardware CapEx ($500-$1,200 saved)"]
        M2["Runs on existing Windows PCs (Android APK in dev)"]
        M3["Lean 30-50 MB RAM footprint"]
        M4["Standard $15-$30 generic ESC/POS printers"]
    end

    subgraph ARCH["kasir.mu ARCHITECTURE\nNative Rust + SQLite on device"]
        direction TB
        A1["100% of queries & calculations execute locally"]
        A2["Cloud receives only compressed delta sync batches"]
    end

    subgraph B["FOR THE BUSINESS (OPERATOR / INVESTOR)"]
        direction TB
        B1["Cloud server cost < 1% of gross revenue"]
        B2["vs. 10%-30% for conventional cloud POS"]
        B3["Zero compute/DB cost per barcode scan or cart edit"]
        B4["$0 & $4.99 plans are immediately profitable"]
    end

    ARCH --> M
    ARCH --> B

    style ARCH fill:#eff6ff,stroke:#147EFB,stroke-width:2px,color:#1f2328
    style M fill:#f0fdf4,stroke:#22c55e,color:#1f2328
    style B fill:#fff7ed,stroke:#fb923c,color:#1f2328
```

### Side A: Slashing server costs to under 1% of gross revenue (for the business)

In conventional cloud POS and inventory SaaS, **server infrastructure consumes 10% to 30% of gross revenue** (and 25%–40% of tech COGS, per Southeast Asian SaaS benchmarks):
- Every single barcode scan, product search, cart update, discount calculation, and receipt render makes an API call to central cloud servers.
- A single busy store doing 500 sales/day generates 15,000+ cloud requests daily.
- A fleet of 10,000 active stores generates **over 150,000,000 cloud database queries every day**, demanding expensive auto-scaling clusters, managed PostgreSQL instances, caching layers, and round-the-clock DevOps monitoring.
- These ballooning infrastructure costs force legacy SaaS vendors to charge high monthly subscriptions ($50–$150/mo) or take a 1%–3% cut of merchant sales just to stay solvent.

**kasir.mu inverts the entire cost structure:**
- **Zero server queries during sales:** 100% of catalog indexing, pricing rules, tax logic, inventory adjustments, and receipt formatting run on the local SQLite engine on the merchant's hardware in <1ms.
- **Asynchronous delta sync:** The cloud server performs **zero** transaction math. It only accepts small, batched, compressed delta sync packets when transactions settle.
- **The result:** **Server costs are under 1% of gross revenue** (measured at **~0.26%** in simulated 1-core production load).
- **Effortless scale from 10k to 1M stores:** Edge computation offloads 99% of transaction processing to local devices; 10k endpoints run on a single $26/mo VPS, scaling linearly to 100k+ and 1M stores via tenant-sharded PostgreSQL without architectural rewrites.

#### 1-Core Server Benchmark Simulation (1 vCPU, 2 GB RAM)

Empirical load analysis on our native Rust/Axum cloud server (`apps/cloud-server`) demonstrates extraordinary concurrency efficiency:

| Benchmark Metric | Measured / Simulated Value | Operational Context |
|---|---|---|
| **CPU time per sync request** | **~1.50 ms** | Native Axum + Tokio async runtime with connection pooling |
| **Sustained throughput** | **533 sync requests / sec** | At 80% CPU target utilization (20% burst headroom) |
| **Terminal sync frequency** | 1 request every 60–90 seconds | Sales compute 100% locally; cloud receives only delta events |
| **Steady-state active terminals** | **~48,000 active terminals** | Handled continuously on a single 1-core instance |
| **Safe peak burst capacity** | **~9,600 concurrent terminals** | Accommodates a 5× rush-hour lunch/dinner surge |
| **Merchant stores supported** | **~6,400 active stores** | Based on 1.5 terminals per merchant location |
| **Monthly cloud hosting cost** | **~$26 / month** | 1 vCPU VPS ($6) + managed PostgreSQL ($15) + backups ($5) |
| **Monthly revenue (1,000 stores)** | **$9,990 / month** | Blended ARPU across Plus ($4.99) and Pro ($9.99) tiers |
| **Server cost % of revenue** | **0.26% (< 1%!)** | **97%+ lower infrastructure burn** vs. conventional cloud POS |

*For deep Indonesian POS market share, tech stack analysis, and financial benchmarks, see [`docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md`](./docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md).*

### Side B: Minimizing hardware requirements (for the customer)

Most POS vendors generate margin by locking merchants into expensive, proprietary hardware. kasir.mu requires **zero new hardware purchase**:

| Hardware Factor | Legacy Cloud POS | kasir.mu | Merchant Impact |
|---|---|---|---|
| **Terminal hardware** | Proprietary terminal ($500–$1,200) or iPad | **Bring Your Own Device (BYOD):** Existing Windows 10/11 laptop or PC (*production-ready; Android APK in active dev*) | **Save $500 – $1,200 upfront** |
| **System memory (RAM)** | 500 MB – 1.2 GB (Electron/Java bloat) | **30 MB – 50 MB** (Native compiled Rust + OS webview) | Runs smoothly on low-end Intel Celeron or 2GB RAM |
| **Installer package** | 150 MB – 400 MB download | **< 15 MB standalone package** | Installs in seconds over spotty mobile tethering |
| **Receipt printers** | Proprietary locked printers ($250+) | **Standard ESC/POS:** Generic $15–$30 USB/Bluetooth printers | **Save $200+ per register** |
| **Barcode scanners** | Vendor-locked wireless scanners ($150) | **Standard HID:** Generic $10 USB or Bluetooth scanners | **Save $100+ per register** |

### Competitive comparison matrix: kasir.mu vs. market alternatives

| Feature / Metric | Conventional Cloud POS (Moka, Majoo) | Legacy Enterprise POS (Toast, NCR) | kasir.mu |
|---|---|---|---|
| **Offline Architecture** | Degraded mode (cached read-only fallback) | Cloud-dependent or complex local server | **100% full offline read/write on every terminal** |
| **Hardware Requirement** | Proprietary smart POS lease ($300–$600) | Expensive locked registers ($1,000+) | **Bring Your Own Device ($0): Windows PC (*Android in dev*)** |
| **Platform Take-Rate** | 0.2% – 0.7% on top of payment acquirer | 1.0% – 2.5% platform commission | **0% platform fee** (merchant keeps 100%) |
| **Server Cost / Revenue** | 4% – 8% ARR (up to 12% in peak rush hours) | 10% – 20% of revenue | **Under 1% of gross revenue (~0.26% simulated)** |
| **Active Memory Footprint**| 500 MB – 1 GB (Electron / Java) | 1 GB – 2 GB | **30 MB – 50 MB (Native Rust + Tauri v2)** |
| **Installer Size** | 150 MB – 400 MB | Multi-gigabyte installations | **< 15 MB standalone package** |
| **KDS & Multi-Terminal** | Expensive add-on or locked behind Enterprise | High per-screen monthly fee | **Included in standard tiers (Pro/Premium)** |

---

## 2. "How good is it?": Engineered for absolute speed & reliability

A point-of-sale system sits directly between a merchant and their revenue. It cannot freeze, lose transactions, or miscalculate money:

1. **Sub-millisecond local speed:** Scans, cart updates, and receipt printing complete in **< 1ms** directly on-device. There are no loading spinners, no network wait states, and zero checkout delays.
2. **Guaranteed monetary correctness:**
   - Currency values are strictly represented in 64-bit integer minor units (`Money` struct via `i64`).
   - Floating-point numbers (`f32`/`f64`) are strictly forbidden for currency across the codebase, eliminating IEEE-754 rounding errors entirely.
3. **Transactional ACID guarantees:** Every inventory movement, refund, and shift closure executes within an explicit `rusqlite` database transaction. Write-ahead logging (WAL) prevents corruption even if power is cut mid-transaction.
4. **Tested like mission-critical software:**
   - **73.9% Rust workspace line coverage (measured 2026-09-27; per-crate floors/targets in `scripts/coverage-floors.json`)** (reaching **99.4%** in `foundation` and **83.8%** in `kasirmu-core`).
   - **12,762 Rust unit and integration test functions** (`#[test]` / `#[tokio::test]`) across the tracked tree — **10,706** `#[test]` plus **2,056** `#[tokio::test]` (re-measured 2026-12-25 with `git grep -hE '#\[(test|tokio::test)\]' -- '*.rs' | wc -l`, which reads the tracked tree only).
   - **910 frontend test files** in Vitest (`.test.*` under `ui/src`, of which 0 are `.spec.*`; re-measured 2026-12-25 with `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | wc -l`). The 105 Playwright specs live under `ui/e2e/` and are not in that count.
   - **607,124 lines of test code — 57.1%** of every tracked `.rs` / `.ts` / `.tsx` line; the rest of the codebase is not test code. Re-derived 2026-12-22 (four commands, summed): `git ls-files '*.rs' | grep -E '(_tests\.rs$|/tests/)' | xargs cat | wc -l` → 320,352 · `git ls-files 'ui/src/**' | grep -E '\.test\.(ts|tsx)$' | xargs cat | wc -l` → 252,773 · `git ls-files 'ui/e2e/**' | grep -E '\.spec\.' | xargs cat | wc -l` → 14,480 · `git ls-files 'website/src/**' | grep -E '\.test\.(ts|tsx)$' | xargs cat | wc -l` → 19,519.
5. **Universal Hardware Abstraction Layer (HAL):** Vendor-independent driver traits for printers, scanners, cash drawers, scales, customer displays, and payment terminals—backed by mock implementations that allow 100% CI testing without physical hardware.
6. **Deterministic offline conflict resolution:**
   - **Append-only financial ledgers:** Sales, refunds, and shifts are immutable transactional events minted with client-side UUID idempotency keys. They never overwrite or collide with other terminals.
   - **Relative delta stock adjustments:** Offline inventory decrements record signed delta operations (`delta: -1`) rather than absolute state (`set stock = 5`). When multiple offline terminals sell the same SKU, their deltas sum with mathematical determinism upon reconnection.
   - **Non-blocking checkout:** In the rare case of stock overselling across isolated offline registers, the customer transaction is completed immediately at the counter, emitting an asynchronous reconciliation event for managers rather than blocking sales.
7. **Enterprise security & offline data protection:**
   - **Encrypted data packages (`.kasirpkg`):** exported data packages are protected with `Argon2id` key derivation, `AES-256-GCM` authenticated encryption, and `zstd` compression. A package carries the six export arms — catalogue, sales history, customers, staff and settings — and **not** stock levels, inventory movements, purchases/payables, shifts or refunds (`kasir export --help` lists the arms), so restoring one starts the inventory at zero. For a full, restorable database snapshot use `kasir backup`.
   - **PAN masking & zero plaintext cards:** Strict PCI-DSS alignment ensures customer payment card numbers are masked at the edge and never stored plaintext on terminal disks.
   - **Platform keychains:** API tokens and cryptographic keys are anchored directly into OS secure enclaves (Windows Credential Manager / Android KeyStore).
8. **Embedded Lua rule engine (`mlua`):**
   - Sandboxed dynamic pricing, happy hours, tiered volume discounts, and local tax rules are **loaded at startup**, not hot-reloaded: they come from the `plugins/` directory (app-data-dir relative), and an on-disk change to a `.lua` file is **refused (and logged) until restart** — it is never applied to the live plugin manager.

---

## 3. The macro market opportunity

### The emerging market reality: 64 million underserved merchants

In Indonesia alone:
- **More than 64 million MSMEs** contribute **over 61% of national GDP** and employ 97% of the domestic workforce.
- The vast majority operate on tight margins that cannot absorb per-transaction SaaS commissions.
- They run on commodity, budget hardware (existing Windows counter laptops, budget Android tablets) and experience daily connection dips.
- The entire Southeast Asian region (over 70 million MSMEs) faces the same structural reality.

kasir.mu addresses this structural gap by inverting the typical SaaS architecture: **the terminal is the system**. The cloud is an optional convenience layered on top, never an active gatekeeper in the path of a sale.

---

## 4. Engineering scale & the AI-native development model

kasir.mu represents an industry benchmark in **agentic software engineering and capital efficiency**:
The entire platform was architected, engineered, and maintained by a **solo developer, with 95% of code authored and verified by AI**.

```
   ┌────────────────────────────────────────────────────────┐
   │             Human Systems Architect                    │
   │  • Architecture design & module boundaries             │
   │  • Financial & transactional correctness invariants    │
   │  • Rigorous CI gates & test coverage floors            │
   └───────────────────────────┬────────────────────────────┘
                               │ Orchestrates & verifies
                               ▼
   ┌────────────────────────────────────────────────────────┐
   │         Autonomous AI Engineering Agents               │
   │  • 1.58M+ lines of verified code                       │
   │  • 12,762 automated Rust tests                        │
   │  • Cross-platform desktop (Windows/Linux) & tablet     │
   │  • 14 modular business domains & HAL hardware drivers  │
   └────────────────────────────────────────────────────────┘
```

### Solving the AI code quality challenge

The primary failure mode of AI-generated code is accumulating untested technical debt. kasir.mu solved this by using AI primarily for **exhaustive verification and rigorous test generation**:
- Over **607,000 lines of code** in the repository consist of test suites, mock drivers, and verification suites (57.1% of every tracked `.rs`/`.ts`/`.tsx` line, re-derived 2026-12-22 with the four commands in §2; no script in the tree computes it).
- **Invariants enforced at the type system and database layer:**
  - `Money` is strictly modeled as an `i64` minor unit integer (zero floating-point currency representation).
  - All database writes are wrapped in explicit `rusqlite` transactions.
  - Nine automated pre-commit gates enforce line endings, bundle parity, FTL dedupe/orphan checks, migration typing, schema drift guards, the Go gate, a staged-files-only `rustfmt --check`, and a `cargo check --all-targets` over the crates a commit stages (the ninth, added 2026-12-14 — see `.githooks/pre-commit` and `AGENTS.md` §2).

### Codebase metrics breakdown ([`stats.json`](./stats.json))

The repository encompasses **1,584,769 lines of code** across **5,062 source files** — the `stats.json` figures generated by `scripts/dev/stats.ps1` (`totalLines` / `totalFiles`; re-run the script to confirm):

| Language / Domain | Files | Lines | Primary Scope |
|---|---:|---:|---|
| **Rust** | 1,458 | 576,850 | Domain logic, SQLite engine, HAL device drivers, security, cryptography, sync outbox |
| **TypeScript / TSX** | 1,846 | 486,061 | React POS UI, state machines, Kitchen Display (KDS), tablet layouts, API clients |
| **Markdown** | 1,006 | 242,955 | Comprehensive system architecture, ADRs, test strategies, user guides |
| **HTML** | 7 | 5,533 | Prototypes, KDS layouts, web views, documentation templates |
| **CSS** | 162 | 74,644 | Design system, tokenized responsive styling, print receipt layouts |
| **Go** | 108 | 45,634 | Standalone licensing server (`apps/license-server`) |
| **Python** | 116 | 82,203 | Verification gates, migration generators, drift checkers, E2E orchestration |
| **JavaScript / MJS** | 80 | 27,561 | Tooling scripts, build pipelines, prototype engines |
| **Fluent (`.ftl`)** | 54 | 14,464 | Bilingual localization bundles (English and Bahasa Indonesia) |
| **SQL** | 87 | 9,618 | Migration schemas (SQLite primary + generated PostgreSQL replica) |
| **Shell** | 61 | 11,400 | CI/CD automation, build scripts, release tooling |
| **PowerShell** | 26 | 4,816 | Windows setup, gate runners, packaging checks |
| **Astro** | 51 | 3,030 | Marketing website & documentation portal |
| **Total** | **5,062** | **1,584,769** | Complete repository footprint |

---

## 5. Business model & unit economics

### The edge-compute cost advantage

By keeping server costs **under 1% of gross revenue** (compared to 10%–30% in legacy POS architectures), kasir.mu achieves structural unit economics that competitors cannot replicate without completely rewriting their core stack:
- **Zero server costs for checkout:** The merchant's device performs 100% of compute, caching, indexing, and storage.
- **Cloud bills only for delta sync:** The cloud server only processes compressed background sync packets when transactions are uploaded.
- **Sustainable low-tier pricing:** This allows kasir.mu to offer a **perpetual Free plan** and a **$4.99/month entry plan** that are immediately profitable.

### Transparent subscription tiers

Going up a plan buys **capacity**, never basic operational survival. We never hold core business features hostage.

| Plan | IDR / Month | USD / Month | Yearly (2 mo free) USD / IDR | What it includes |
|---|---:|---:|---:|---|
| **Free** | Rp 0 | $0 | — | 1 store, 1 register, 3 months history (up to 200 products, 1 staff). Static + dynamic QRIS. Full offline. Forever. |
| **Plus** | Rp 49.000 | $4.99 | $49.90 / Rp 490.000 | 1 store, 2 registers, 1 year history, cloud sync, daily sales dashboard, Midtrans e-wallet/cards (WIP). |
| **Pro** ⭐ | Rp 99.000 | $9.99 | $99.90 / Rp 990.000 | 2 stores, 5 registers/store, 2 KDS screens, 5 years history, analytics, Stripe card payments. |
| **Premium** | Rp 399.000 | $39.99 | $399.90 / Rp 3.990.000 | 5 stores, unlimited registers, **warehouses unlock here**, unlimited history, customer loyalty, custom Lua scripting. |
| **Enterprise** | Bespoke | Bespoke | Custom | Unlimited scale, **white-label branding**, custom hardware drivers, dedicated SLA, on-premise cloud deployments. |

```mermaid
flowchart TD
    F["<b>1. FREE FOREVER — $0 / mo (Rp 0)</b><br/>• 1 Store · 1 Register · 3 Months History · Up to 200 Products<br/>• 100% Full Offline Operation · Static + Dynamic QRIS · 0% Commission"]
    
    PL["<b>2. PLUS — $4.99 / mo (Rp 49.000)</b><br/>• 1 Store · 2 Registers · 1 Year History · Up to 500 Products<br/>• Automated Cloud Outbox Sync · Daily Sales Dashboard"]
    
    PR["<b>3. PRO (Most Popular) — $9.99 / mo (Rp 99.000)</b><br/>• 2 Stores · 5 Registers / Store · 2 KDS Screens · 5 Years History<br/>• Kitchen Display System (KDS) · Stripe Card Processing · Sales Analytics"]
    
    PM["<b>4. PREMIUM — $39.99 / mo (Rp 399.000)</b><br/>• 5 Stores · Unlimited Registers · Warehouses Unlock Here<br/>• Unlimited History · Customer Loyalty Points · Lua Promotion Rules"]
    
    ET["<b>5. ENTERPRISE — Bespoke Contract</b><br/>• Unlimited Stores, Terminals and Regional Warehouses<br/>• White-label Branding · Custom HAL Hardware Drivers<br/>• Dedicated SLA · Private Cloud Deployments"]

    F -->|Store needs cloud sync and 2nd register| PL
    PL -->|Store needs multi-terminal and KDS| PR
    PR -->|Chain expands to multi-location and loyalty| PM
    PM -->|Franchise demands white-label, custom drivers and SLA| ET

    style F fill:#f6f8fa,stroke:#94a3b8,color:#1f2328
    style PL fill:#eff6ff,stroke:#93c5fd,color:#1f2328
    style PR fill:#dbeafe,stroke:#147EFB,stroke-width:2px,color:#1f2328
    style PM fill:#f5f3ff,stroke:#a78bfa,color:#1f2328
    style ET fill:#fff7ed,stroke:#fb923c,color:#1f2328
```

---

## 6. 20-Phase strategic platform roadmap

The kasir.mu platform is architected around a structured 20-phase master roadmap, bridging delivered milestones with long-term technological and market expansion:

| Phase | Milestone | Strategic Deliverables | Status |
|:---:|---|---|:---:|
| **1** | **Foundation & MVP Core** | Core barcode scan $\to$ cart $\to$ pay $\to$ receipt pipeline, Money struct, SQLite schema, setup wizard, HAL drivers | **Completed on 15-05-2025** |
| **2** | **Security & Platform Hardening** | `Argon2id` + `AES-256-GCM` `.kasirpkg` snapshots, PCI-DSS PAN masking, platform keychains, NSIS/APK packages | **Completed on 12-08-2025** |
| **3** | **Transaction Lifecycle & Staff** | Split tenders, refunds, holds, PIN auth, RBAC, shift management & EOD cash reconciliation, tax engine | **Completed on 15-11-2025** |
| **4** | **Multi-Store Scaling & Cloud Sync** | Asynchronous outbox delta replication (SQLite $\to$ PG), visual topology canvas, Stripe & QRIS payments | **Completed on 10-02-2026** |
| **5** | **Business Intelligence & i18n** | Daily/weekly/monthly EOD sales analytics, COGS & gross profit, PDF email reports, bilingual en/id localization | **Completed on 15-05-2026** |
| **6** | **Restaurant Ecosystem & Theming** | Loyalty tiers, buy-X-get-Y promotions, Kitchen Display System (KDS), table floor plan, kiosk, whitelabel styling | **Completed on 20-08-2026** |
| **7** | **Zero-Compute Cloud & Logging** | Hourly rolling file logs (30d retention), optimized Axum sync engine, 1-core <1% server benchmark ratification | **Completed on 29-09-2026** |
| **8** | **Financial ERP & General Ledger** | Double-entry bookkeeping engine, automated journal entries, chart of accounts, expense & vendor payables tracking | **Expected Q4 2026** |
| **9** | **Indonesian Tax & e-Faktur Engine** | PB1 restaurant tax automated reports, PPN 11%/12% compliance, DJP Online e-Faktur CSV export | **Expected Q1 2027** |
| **10** | **Omnichannel Marketplace Sync** | Real-time bi-directional inventory reservation bridging counter POS with Tokopedia, Shopee, and TikTok Shop | **Expected Q1 2027** |
| **11** | **Contactless QR Table Ordering** | Diners scan table QR $\to$ PWA digital menu $\to$ auto-routes tickets to KDS with dynamic QRIS payments | **Expected Q2 2027** |
| **12** | **Predictive Retail AI & Auto-Supply** | On-device SLM demand forecasting, dynamic reorder points ($ROP$), automated draft purchase orders to suppliers | **Expected Q2 2027** |
| **13** | **WhatsApp Business Commerce Gateway** | Automated digital e-receipts, loyalty points balance, and order updates via official WhatsApp Cloud API | **Expected Q3 2027** |
| **14** | **Staff Commission & Biometrics** | Dynamic sales tier commissions, facial/fingerprint biometric shift clock-in, automated payroll CSV export | **Expected Q3 2027** |
| **15** | **Enterprise Data Warehouse Streaming** | Streaming CDC connectors to BigQuery, Snowflake, and ClickHouse for multi-chain analytics | **Expected Q4 2027** |
| **16** | **Specialized Vertical Plugin SDK** | Plugin marketplace for specialized retail (Pharmacy BPOM batch tracking, Salon booking, Auto repair) | **Expected Q4 2027** |
| **17** | **Offline P2P Mesh Synchronization** | Router-free Wi-Fi Direct & Bluetooth mesh sync between registers during internet & infrastructure blackouts | **Expected Q1 2028** |
| **18** | **Franchise Fleet Orchestrator** | Centralized 10,000-store multi-tenant fleet manager, instant global menu/price rollouts, policy pushes | **Expected Q2 2028** |
| **19** | **Embedded Merchant Micro-Financing** | Cash-flow underwriting scoring, revenue-based working capital financing integration for MSMEs | **Expected Q3 2028** |
| **20** | **Global Emerging Markets Mesh** | Regional Southeast Asia expansion (Philippines, Vietnam, Thailand), multi-currency mesh, local tax engines | **Expected Q4 2028** |

### Transparent gap disclosure (v0.0.43 current state)

We believe in radical transparency:
- **Platform readiness (ADR-79 D-PLATFORM):** **Windows 10/11 is the production-ready build.** macOS (universal, signed+notarized) and the Android tablet APK (signed, sideload/closed track) are **pilot platforms** — promised to the pilot cohort behind their signing gates, not yet production-proven at scale. Linux builds are published for developers/operators with **no pilot or merchant-support promise**. iOS/iPad is out for beta. The `kasir` CLI is internal-only and is not a published download.
- **No full accounting ledger yet (Phase 8):** The system provides revenue, COGS, gross-profit, shift cash tracking, and purchase order history. A full general ledger (chart of accounts, journal entries) is currently scheduled for Phase 8.
- **Scaffolded vertical stubs:** Purchasing history is live, but four domain modules (`purchasing`, `promotions`, `giftcards`, `kitchen`) are currently structured as frontend or core-delegated modules rather than standalone domain services (the KDS screen in `ui/src/features/kds/` is frontend-only today).
- **Deferred features:** Custom cloud report builder and voice checkout remain intentionally deferred.

---

## 7. Quick start for developers

### Prerequisites
- [Rust](https://rustup.rs/) (1.88+ — `rust-version = "1.88"` in `Cargo.toml`)
- [Node.js](https://nodejs.org/) (22+ LTS; local `.nvmrc` and live CI workflows select **26**)
- OS: **Windows 10/11 (primary production platform)**; macOS (pilot platform) or Linux (developer/operator) also build

### 4-step setup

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

> ⚠️ **Step 4 currently fails at its own pre-dev step — known, do not report it.**
> `apps/desktop-tauri/tauri.conf.json` sets `beforeDevCommand` to
> `npm run dev --prefix ../ui`, which from `apps/desktop-tauri` resolves to
> `apps/ui` — a directory that does not exist (`frontendDist` is `../../ui/dist`
> from the same depth, so the config disagrees with itself). Until both configs
> agree with their own `frontendDist`, blank the hook and start Vite yourself:
>
> ```bash
> # terminal 1 — from apps/desktop-tauri
> npm run dev --prefix ../../ui
>
> # terminal 2 — from apps/desktop-tauri
> cargo tauri dev --config '{"build":{"beforeDevCommand":""}}' --no-dev-server-wait
> ```
>
> `--no-dev-server-wait` alone is **not** the answer — it stops the CLI waiting
> for Vite but still runs `beforeDevCommand`. Full evidence, the same defect in
> `apps/mobile-tauri`, and the probe that proves the path:
> [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md).

For full architecture deep-dives, verified commands, and CI gate reproduction, see [`README-technical.md`](./README-technical.md) and [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md).

---

## 8. For investors & commercial partners

- **Structural Margin Advantage:** Other POS/inventory SaaS spend 10%–30% of gross revenue (and 25%–40% of tech COGS) on cloud infrastructure; kasir.mu's codebase runs with **server costs under 1% of gross revenue** (~0.26% simulated at scale).
- **Linear Scale from 10k to 1M Outlets:** Edge computing offloads checkout computation to local devices; 10k stores run on a single $26/mo VPS, scaling linearly to 100k+ and 1M stores via tenant-partitioned database sharding without architectural rewrites.
- **The Distribution Flywheel:** Emerging market merchants don't resist digitization; they resist overhead. By running on existing hardware with zero platform GMV take-rate and an unexpiring Free tier, kasir.mu drives viral bottom-up merchant acquisition.
- **The Defensibility Moat:** A native Rust engine, unified hardware abstraction layer, offline-first data synchronization, and enterprise-grade test verification cannot be replicated by wrapper apps or quick cloud clones.
- **Unprecedented Capital Efficiency:** Built by a solo developer leveraging 95% AI execution, delivering a 1.58M+ LOC enterprise product at a tiny fraction of typical venture capital burn.

For comprehensive technical, financial, and market documentation, see:
- Market Research: [`docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md`](./docs/guides/product/INDONESIA_POS_ECOSYSTEM_RESEARCH.md)
- Commercial Strategy: [`docs/guides/product/BUSINESS_PLAN.md`](./docs/guides/product/BUSINESS_PLAN.md)
- Technical Architecture: [`docs/guides/product/WHITEPAPER.md`](./docs/guides/product/WHITEPAPER.md)
- Systems Design & Incumbent Analysis: [`docs/guides/product/SYSTEM_DESIGN_AND_INCUMBENT_ANALYSIS.md`](./docs/guides/product/SYSTEM_DESIGN_AND_INCUMBENT_ANALYSIS.md)

---

## 9. Next steps & engagement

### For developers & contributors
- **Explore verified architecture:** Inspect the engineering specification in [`README-technical.md`](./README-technical.md).
- **Run locally:** Follow the quickstart instructions above or in [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md).
- **Inspect automated tests:** Run `cargo test --workspace` (12,762 test functions) or Vitest (910 frontend test files).

### For investors & commercial partners
- **Schedule a Demonstration:** Contact **support@kasir.mu** to review live benchmarks, edge synchronization, and the visual node topology canvas.
- **Commercial Licensing & Whitelabel:** Enterprise multi-tenant deployments, bespoke HAL hardware drivers, and dedicated SLA partnerships available under commercial agreement.

---

## 10. License & contact

**Proprietary and Confidential — Copyright (c) 2024–2026 kasir.mu Contributors / All Rights Reserved.**

This software is **proprietary commercial software**. No part of this codebase, associated binaries, or documentation may be copied, modified, distributed, sublicensed, hosted, or deployed in commercial production settings without an executed Commercial License Agreement.

- **Website:** [https://kasir.mu](https://kasir.mu)
- **General & Support:** support@kasir.mu
- **Commercial Licensing & Partnerships:** **support@kasir.mu**

See [LICENSE](./LICENSE) for formal terms and conditions.

---

> last audited 22-12-26 by docs-auditor

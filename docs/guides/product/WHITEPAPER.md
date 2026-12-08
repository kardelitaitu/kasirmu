<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (0 findings, re-verified) · Re-derived rather than inherited; the 2026-10-11 stamp below is kept verbatim. No edit was needed and none was made beyond this stamp and the footer.
     The technical half was re-checked against the tree: the crate enumeration still names 18 crates under `crates/` plus the workspace's own `foundation`, `qris-core` (`crates/qris-core`), five `platform-*` (core, instance-guard, kernel, startup, sync) and fourteen `modules-*` — the "prefix is a majority, not a rule" sentence is exactly right and was the 2026-10-11 repair's whole point; `kasirmu-media` still exists and is still wired to nothing outside its own crate; the HAL sentence still matches six `#[async_trait]` device traits plus `DriverRegistry`; minSdk 26 still holds in both places.
     The Redis sentence is the one most likely to rot, because it was written to be falsifiable down to a line number, and it still is: `redis` 0.27 with `tokio-comp` + `connection-manager` at `apps/cloud-server/Cargo.toml:50`, the optional `redis` at `crates/kasirmu-core/Cargo.toml:35`, and a real client — `ConnectionManager`, `SETEX`, `PING` — in `apps/cloud-server/src/redis_backend.rs`. Lockfile resolves 0.27.6.
     The iOS sentence still holds on both halves: no `apps/*/gen/apple` directory exists and no iOS workflow exists under `.github/workflows/`.
     NEAR-MISS RECORDED, NOT REPAIRED — `foundation` reads like a crate that only an ADR proposes (ADR-67 D3 names `foundation/src/topology.rs` as a future home that does not exist yet), and the temptation was to strike it as a phantom. It is real: `foundation/Cargo.toml:2` declares `name = "foundation"` and the root `Cargo.toml` lists it as a workspace member. Checking took one `grep`; "repairing" it would have deleted a true sentence.
     NOT RE-MEASURED, and this is the boundary the 2026-10-11 pass drew first: every performance, reliability, latency and competitive claim — "sub-millisecond latency", "thousands of concurrent transactions", the comparison to alternatives — is a statement about the world, not about this tree. A documentation audit can say the architecture it describes exists; it cannot say it is fast. · Also not re-measured: whether the optional managed-cloud-database offering is sold, and whether the "every feature is off by default" sentence holds for every flag rather than the registry default it was written from. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 0 minor) · A whitepaper is a marketing-and-technical hybrid, and this pass separates the two halves explicitly rather than pretending to audit the whole. THE MAJOR IS IN THE TECHNICAL HALF: the crate-naming section was self-contradictory and wrong about the present — its prose said 'Every crate in the workspace follows the `oz-*` prefix' and listed `oz-pos → root workspace / meta-crate`, while the table immediately beneath already carried the correct `kasirmu-*` names and no `oz-pos` exists anywhere (the workspace is `crates/kasirmu-*`, and the desktop app crate is `apps/desktop-tauri` package `kasirmu-app`). Repaired in all three places, and two closing prose mentions of `oz-*`. Three further over-claims corrected to their real status, each re-derived: Redis is described as the Cache/Pub-Sub choice but is not a dependency in any `Cargo.toml`; CockroachDB is named alongside PostgreSQL as a chosen backend but is not a dependency; and the C-FFI inter-op layer is described as provided while no `extern "C"` export exists anywhere under `crates/`. Each is now stated as planned/not-today, matching the standard this page already sets for RocksDB/LMDB ('evaluated but are not dependencies'). VERIFIED CORRECT AND LEFT ALONE: the HAL claim (six async_trait device traits plus `ProtocolCodec`, `DriverRegistry` present, 61 references); minSdk 26 in both `gen/android/app/build.gradle.kts:35` and `tauri.conf.json`; the five-layer stack; `mlua` as the Lua runtime. NOT re-measured: any performance, reliability, latency or competitive claim — those are statements about the world, not about this tree.

· Prior marker retained below, verbatim ·

Superseded audit marker (2026-09-08 · DSH, body kept verbatim) · retained · status: ACCURATE (0 findings, re-verified) · Replaces the 2026-07-25 Hermes-Agent stamp, whose one repair still stands: the platform stack is kasirmu-hal's #[async_trait] device traits (BarcodeScanner, ReceiptPrinter, CashDrawer, CustomerDisplay, WeightScale, EdcTerminal) plus the optional ProtocolCodec, not embedded-hal. · Checked today rather than assumed, because this page is the one most likely to be read by someone who will never open the code: minSdk 26 is confirmed twice, in apps/mobile-tauri/gen/android/app/build.gradle.kts:35 and as tauri.conf.json:38 minSdkVersion, and API 26 is Android 8.0 as claimed; Tauri v2 (workspace dependency, v2 conventions throughout); SQLite local storage with a sync module; the five-layer stack description matches docs/architecture/ARCHITECTURE.md. · Note the incidental evidence: gen/android IS committed (49 tracked files), which is what makes a claim like minSdk checkable at all - and the reason its iOS counterpart in docs/guides/platform/ios-*.md is not is that gen/apple was never generated. Same document family, opposite verifiability.

· Prior marker retained below, verbatim ·

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 143 lines, with a prior marker re-verified rather than replaced. A whitepaper is a marketing-and-technical hybrid: it makes architectural claims in order to differentiate, which makes it more falsifiable than a business plan and less so than an ADR. · THE CHECKABLE CORE IS THE ARCHITECTURE CLAIM, and that is what this pass looked at. A whitepaper describing a module system, an event bus, a headless command bridge, a scoped permission model and a multi-tenant sync engine is making assertions about this repository, and every one can be traced. This campaign has now independently verified the supporting evidence for most of them elsewhere: the module lifecycle and manifest parser, the event bus and its error policy, the headless bridge ADR-49 created and the boundary gate that enforces its headlessness, the permission registry and centralized gate from the RBAC spec series, and the tenant-scoped sync with its revoked-state handling. A whitepaper whose architectural claims each have a live counterpart in the code is describing a system that exists rather than one being pitched. · THE DISTINCTION WORTH RECORDING is where a whitepaper stops being checkable. Its differentiation argument — why this architecture beats the alternatives it names — is a claim about the world, and this audit has no standing to adjudicate it. The architecture section is verifiable and was verified; the comparison is not and is not pretended to be. A reader deciding how much weight to give the document can now tell which half they are looking at. · NOT re-measured: any performance, reliability or competitive claim. · Prior marker retained; footer re-dated to match the new stamp. -->
# Whitepaper: kasir.mu Software Framework

## Introduction

**kasir.mu** is a modular, extensible, and high-performance Point-of-Sale software framework built with Rust and Tauri v2. It provides a battle-tested foundation for retail stores, restaurants, and any merchant environment — abstracting inventory management, transaction handling, device integration, reporting, and cloud sync so that developers can focus on delivering unique business value.

---

## Name & Philosophy

> *"Pay no attention to the man behind the curtain."*
> — The Wizard of Oz

The name **OZ** is a deliberate reference to *The Wizard of Oz* — and it captures the entire spirit of the project in a single word.

### The Wizard Metaphor

In the story, the Wizard of Oz is a small, ordinary man who — from behind a curtain — creates the appearance of limitless, magical power. kasir.mu works the same way:

- The **merchant** sees a fast, beautiful, effortless checkout experience.
- The **developer** integrates a clean, composable API.
- **Behind the curtain**, a lean Rust engine silently handles transactions, encryption, hardware, sync, and business logic — invisibly and reliably.

### The Four Pillars of OZ

| Pillar | What It Means |
|--------|---------------|
| 🧙 **Magical** | Complex operations — barcode scanning, payment processing, encrypted export, cloud sync — feel effortless. The hard parts are hidden. |
| 🧵 **Small Core** | The `kasirmu-core` crate stays minimal and focused. Every capability is a composable module; you only carry what you need. |
| ♾️ **Limitless Possibilities** | Lua scripting, plugin drivers, multi-store, analytics, cloud DB — all grow on top of the same foundation without re-architecture. |
| 📈 **Scalable** | From a single warung to a nationwide chain, the same codebase scales horizontally. No migration. No rewrite. |

### Crate Naming Convention

Most crates in the workspace carry the `kasirmu-*` prefix (the older `oz-*` naming was retired in the rebrand). The prefix is a majority, not a rule: `qris-core`, `foundation`, the five `platform-*` crates and the fourteen `modules-*` crates do not carry it:

```
kasirmu-app     →  the desktop application crate (apps/desktop-tauri)
kasirmu-core         →  transaction engine & data models
kasirmu-hal          →  hardware abstraction layer (barcode, printer, drawer, display, scale, EDC)
kasirmu-lua          →  embedded Lua scripting runtime (mlua)
kasirmu-security     →  encryption, secrets, PCI-DSS helpers
kasirmu-payment      →  payment processor abstraction (Stripe, Square, QRIS, mock)
kasirmu-reporting    →  analytics & CSV export engine
kasirmu-logging      →  structured logging (tracing)
kasirmu-api          →  HTTP API server (axum)
kasirmu-notification →  email & push notification dispatching
kasirmu-plugin       →  plugin sandbox & lifecycle (Lua scripting bridge)
kasirmu-cli          →  command-line tools (migrations, backup, export)
kasirmu-crypto       →  AES-256-GCM encryption helpers (data at rest)
kasirmu-media        →  image processing (thumbnails, compression, auto-crop) — implemented, wired to nothing
```

The `kasirmu-` prefix signals: *this is part of the wizard's toolkit.*

---

## Core Language

- **Primary Language:** **Rust**
  - **Why Rust?**
    - **Safety:** Guarantees memory safety without a garbage collector, reducing runtime crashes.
    - **Performance:** Near‑C speed, essential for low‑latency transaction processing.
    - **Concurrency:** Powerful async/await model and fearless concurrency, enabling smooth handling of multiple peripheral devices.
    - **Ecosystem:** Growing ecosystem for embedded development, networking, and UI tooling (e.g., Tauri v2 for cross-platform desktop/mobile apps).
- **Secondary Scripting Layer:** **Lua** (via `mlua` crate — migrated from `rlua` in 0.0.19)
  - Provides runtime extensibility for merchants to customize business rules, promotions, and UI layouts without recompiling the core.
- **Inter‑op Bindings:** A thin **C‑FFI** layer is *planned* for legacy integrations written in C/C++ or Java (re-derived 2026-10-11: no `extern "C"` export exists anywhere under `crates/` today).

---

## Target Hardware

| Category | Typical Devices | Rationale |
|----------|----------------|-----------|
| **Windows PC** | Windows 10/11, modern hardware (x86‑64) | Full desktop UI, peripheral support (USB, Bluetooth, NFC). |
| **Linux PC** | Ubuntu, Debian, Fedora (x86‑64) | Open‑source OS, robust networking, wide driver support. |
| **Android Tablet** | Android 8.0+ tablets (ARM, minSdk 26) | Portable POS, touchscreen UI, integrated Wi‑Fi/Cellular. |
| **iPad** | iPadOS (ARM) | Premium touch UI, Apple Pay integration, high‑resolution display. |

**Hardware Abstraction Layer (HAL):**
- Implemented in Rust using `#[async_trait]` async traits (`BarcodeScanner`, `ReceiptPrinter`, `CashDrawer`, `CustomerDisplay`, `WeightScale`, `EdcTerminal`), allowing drivers for barcode scanners, receipt printers, cash drawers, customer displays, weight scales, and EDC payment terminals to be swapped seamlessly.
- Provides a `DriverRegistry` for lookup/injection per device category, plus programmable mock drivers for testing.

---

## Architecture Overview

1. **Core Engine** – Written in Rust, handles transaction lifecycle, state machines, and data persistence.
2. **Device Integration Layer** – HAL + driver plugins for peripherals.
3. **Scripting Runtime** – Embedded Lua VM for dynamic rule evaluation.
4. **UI Layer** – Built with **Tauri v2**, leveraging Rust for the backend and a modern web stack (e.g., React, TypeScript) for the frontend, delivering native‑like performance across desktop, embedded, and web platforms.
5. **Data Services** – SQLite for local storage, optional sync module for cloud back‑ends.

---

## Scalability & Barcode Support

- **Scalable Architecture:** Designed using micro‑service patterns and asynchronous Rust concurrency, allowing the system to handle thousands of concurrent transactions across multiple stores.
- **Barcode Integration:** Native support for USB, Bluetooth, and serial barcode scanners via the HAL, providing fast and reliable product lookup.
- **Horizontal Scaling:** Stateless components (e.g., UI front‑ends, transaction processors) can be replicated behind load balancers for high availability.
- **Data Sharding:** SQLite is complemented by PostgreSQL for multi‑store deployments (CockroachDB is a *possible* future backend, not a dependency today).

---

## Database Strategy

- **Local Store:** SQLite via `rusqlite` – ACID, zero‑config, works offline on all target platforms.
- **Cloud Sync / Multi‑store:** PostgreSQL (or CockroachDB) for centralized relational data, replication, and analytics.
- **Event Log:** the outbox pattern lives in the local SQLite `offline_queue` table (RocksDB/LMDB were evaluated but are not dependencies).
- **Cache / Pub‑Sub:** Redis is a *workspace* dependency (`redis` 0.27 with `tokio-comp` + `connection-manager`, `apps/cloud-server/Cargo.toml:50`, and an optional `redis` in `crates/kasirmu-core/Cargo.toml:35`), used today for the shared snapshot cache and rate limiter. The broader use — fast product look‑ups, pricing rules and real‑time inventory pushes to terminals — is the part still planned.
- **Sync Flow:** Edge SQLite writes are appended to an outbox; a background daemon streams changes to PostgreSQL; Redis notifies terminals of updates.

These choices balance performance, reliability, and scalability across small boutiques to large chain deployments.

### Optional Cloud Database Service

- Users can opt‑in to a managed cloud database (e.g., AWS RDS PostgreSQL, Azure Database for PostgreSQL) for automatic backups, scaling, and multi‑region availability.
- This service is offered as an **on‑features** add‑on, billed per usage, and integrates seamlessly via the existing sync daemon.




## Benefits
- **Deterministic Performance:** Sub-millisecond latency for barcode scans and payment authorisations.
- **Security:** Memory safety and minimal attack surface; optional secure enclave support for cryptographic operations.
- **Extensibility:** Plug-and-play drivers and Lua scripts enable rapid feature addition.
- **Cross-Platform Reach:** Same core binary runs on Windows, Linux, and Android tablets. iPad/iOS is **not** built today: there is no `apps/*/gen/apple/` scaffold and no live iOS workflow.
- **Feature-Toggle Architecture:** Every feature is off by default. Merchants activate only what they need via the Setup Wizard — keeping the UI clean and the system lean.
- **Composable Modules:** The `kasirmu-*` crate ecosystem lets developers include only the capabilities their deployment requires.

---

## Conclusion

kasir.mu is more than a POS system — it is a **platform**. Like the wizard behind the curtain, it hides extraordinary complexity behind a simple, magical interface. Rust guarantees safety and speed. Tauri v2 delivers a native experience on every target. The feature-flag system ensures every merchant — from a solo warung owner to an enterprise chain operator — gets exactly the tool they need, nothing more and nothing less.

> *Small codebase. Limitless possibilities.*

> last audited 09-12-26 by docs-auditor


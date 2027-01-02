<!-- Audited — full stamp history: docs/records/audits/guides-product-WHITEPAPER-audit-stamps.md -->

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
kasirmu-cli          →  command-line tools (migrations, backup, export; internal-only for beta, ADR-79)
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
| **iPad** | iPadOS (ARM) | Not a beta/pilot platform (ADR-79, 2026-12-25) - no build or support promise; listed only as a possible future target. |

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
- **Security:** Memory safety and minimal attack surface. Secrets are
  sealed with AES-256-GCM under per-install keys held in the OS
  keychain / Android Keystore (`b925cc673`); the SQLite database file
  itself is plaintext (no SQLCipher), protected by owner-only file
  permissions (`bfaa9f7f9`) rather than whole-file encryption. There
  is no secure-enclave integration. Deleting a wrapped secret fails
  loudly: if the Android at-rest store cannot commit the removal it
  throws rather than reporting success while the blob stays readable,
  which key-rotation retirement relies on. A failed commit also restores the previously durable value in memory (`commitOrRestore`, `apps/mobile-tauri/gen/android/app/src/main/java/mu/kasir/mobile/AtRestKeyStore.kt:176`), so a failed install-key write never reads back as present in this process — sealing rows under a key that would vanish on restart — and a failed delete never reads absent while its blob is still on disk; reads, writes, and deletes are serialised on one lock (`AtRestKeyStore.kt:41`) so no read observes a value whose commit may yet fail and be restored away. Reading one is format-gated the same way: a stored wrapped secret must be exactly the canonical `base64(iv):base64(ciphertext)` form the writer produces — an extra separator, an empty part, or a non-canonical Base64 part (whitespace-padded, re-padded, or with non-zero discarded bits) is a corrupt entry and throws as malformed rather than decrypting through the platform decoder's leniency or reading as absent, so a damaged entry can never trigger generation of a fresh install key over existing rows.
- **Extensibility:** Plug-and-play drivers and Lua scripts enable rapid feature addition.
- **Cross-Platform Reach:** Same core binary runs on Windows, Linux, and Android tablets. iPad/iOS is **not** built today: there is no `apps/*/gen/apple/` scaffold and no live iOS workflow.
- **Feature-Toggle Architecture:** Every feature is off by default. Merchants activate only what they need via the Setup Wizard — keeping the UI clean and the system lean.
- **Composable Modules:** The `kasirmu-*` crate ecosystem lets developers include only the capabilities their deployment requires.

---

## Conclusion

kasir.mu is more than a POS system — it is a **platform**. Like the wizard behind the curtain, it hides extraordinary complexity behind a simple, magical interface. Rust guarantees safety and speed. Tauri v2 delivers a native experience on every target. The feature-flag system ensures every merchant — from a solo warung owner to an enterprise chain operator — gets exactly the tool they need, nothing more and nothing less.

> *Small codebase. Limitless possibilities.*

> last audited 09-12-26 by docs-auditor


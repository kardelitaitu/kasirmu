<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (5 findings) · Re-derived against the tracked tree at branch `0.0.42`; the stamps below are kept verbatim as records. · MAJOR 1 (P1-3, §kasirmu-cli): "Command-line administration tool (`oz` binary)" — the binary is `kasir`: `crates/kasirmu-cli/Cargo.toml:11` is `[[bin]] name = "kasir"` (the package name `kasirmu-cli` is only the package, not the binary). Corrected, with the `[[bin]]` citation added so the next reader lands on the manifest rather than on a doc. · MAJOR 2 (P1-2, §Extensibility): "Additional business logic can be scripted in Lua files placed in a `scripts/` directory (Phase 3)". Traced: `state.rs:120-123` constructs the plugin manager `None` "when no `plugins/` directory exists or loading failed" and `:435` builds it as `<app_data_dir>/plugins`; `crates/kasirmu-plugin/src/manager.rs:162` takes `plugins_dir`; `plugins/` is what `docs/guides/developer/plugin-guide.md:145` says. Corrected to `plugins/`, and the same stale `scripts/` string in the §kasirmu-lua bullet ("Loads merchant scripts from `scripts/`") was corrected in the same pass — it named the same non-existent directory. · MAJOR 3 (P1-4, §Build & Run): the bootstrap block ended with `cd apps/desktop-tauri && cargo tauri dev` and no caveat, and that command fails at its own pre-dev step — `apps/desktop-tauri/tauri.conf.json:7` sets `beforeDevCommand: "npm run dev --prefix ../ui"`, resolving to a directory that does not exist, while `frontendDist` at :10 is `../../ui/dist`. Gained the same warning/workaround block `README-technical.md` § Quick Start and `README.md` §7 now carry, pointing at the ENOENT proof in `docs/guides/developer/QUICKSTART.md:108-144`. · MAJOR 4 (P2-8, §kasirmu-core Migrations): "Re-derived 2026-10-19: 76 SQL files in all — 75 SQLite plus the one generated PG". Re-ran the commands the section already prints: `ls crates/kasirmu-core/migrations/*.sql | wc -l` → **84**, `ls crates/kasirmu-core/migrations/*.pg.sql | wc -l` → 1, so 83 hand-written. The PowerShell `Get-ChildItem` reading was replaced with the same `ls | wc -l` form the rest of the paragraph uses, and the 44 → 59 → 67 → 69 → 74 → 76 series is named as history in one line rather than re-listed. · MAJOR 5 (P3-16, three lines): §kasirmu-api Tests said "349 `#[test]`/`#[tokio::test]` attributes across 19 `*_tests.rs` files" — `git grep -c -E '#\[(tokio::)?test\]' -- crates/kasirmu-api` → **398 across 21 files**. §Build & Run step 2 cited `.github/workflows/dev-ci.yml:224` for the pinned Node — that line still holds today, but the doc's own convention elsewhere (README-technical §Development Commands) is to cite by pattern because lines move, and there are four `node-version: '24'` jobs in that file; replaced with `grep -n "node-version: '24'" .github/workflows/dev-ci.yml`. §Documentation Requirements said "As of 2026-10-19 there are 79 ADRs" — the doc's own count command now returns **83**. · MINOR (P3-14, same finding's premise): the §Project Layout crates tree listed 17 crates while its own package-count line below read 18 — `kasirmu-test-support` (`crates/kasirmu-test-support/Cargo.toml:2`) was the missing entry; added, with the discrepancy named rather than papered over. · VERIFIED AND LEFT ALONE: 41 workspace packages reconcile exactly (18 crates + 14 modules + 5 platform + foundation + 3 Rust apps; `apps/license-server` is Go and `apps/unified` has no Cargo.toml, so neither joins the glob members); the migration call-site citations (`git grep -n 'migrations::run' -- apps crates`); the §Core Traits shape note; the §kasirmu-api Routes `:301-420` band; the "long-term target architecture" §Version 2.0 preamble and every Phase 1-6 checkbox, which are historical records and dated as such. · NOT re-measured: nothing in the file quotes a figure that no command re-derives — every remaining number either carries its command or is dated history. --> <!-- dead-ref: ok: dated 2026-12-08 audit stamp; the plugin-guide.md:145 coordinate is the snapshot that pass recorded (the plugins/ directory block now sits at :156 after the tax:write guide update), not a live one -->

# kasir.mu Architecture

<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (2 major, 3 minor) · Re-audit of the whole file against the tree at HEAD (branch 0.0.41); the 2026-10-11 stamp below, which this file's own footer had already out-run by eight days, is kept verbatim as original evidence. · MAJOR 1: the kasirmu-api § Routes citation `lib.rs:302-393` no longer covered the band it names — the router is assembled from `let public = Router::new()` at :301 to `Router::new().merge(public).merge(protected)` at :414-420, so the citation stopped 27 lines short. Re-derived to :301-420 with the re-derive command stated. · MAJOR 2: the same section asserted "the sync router runs `plan_middleware` between auth and the handler", and that router is NOT REGISTERED in `crates/kasirmu-api` at all. push/pull/status/snapshot/conflicts are served by `apps/cloud-server`; `git grep -n plan_middleware -- crates/kasirmu-api/src` returns exactly ONE hit and it is a doc comment in `routes/plans.rs:36`. The sentence described a layer no request passes through. The 403 behaviour is real and retained; the unregistered-router claim is replaced with a warning saying where to read it, and the section now also names the loopback mount (`crates/kasirmu-local-api`) the port line omitted. · MINOR 1: the § Core Traits block presented a condensed `trait Module` as the shape of `foundation/src/contracts.rs`. Re-read: the real trait also declares `namespace_grants` and `on_context`, a `ModuleContext` trait sits above it, `HandlerType` enumerates six ADR-62 D4 seam classes, and `EventHandler<E>` carries `handler_type`. The block is now labelled a shape, not a transcript, and names what it omits. · MINOR 2: the § Module Manifest Example carried no `capabilities` array while `modules/inventory/manifest.json` does, and the kernel FAILS BOOT with `KernelError::MissingCapability` when a declared capability is not granted — a copy-paste error with a runtime consequence. The example is now that file verbatim, with the failure mode named and a pointer to `docs/specs/module-manifest-format.md`. · MINOR 3: the § License pre-commit list named SEVEN steps; the hook has EIGHT (`Rust format: staged files only`, added 2026-10-09), verified against `.githooks/pre-commit`'s own eight `# ──` headings. · RE-DERIVED AND UNCHANGED: 40 workspace packages (matching the 17 crates / 14 modules / 5 platform / foundation / 3 apps breakdown); 17/14/5/5 directory counts on disk; 79 ADRs plus 2 archived; the 349 test attributes in `crates/kasirmu-api`, now stated as measured across 19 `*_tests.rs` files with no top-level `tests/` directory; `dev-ci.yml:224` pins Node 24; `cli.rs:40` is still `pub enum Command`; 39 `Feature` variants confirmed by counting the enum body, and this page already flags the file's own module header (says 32) as a code finding. · ALSO CORRECTED: the Migrations paragraph said the tree was at 75 on 2026-10-12; it is now 76 SQL files (75 SQLite + 1 generated PG), and the paragraph now separates dated history from the live measurement instead of restating it as a count. Its desktop `state.rs` arrow has moved to :279, but the line already tells the reader to re-derive rather than trust it, so that is left as dated history. · Footer re-dated to this pass. -->
<!-- dead-ref: ok: the 2026-10-11 stamp below is verbatim dated evidence; the live Routes band is re-derived in the body. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (3 findings) · Supersedes the 2026-10-08 stamp, kept verbatim below. Repaired this pass: (1) the Kasirmu-api § Routes list was a four-line sample presented as the contract — it omitted every route added since (terminals, settings, tax-rates, exchange-rates ×4, /tenants/me/plan, users, memos ×3, sales ×3, images ×4); now labelled a sample and pointed at `crates/kasirmu-api/src/lib.rs:302-393`, where the `Router` is built. (2) the kasirmu-api "30+ integration tests on seeded in-memory databases" line — the crate has no top-level `tests/` directory at all (`Test-Path crates/kasirmu-api/tests` → False); replaced with the measured in-crate attribute count (349). (3) `kasirmu-cli` § Subcommands listed three ("`migrate` working, `backup` stub, `export` stub") where the live `Command` enum has sixteen variants, two of them no longer stubs; regenerated from `crates/kasirmu-cli/src/cli.rs:40`. Minor: the kasirmu-core § Migrations call-site line numbers (`:212`/`:117`/`:134`/`:457`) had drifted with the files they name; re-derived to `state.rs:279`/`state.rs:208`/`db.rs:145`+`:154`/`lib.rs:466` and given the re-derive command. Minor: the kasirmu-core § Migrations line's own history clause said "corrected three times (44 → 59 → 67 → 69)" — four arrows, and the live count is 75 (the reading above it is the 74 it was last measured at); both now say so. Verified and left alone as accurate: the 40-package count (`cargo metadata --no-deps` → 40, matching the parenthetical breakdown exactly); the Core Traits block (re-read against `foundation/src/contracts.rs` — Module/Service/EventHandler/DomainEvent all still there, plus a HandlerType enum the summary does not name but does not contradict); the 14 modules and their names on disk; the 79 ADRs / 2 archived; the `docs/records/releases/` pointer in § Documentation Requirements (already re-based by afca83144); the migration file count (74 as written — the tree is one past it, 75, with `20261020_product_type_check.sql`, and the line already instructs re-derivation and has been corrected four times, so it is left as the dated reading it says it is). · Repaired against branch `0.0.41` at `ea89612c3`. -->
<!-- Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (3 findings repaired) · Supersedes the 2026-08-09 marker below, kept verbatim. Repaired this pass: ADR count 74 -> **79** (`ls docs/decisions/*.md | grep -v README | grep -v '\.status\.md$' | wc -l` -> 79); migration file count 69 -> **74** (73 SQLite + 1 generated PG, `ls crates/kasirmu-core/migrations/*.sql | wc -l` -> 74); the Platform Core Services tree gained the two files it omitted (`staff.rs`, `error.rs` — verified present in `platform/core/src/`). Verified and left alone as accurate: 40 workspace packages, the Core Traits block (matches `foundation/src/contracts.rs` verbatim), and the AGENTS.md §4 env-var spellings. · Repaired against branch `0.0.41` at `134aaed1b`. -->
<!-- Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (5 structural majors repaired) · FIXED 31-08: Core Traits rewritten verbatim from foundation/src/contracts.rs (Module id/dependencies/on_load/on_start/on_stop->ModuleResult; Service id/start/stop; EventHandler<E> generic; DomainEvent added; invented `trait Integration` removed); Platform Core Services tree trimmed to the 6 real services (auth/rbac/rbac_presets/permission_registry/database/settings/terminal_profile) with a note that logging/audit/cache live elsewhere; permission delimiter domain.action -> domain:action with real keys (sales:process/view/refund); Event Flow invented names (stock.updated/customer.history.updated/points.awarded/report.data.changed) replaced with real handlers (SaleSyncEnqueuer/InventorySyncEnqueuer/AuditLogHandler/LoyaltyEarnHandler) incl. the Rule-2 diagram; ADR #31 -> #43 (react-only); foundation/ -> foundation/src/; HAL/payment/reporting device lists synced; module tree corrected to the 14 active modules (loyalty/purchasing were wrongly marked 'planned', 8 real modules omitted); apps/unified added; foundation contracts list +DomainEvent · REMAINING (minor backlog, not falsehoods): no dedicated HAL/driver-trait section (EdcTerminal detail lives in crates/kasirmu-hal/README.md); manifest example now complete (description+permissions); scoped-IPC (ADR #7) noted at commands/; remaining: PROMO-3/CUR-11/LOY-03/COR-7 not shown in any flow · counts (35 members / 13 crates / 14 modules / 61 ADRs) verified accurate at the time · SUPERSEDED 2026-09-18 by the P7 tree rewrite in this file (39 members / 17 crates / 14 modules / 71 ADRs) -->

**Version:** 2.0 (Post-Restructuring)
**Status:** Active — restructuring complete

This document defines the long-term target architecture for kasir.mu. The 6-phase
restructuring has been completed (tracked historically in `CHANGELOG.md`;
`RESTRUCTURING.md` was removed when the phases closed), migrating the
codebase from a flat monolith to the modular architecture described below.

---

## Core Goals

- **Offline First** — POS works without internet. Cloud is optional, sync is eventual.
- **Modular** — Every feature is a self-contained module with its own backend + frontend.
- **Rust First** — Core business logic, database, and API are all Rust.
- **Multi-Platform** — Pilot-promised (target signed shape, ADR-79 G7.2/G7.3): Windows, macOS, Android tablet; v0.0.43 publishes only an unsigned macOS arm64 DMG. Linux is built for developers/operators, not published in v0.0.43, with no pilot promise. iOS/iPad is out for beta (ADR-79 G7.1): no build, TestFlight track or support promise. Canonical matrix: ADR-79 D-PLATFORM.
- **Feature Toggle System** — Modules are enabled/disabled at runtime.
- **Multi-Store Ready** — Architecture supports single store, multi-store, and franchise.
- **Sync Ready** — Offline-first with eventual consistency.
- **Long Term Maintainability** — Clear boundaries, no spaghetti.
- **Fast Development** — Module isolation enables parallel teams.

---

## Technology Stack

| Layer            | Technology             |
| ---------------- | ---------------------- |
| Core Backend     | Rust                   |
| UI Shell         | Tauri v2               |
| Frontend         | React                 |
| Database         | SQLite                 |
| API              | Rust (Tauri IPC + HTTP)|
| State Management | React hooks (useState, useCallback, useContext) |
| Build System     | Cargo Workspace                                    |
| Testing          | Rust Test + Vitest + Playwright                    |
| Documentation    | Markdown + ADRs        |


The architecture was originally designed to be framework-agnostic but was unified
under React exclusively per ADR #43 (2026-07-24 react-only-decision).

---

## Architecture Principles

### Rule 1 — Modules Own Business Logic

Modules are the atomic unit of business capability. Each module owns its entire
vertical slice: database models, services, API routes, and UI pages.

Inventory owns inventory logic.
Sales owns sales logic.
CRM owns CRM logic.

### Rule 2 — No Direct Module-to-Module Calls

Modules communicate exclusively through an event bus. This prevents coupling
and enables independent testing, loading, and replacement. New production
module-to-module, upward `kasirmu-core`, and non-composition platform dependencies
are blocked by `scripts/verify/verify-architecture-boundaries.py`; existing
transitional findings are explicitly baselined with owners and expiry dates.

```
  Sales              Inventory
    |                    |
    ▼                    ▼
  ┌──────────────────────────┐
  │       Event Bus          │
  └──────────────────────────┘
    |                    |
    ▼                    ▼
  sale.completed      stock.adjusted
```

### Rule 3 — Platform Provides Infrastructure Only

The platform layer (kernel, core, sync, etc.) contains zero business logic.
It provides infrastructure that modules consume.

### Rule 4 — Integrations Are Adapters

External service integrations (Stripe, Midtrans, Epson Printer, WhatsApp) are
thin adapters with no business logic. Business rules live in modules.

### Rule 5 — SQLite Is the Source of Truth

Cloud is optional. The POS must continue working without internet. SQLite is
the authoritative data store. Cloud sync is eventual and non-blocking.

---

## Repository Structure (Target — Long-Term Vision)

> ⚠️ The diagram below shows the **long-term target architecture** the codebase
> is evolving toward. It is NOT the current state — many of these directories
> (`integrations/`, top-level `frontend/`, `tooling/`, `config/`, `tests/`,
> and modules like `accounting`, `warehouse`,
> `restaurant`, `ecommerce`) do not yet exist (`loyalty`, `purchasing`,
> `kitchen`, `giftcards`, `promotions` were added since this diagram was
> drawn). See the **Project Layout
> (Post-Restructuring) — Current State** section below for the actual
> current directory structure.

```
kasir.mu/
│
├─ apps/              Deployable applications
│   ├─ cloud-server/    Cloud HTTP API (axum, for hosted tenants)
│   ├─ desktop-tauri/   Windows + macOS + Linux (keyboard/mouse, Tauri v2; Linux not pilot-promised)
│   ├─ license-server/  License, web-session account, admin & payment webhooks (Go)
│   ├─ mobile-tauri/    Android tablet (touch, Tauri v2; iOS out for beta, ADR-79)
│   └─ unified/         Containerized all-in-one deployment (Caddy + supervisord)
│
├─ platform/          System infrastructure
│   ├─ kernel/         Module system (load, unload, lifecycle)
│   ├─ core/           Shared services (auth, rbac, database, etc.)
│   ├─ sync/           Offline-first sync engine
│   ├─ api/            Backend HTTP API (today: crates/kasirmu-api/)
│   └─ ui/             Frontend infrastructure (today: ui/src/registries/ + ui/src/app/)
│
├─ modules/           Business features (14 active, all registered in the kernel)
│   ├─ sales/
│   ├─ inventory/
│   ├─ crm/
│   ├─ loyalty/
│   ├─ promotions/
│   ├─ currency/
│   ├─ tax/
│   ├─ reporting/
│   ├─ purchasing/
│   ├─ giftcards/
│   ├─ kitchen/
│   ├─ settings/
│   ├─ staff/
│   └─ terminal/
│   (planned, not yet a crate: accounting, warehouse, restaurant, ecommerce — and of the 14 on disk, purchasing/promotions/giftcards/kitchen are still stubs with no domain logic)
│
├─ integrations/      External adapters (planned; today in crates/kasirmu-hal, crates/kasirmu-payment)
│   ├─ payments/       (cash, stripe, square, midtrans, paddle)
│   ├─ hardware/       (printers, scanners, cash-drawers, customer displays, scales, EDC terminals)
│   ├─ messaging/      (whatsapp, email, telegram)
│   ├─ shipping/
│   └─ tax/
│
├─ foundation/        Reusable zero-business-logic code
│   ├─ contracts/      Core traits (Module, Service, EventHandler, DomainEvent)
│   ├─ dto/            Shared DTOs                 (planned)
│   ├─ value-objects/  Money, Currency, Email, etc. (today: money.rs)
│   ├─ errors/         Shared error types
│   ├─ validation/     Validation utilities         (planned)
│   ├─ enums/          Shared enumerations
│   ├─ constants/      Shared constants             (planned)
│   └─ utils/          Pure utility functions       (planned)
│
├─ frontend/          Shared frontend infrastructure (today: ui/src/app/ for the shell, ui/src/components/ for shared components, ui/src/theme/ for tokens)
│   ├─ shell/          App host (layout, sidebar, routing)
│   ├─ shared/         Reusable UI components   (P2 decision: components/ survives as the name and location — ui/src/components/)
│   ├─ desktop/        Desktop-specific layouts
│   ├─ tablet/         Tablet-specific layouts
│   ├─ widgets/        Dashboard widget framework
│   └─ themes/         Branding and theming
│
├─ tooling/           Build tools, scaffolding, generators (planned)
├─ config/            Shared configuration           (planned)
├─ docs/              Documentation + ADRs
│   └─ decisions/      Architecture Decision Records
├─ assets/            Icons, fonts, branding         (exists at root)
└─ tests/             End-to-end and integration tests (planned)
```

---

## Module Structure

> ⚠️ **Target state, not current reality.** Today every module is a Rust crate
> with `Cargo.toml`, `README.md`, `manifest.json`, `src/`, and (where relevant)
> `tests/` — there are **no** `ui/`, `migrations/`, `services/`, `events/`, or
> `permissions/` directories inside any module. Module frontends live in
> `ui/src/features/` and register via the `@/features` barrel (ADR #31). The
> layout below is the long-term target for a full vertical-slice module:

```
modules/inventory/  (today: Cargo.toml · README.md · manifest.json · src/{lib,models,service,repository,handlers}.rs · tests/)
│
├─ manifest.json       Module metadata (id, name, version, dependencies)
├─ migrations/         SQLite migrations            (target)
├─ src/                Rust backend
│   ├─ services/        Business logic               (target)
│   ├─ repositories/    Database access              (target)
│   ├─ models/          Domain entities
│   ├─ events/          Published event types        (target)
│   ├─ permissions/     Module-specific permission keys (target)
│   └─ lib.rs           Module entry point
├─ ui/                 Frontend                     (target — today in ui/src/features/)
│   ├─ pages/           Full-page routes
│   ├─ components/      Module-specific components
│   ├─ routes/          Route definitions
│   └─ widgets/         Dashboard widgets
└─ tests/              Module-specific tests
```

### Module Manifest Example

> Copied verbatim from `modules/inventory/manifest.json` on 2026-10-19. The `capabilities`
> array is not cosmetic and was missing from the example this section used to carry: the kernel
> declares each manifest capability as both required and granted
> (`Kernel::declare_from_manifest`), and **boot fails with `KernelError::MissingCapability`**
> when one is required and not granted (`Kernel::verify_capabilities`). A reader who copied an
> example without it would write a manifest that disagrees with the format the kernel enforces.
> Field-by-field rules live in `docs/specs/module-manifest-format.md`.

```json
{
  "id": "inventory",
  "name": "Inventory",
  "version": "1.0.0",
  "description": "Product catalog and stock management module: product CRUD, barcode lookup, variants, categories, stock adjustments, inventory tracking.",
  "dependencies": [],
  "permissions": [
    "inventory:view",
    "inventory:edit",
    "inventory:adjust"
  ],
  "capabilities": [
    "read:inventory",
    "write:inventory"
  ]
}
```

---

## Platform Core Services

```
platform/core/src/
│
├─ auth.rs               Authentication (login, logout, sessions, PIN verify)
├─ rbac.rs               Authorization (roles, permissions, policies)
├─ rbac_presets.rs       Seeded role/permission presets
├─ permission_registry.rs Canonical permission keys (domain:action)
├─ database/             SQLite management (connection, transactions, migrations)
├─ settings/             Application configuration (store name, tax, currency)
├─ staff.rs              Staff/directory helpers over the identity DB
├─ error.rs              Shared error types for the platform layer
└─ terminal_profile.rs   Terminal profile resolution
```

> Logging lives in `crates/kasirmu-logging`; audit trail and caching live in
> `crates/kasirmu-core`. Notifications, scheduler, localization, and tenancy are
> **not** implemented as platform/core services.

### Permission Examples

Permissions follow a `domain:action` pattern (colon delimiter):
- `sales:process`
- `sales:view`
- `sales:refund`

---

## Event Bus

The event bus is the critical architectural boundary. Modules publish events;
other modules subscribe. No module ever imports another module directly.

### Event Flow Example

```
Sale Completed   (DomainEvent: "sale.completed")
     │
     ▼
Event Bus
     │
     ├── Sales       → SaleSyncEnqueuer      (enqueue for cloud sync)
     ├── Inventory   → InventorySyncEnqueuer (stock movement + sync)
     ├── Audit       → AuditLogHandler       (immutable trail)
     └── Loyalty     → LoyaltyEarnHandler    (points awarded)
```

Foundation domain events (`foundation/src/events.rs`) are `SaleCompleted`,
`ProductCreated`, and `StockAdjusted`; `SettingsUpdated` is published from the
platform layer. Handlers are registered at startup in
`platform/startup/src/event_handlers.rs`.

### Core Traits

> The block below is the **shape** of `foundation/src/contracts.rs`, not a transcript of it.
> Re-read 2026-10-19: the real `Module` trait also declares
> `namespace_grants(&self) -> &'static [ModuleId]` and `on_context(&mut self, _ctx: &dyn ModuleContext)`;
> a `ModuleContext` trait above it hands each module its granted capabilities; `HandlerType`
> enumerates the six ADR-62 D4 seam classifications; and `EventHandler<E>` carries
> `fn handler_type(&self) -> HandlerType`, defaulting to `InternalHelper`. Quote the file, not this
> block, when the exact surface matters.

```rust
type ModuleId = &'static str;
type ModuleResult<T = ()> = Result<T, anyhow::Error>;

trait Module: Debug + Send + Sync {
    fn id(&self) -> ModuleId;
    fn dependencies(&self) -> &'static [ModuleId] { &[] }
    fn on_load(&mut self) -> ModuleResult { Ok(()) }
    fn on_start(&mut self) -> ModuleResult { Ok(()) }
    fn on_stop(&mut self) -> ModuleResult { Ok(()) }
}

trait Service: Debug + Send + Sync {
    fn id(&self) -> &'static str;
    fn start(&mut self) -> ModuleResult;
    fn stop(&mut self) -> ModuleResult;
}

trait EventHandler<E>: Send + Sync
where E: Send + Sync + 'static {
    fn handle(&self, event: &E) -> ModuleResult;
}

trait DomainEvent: Send + Sync + 'static {
    fn event_name(&self) -> &'static str;
}
```

---

## Module Loading Flow

```
Application Start
     │
     ▼
Load Settings
     │
     ▼
Load Enabled Modules
     │
     ▼
Register Routes
     │
     ▼
Register Menus
     │
     ▼
Register Widgets
     │
     ▼
Start Application
```

Feature toggles are persisted in settings and control which modules load:

```
Settings → Modules → Inventory  [ON]
                      CRM        [OFF]
                      Loyalty    [OFF]
                      Reporting  [ON]
     │
     ▼
Save → Restart → Load Enabled Modules Only
```

---

## Project Layout (Post-Restructuring) — Current State

The codebase has been restructured from a flat monolith into the modular architecture
defined above. This layout shows the **actual current state** as of 2026-09-18, after the
6 restructuring phases **and the repository folder restructure** (`ops/`, `prototypes/`,
`tools/`, `ui/src/app|theme|registries`, `shared-ui/locales` — see
`done-todo-project-folder-restructure.md`). For the long-term target vision (with `integrations/`,
top-level `frontend/`, additional modules, etc.), see the **Repository
Structure (Target — Long-Term Vision)** section above.

```
kasir.mu/
│
├─ apps/              Deployable applications
│   ├─ cloud-server/    Cloud HTTP API (axum, for hosted tenants)
│   ├─ desktop-tauri/   Windows + Linux (moved from src-tauri/, renamed from desktop-client/)
│   │   └─ src/
│   │       ├─ commands/  IPC command handlers (store-scoped `*_scoped` variants per ADR #7 Data Scope Guard)
│   │       ├─ error.rs
│   │       ├─ lib.rs     (uses platform_startup::init_module_system)
│   │       ├─ main.rs
│   │       └─ state.rs
│   ├─ license-server/  License, web-session account, admin & payment webhooks (Go)
│   ├─ mobile-tauri/   Android tablet (touch-optimized shell; iOS/iPad out for beta, ADR-79)
│   │   └─ src/
│   │       ├─ commands/  (shared with desktop-tauri)
│   │       └─ same structure
│   └─ unified/        Containerized all-in-one deployment (Caddyfile + supervisord.conf; no Cargo.toml)
│
├─ platform/          System infrastructure
│   ├─ core/           Shared services (database, settings, auth stubs)
│   ├─ kernel/         Module system lifecycle (register → load → start → stop)
│   ├─ startup/        Shared startup: module registration + event wiring
│   ├─ instance-guard/ Process-level single-instance guard (the one crate here that may carry unsafe)
│   └─ sync/           Offline-first sync engine (queue, transport, replication, LWW conflict)
│
├─ modules/           Business features (15 modules)
│   ├─ sales/          Point-of-sale (core cart, checkout, sales history)
│   ├─ inventory/      Product catalog, stock management
│   ├─ crm/            Customer management
│   ├─ tax/            Tax rate configuration
│   ├─ settings/       Feature toggles, store configuration, sync settings
│   ├─ staff/          Employee management, roles
│   ├─ reporting/      Dashboard widgets, sales reports
│   ├─ terminal/       POS terminal management
│   ├─ currency/       Multi-currency + exchange rates
│   ├─ loyalty/        Customer loyalty & rewards management
│   ├─ giftcards/      Gift card management
│   ├─ kitchen/        Kitchen Display System (KDS)
│   ├─ promotions/     Promotions & discounts
│   └─ purchasing/     Purchase orders & suppliers
│
├─ crates/            Low-level utility crates
│   ├─ kasirmu-core/        Database migrations, domain types, Store, sync_client, events
│   ├─ kasirmu-api/         HTTP API server (axum) — now injects config via AppState
│   ├─ kasirmu-bridge/      Headless command middleware (BridgeCtx, BridgeError) shared by the desktop and tablet IPC shims
│   ├─ kasirmu-cli/         Internal CLI tool (ADR-79 G7.4 + D-CLI: not published, internal workflow artifact only) for data import/export and maintenance
│   ├─ kasirmu-crypto/      Cryptographic primitives (key generation, hashing, encryption)
│   ├─ kasirmu-export/      Analytics export (bundle types, CSV writer, report email, SMTP scheduling, cloud warehouse destinations)
│   ├─ kasirmu-hal/         Hardware abstraction layer (printers, scanners, cash drawers, customer displays, scales, EDC payment terminals)
│   ├─ kasirmu-lan/         Headless LAN event forwarder to KDS tablet peers (noise-psk-v2 only; v1 removed 2026-12-26)
│   ├─ kasirmu-local-api/   Loopback REST API server for the register (embeds the kasirmu-api router on 127.0.0.1)
│   ├─ kasirmu-license/     Licence verification/CRL/server-origin/device-link (extracted from core 2026-12-25, device-link 2026-12-30; core re-exports, `license_cache` SQLite half stays in core)
│   ├─ kasirmu-logging/     Structured logging setup
│   ├─ kasirmu-lua/         Lua scripting integration
│   ├─ kasirmu-media/       Media/image handling
│   ├─ kasirmu-notification/ Email & push notification dispatching
│   ├─ kasirmu-payment/     Card payment processing (Stripe, QRIS, Square, Paddle, mock)
│   ├─ kasirmu-plugin/      Plugin sandbox & lifecycle (Lua scripting bridge)
│   ├─ qris-core/           QRIS (EMVCo MPM) payload parse/build/decode/render for Indonesia
│   ├─ kasirmu-reporting/   Report generation (CSV export, menu engineering, margins)
│   ├─ kasirmu-security/    Auth, hashing, encryption
│   └─ kasirmu-test-support/ Shared test fixtures/helpers
│
├─ foundation/src/    Reusable zero-business-logic code
│   ├─ contracts.rs    Core traits (Module, Service, EventHandler, DomainEvent)
│   ├─ errors.rs       Shared error types (MoneyError, SkuError)
│   ├─ enums.rs        Shared enumerations (SaleStatus, PaymentMethod)
│   ├─ money.rs        Money, Currency value objects
│   ├─ barcode.rs      Barcode generation and parsing
│   ├─ cart.rs         Cart-line domain type
│   ├─ constants.rs    Shared constants
│   ├─ contact.rs      Contact-info value objects
│   ├─ customer.rs     Customer value objects
│   ├─ dto.rs          Shared DTOs
│   ├─ events.rs       Domain event type definitions
│   ├─ inventory.rs    Inventory value objects
│   ├─ loyalty.rs      Loyalty value objects
│   ├─ percentage.rs   Percentage value object
│   ├─ sales.rs        Sale value objects
│   ├─ sku.rs          SKU value object
│   ├─ tax.rs          Tax value objects
│   ├─ terminal.rs     Terminal value objects
│   ├─ topology.rs     Topology graph semantic validation + vendored topologySemantics.json (moved from core 2026-12-25)
│   ├─ workspace_type.rs Workspace type keys
│   └─ validation.rs   Validation utilities
│
├─ ui/                Frontend (React/TypeScript)
│   ├─ src/
│   │   ├─ api/         Per-domain API files (sales.ts, products.ts, etc.)
│   │   ├─ features/    Feature screens (sales, products, customers, etc.)
│   │   ├─ app/         Shell (AppLayout, AppShell)
│   │   ├─ components/  Shared UI components
│   │   ├─ theme/       Design tokens + theme CSS
│   │   ├─ registries/  Page, menu, widget registries
│   │   └─ main.tsx     Entry point with registrations
│   └─ package.json
│
├─ ops/               Build & ship artifacts (docker/, install/, packaging/, gateway/)
├─ prototypes/        Design-language & KDS prototypes (not product code)
├─ tools/             Repo tooling (fuzz targets)
├─ website/           kasir.mu marketing site (Astro)
├─ shared-ui/         Toolkit-neutral shared UI assets (locales/ — the Fluent corpus)
├─ docs/
│   ├─ decisions/      ADRs (module-system, event-bus, frontend-restructure)
│   └─ specs/          Module manifest format spec
│
├─ ARCHITECTURE.md    This file
├─ AGENTS.md           AI agent configuration
└─ Cargo.toml          Workspace definition — 44 packages resolve from the glob members (20 crates, 15 modules, 5 platform dirs, foundation, 3 apps) — re-derive with `cargo metadata --no-deps --format-version 1 | jq '.packages | length'`; this said 39/4 until `platform/instance-guard` landed on 2026-09-29, 40/17 until `kasirmu-test-support` landed on 2026-10-22 (`5541127d0`), 41/18 until `kasirmu-license` landed 2026-12-25 (`2d82d39d6`), and 42/19 until `kasirmu-export` was extracted 2026-12-25 — the counts move whenever a crate lands, which is why the command, not the number, is the contract
```

---

## Migration Roadmap (Complete ✅)

All 6 restructuring phases have been completed.

### Phase 1 — Foundation ✅
- [x] Rust workspace with crate separation
- [x] Design tokens and component library
- [x] Shared modal/toast/empty-state components
- [x] Fluent localization infrastructure

### Phase 2 — Module Extraction ✅
- [x] Define `Module` trait and kernel skeleton (`foundation/src/contracts.rs`)
- [x] Extract `foundation/` crate (Money, Currency, contracts, errors, enums)
- [x] Create `platform/core/` (database, auth, rbac, settings stubs)
- [x] Create `platform/kernel/` (Kernel struct, lifecycle, dependency resolution)
- [x] Create 10 business modules (sales, inventory, crm, tax, settings, staff, reporting, terminal, currency, loyalty)
- [x] Wire all modules into both desktop + tablet clients via shared startup

### Phase 3 — Event Bus ✅
- [x] Implement in-process event bus in `platform/kernel/`
- [x] Wire `sale.completed` → inventory stock update + CRM history + audit log + reporting
- [x] Wire `product.created` → audit log + sync enqueuer
- [x] Wire `stock.adjusted` → audit log + sync enqueuer
- [x] Remove all direct module-to-module Store calls

### Phase 4 — Frontend Infrastructure ✅
- [x] Split `api/pos.ts` into 12 per-domain API files
- [x] Create `frontend/shell/` (AppLayout, AppShell extracted from App.tsx)
- [x] Create `frontend/shared/` (Button, Card, Modal, etc. from components/)
- [x] Create `frontend/themes/` (tokens, components, reset CSS from styles/)
- [x] Build page-registry, menu-registry, widget-registry
- [x] Refactor `App.tsx` to render from registries with feature gating
- [x] Split `en-US.ftl` into 12 per-domain Fluent files

> **Path note (2026-09-29).** The `frontend/*` paths ticked above are the directory names
> this migration created at the time. That tier was later dissolved by the folder
> restructure: `frontend/shell/` → `ui/src/app/`, `frontend/shared/` → `ui/src/components/`,
> `frontend/themes/` → `ui/src/theme/`, and the Fluent corpus moved out to
> `shared-ui/locales/`. The rows are left as the dated record they are; the current tree is
> the "Project Layout (Post-Restructuring) — Current State" section above.

### Phase 5 — Tablet Client ✅
- [x] Create `apps/mobile-tauri/` — Tauri v2 mobile target (dir renamed from `tablet-client/` in 2026-09; the package was renamed `kasirmu-tablet` in the rebrand campaign's T3-2 (done))
- [x] Move `src-tauri/` → the desktop shell dir (named "desktop-client" at the time of the move; renamed to desktop-tauri/ in 2026-09)
- [x] Build touch-optimized shell (bottom nav, larger hit targets)
- [x] Create `platform/startup/` — shared module registration + event wiring

### Phase 6 — Sync Engine ✅
- [x] Implement `platform/sync/` with queue, transport, push/pull replication
- [x] LWW conflict resolution (server-authoritative on tie)
- [x] Wire sync into sales module (SaleSyncEnqueuer)
- [x] Wire sync into inventory module (InventorySyncEnqueuer)
- [x] Integration tests (4 tests: single item, empty queue, multiple items, server error)

---

## Module Details

> Merged here from `docs/architecture/ARCHITECTURE.md` on 2026-09-23 (documentation
> audit): two files both claimed authority over this system and had diverged by 841
> diff lines. This file is canonical; that path is now a pointer stub. Section content
> carries the audit lineage of the source file (DSH 2026-09-08 stamp, C30 count pass
> 2026-09-23), with one repair at the port: the `SetupWizard.tsx:70` citation named a
> file deleted in the wizard retirement, so preset facts now point at their live owners.

### kasirmu-core
- **Responsibilities**: Foundation crate. Every other crate depends on it.
- **Key types**:
  - `Money(i64 minor_units, Currency)` — integer-only, checked arithmetic. Never f32/f64.
  - `Currency([u8; 3])` — ISO-4217 currency code.
  - `Cart` / `CartLine` — in-memory sale pipeline with currency matching.
  - `Sale` / `SaleLine` — transaction lifecycle state machine: `Pending → Active → Completed | Voided`.
  - `Product`, `Category`, `Inventory`, `Sku` — domain types with serde.
  - `Feature` — **39** toggleable feature flags (counted over the `pub enum Feature` variants in `crates/kasirmu-core/src/features.rs`; the file's own `//!` header still says 32 and is stale — a code finding, left alone) with dependency resolution, and **6** setup presets: `simple-retail`, `restaurant`, `full-store`, `cafe`, `franchise`, `custom` (union in `ui/src/api/settings.ts`, keys in `shared-ui/locales/settings.ftl`, preset→feature bundles owned by `preset_feature_keys` in `crates/kasirmu-core/src/features.rs`). The count on this line said 5 until 08-09-26, the same stale count corrected in `docs/guides/developer/admin-guide.md` the same day.
  - `Store<'a>` — typed CRUD facade over `&Connection`. All writes inside transactions.
- **Migrations**: 73 SQLite `.sql` files plus the generated PG file, **74 in all as measured
  2026-10-08** (`ls crates/kasirmu-core/migrations/*.sql | wc -l` → 74, of which
  `ls crates/kasirmu-core/migrations/*.pg.sql | wc -l` → 1 is the generated PG schema), embedded by the
  `include_str!` list in `crates/kasirmu-core/src/migrations.rs`. Re-derive both numbers — this
  line has been corrected repeatedly (44 → 59 → 67 → 69 → 74) because a migration lands with most
  slices. **Re-derived 2026-12-28: 93 SQL files in all** — 92 hand-written SQLite plus the one generated PG file
  (`ls crates/kasirmu-core/migrations/*.sql | wc -l` → 93,
  `ls crates/kasirmu-core/migrations/*.pg.sql | wc -l` → 1, so 92 hand-written). The 2026-12-21 reading was 85. The 74, 76, and 84
  above are dated history, not counts; take the live number from the command, never from this
  sentence. The 44 → 59 → 67 → 69 → 74 → 76 → 84 series is that history in one line.
  The 131-file history was squashed into `20260813_init.sql` — not `init.sql`. `kasirmu_core::migrations::run(conn)` is invoked at
  **application-state construction**, not by a platform subsystem:
  `apps/desktop-tauri/src/state.rs:686` (`migrations::run`, inside `open_prepared_db`, called from `AppState::new`), `apps/mobile-tauri/src/state.rs:502` (`migrations::run`, inside `open_store_db`, called from `AppState::new`),
  `migrations::run` at `apps/cloud-server/src/db.rs:147` and `:156` (file and in-memory), `migrations::run` at `crates/kasirmu-api/src/lib.rs:980`
  (inside `build_serve_state`, called by `serve()`) and `crates/kasirmu-cli`. The `:212`/`:117`/`:134`/`:457` citations this line carried were
  correct when written and have drifted with the files they name — re-derive with
  `git grep -n 'migrations::run' -- apps crates`.
  `platform/startup` does **not** run migrations — it only calls the
  `migrations::fresh_db()` test helper in `event_handlers_tests.rs`.
- **Rules**: `#![deny(unsafe_code)]` in `lib.rs`; `missing_docs = "warn"` comes from the root `[workspace.lints]` via `[lints] workspace = true` in every member manifest.

### kasirmu-hal
- **Responsibilities**: Uniform async API for all peripheral devices.
- **Traits**: six device traits in `traits/` — `BarcodeScanner`, `ReceiptPrinter`, `CashDrawer`, `CustomerDisplay`, `WeightScale`, `EdcTerminal`. All async, all returning `Result<T, HalError>`.
- **Registry**: `DriverRegistry` — `HashMap<String, Arc<dyn Trait>>` per device category behind `RwLock`. Register/lookup/discover. At startup, `platform-startup` maps the saved `TerminalProfile` → `HardwareConfig` and calls `apply_config()` to register the operator's devices under the exact ids commands look up. Barcode scanners are the exception and are enumerated instead (`HardwareConfig::autodetect_scanners` → `discover_scanners()`), because no caller names a scanner: the UI lists registered ids and hands one back. The rest of `discover()` is not a startup path — its hardware-derived ids can never satisfy a fixed-string lookup.
- **Transport layer** (`transport/`): `usb.rs` enumerates HID-class and printer-class USB devices by known VID/PID pairs. `serial.rs` enumerates serial ports with POS adapter detection and Bluetooth SPP port filtering. `tcp.rs` provides async TCP connection helpers for network printers (port 9100).
- **Real drivers**:
  - `UsbHidBarcodeScanner` — USB HID interrupt transfers, HID keycode → ASCII conversion, Enter-terminated scan accumulation.
  - `SerialBarcodeScanner` — serial port read until `\r`/`\n` terminator, configurable baud rate.
  - `UsbReceiptPrinter` — ESC/POS formatting over USB bulk OUT.
  - `BtReceiptPrinter` — Bluetooth SPP printer via virtual COM port. Auto-discovered by `serial::probe_bluetooth()`.
  - `TcpReceiptPrinter` — TCP/network printer via raw port 9100. Registered through `registry.register_tcp_printer()` with user-provided IP/hostname.
- **Shared ESC/POS** (`escpos.rs`): all printer drivers use a single `format_receipt()` helper and shared cut/init constants.
- **Mock driver**: In `drivers/mock.rs` — programmable queues, error injection, call counters. Required for all tests.
- Business code only uses traits via `DriverRegistry`; never imports concrete drivers.
- Blocking USB/serial I/O wrapped in `tokio::task::spawn_blocking`. Device handles held behind `tokio::sync::Mutex`.

### kasirmu-api
- **Responsibilities**: Standalone REST API server for third-party integrations and headless operation.
- **Stack**: axum 0.8 + jsonwebtoken + tower-http.
- **Server**: Listens on port 3099 (`OZ_API_PORT` env var). `AppState` wraps `Arc<Mutex<Connection>>`. In the packaged register this same router is also mounted on loopback by `crates/kasirmu-local-api` (`127.0.0.1`).
- **Auth**: JWT HS256 tokens. `POST /api/v1/tokens` creates them; when `OZ_ADMIN_KEY` is configured the mint requires the matching `X-Admin-Key` header (dev mode stays open when unset). `auth_middleware` guards protected routes. Scoped tokens and named `kasir_` API keys (local mount, ADR-87) write grantable routes by permission key with no admin factor; see EXTENDING §5.
- **Sync plan gating** (ADR sync-plan-gating): with `OZ_ENFORCE_PLANS=1`, tenants on the `free` plan (or with no plan row) are refused with `403 {"error":"plan_required"}` on plan-gated routes; plans live in the `tenant_plans` table, are set via `PUT /api/v1/tenants/{tenant_id}/plan`, and are upgraded automatically by paid Stripe subscriptions via the webhook.
  > ⚠️ **The sync router this paragraph used to describe is not registered in this router.** `push`/`pull`/`status`/`snapshot`/`conflicts` are served by `apps/cloud-server` (`apps/cloud-server/src/routes/sync*.rs`); a `git grep -n plan_middleware -- crates/kasirmu-api/src` returns exactly one hit and it is a **doc comment** in `routes/plans.rs:36`. The middleware this line named does not exist under that spelling in the crate. Read the 403 behaviour against the cloud server, not this router. (Corrected 2026-10-19.)
- **Routes** (registered in `crates/kasirmu-api/src/lib.rs:340-474`; this is a sample, not the full list — the registration band runs from `let public = Router::new()` at :340 to the `Router::new().merge(public).merge(protected)` at :472-474, and the old `:302-393` / `:301-420` / `:301-428` citations stopped covering it as routes grew): <!-- dead-ref: ok: verified 2026-12-26; :340-474 is the route registration band (public router at :340, merge at :472-474) -->
  - Public: `GET /api/v1/health`
  - Admin (`X-Admin-Key` when `OZ_ADMIN_KEY` is set; open in dev): `POST /api/v1/tokens`, `PUT /api/v1/tenants/{tenant_id}/plan`
  - Protected (JWT): `GET/POST /api/v1/products`, `GET /api/v1/products/{sku}`, `PATCH /api/v1/products/{sku}/stock`, `GET /api/v1/categories`,
    plus terminals, settings, tax-rates, exchange-rates (+ `/latest`, `/latest/{from}/{to}`, `/{id}`), `/tenants/me/plan`, users,
    memos (`sync`/`active`/`{memo_id}/ack`), sales (+ `/{id}`, `/{id}/status`), and images (+ `:pack`, `:missing`, `/{hash16}`).
- **Tests**: integration/unit tests live in-crate (403 `#[test]`/`#[tokio::test]` attributes across 23 `*_tests.rs` files, re-derived 2026-12-21 with `git grep -c -E '#\[(tokio::)?test\]' -- crates/kasirmu-api`; the crate has no top-level `tests/` directory, so that count covers every test in it).

### kasirmu-cli
- **Responsibilities**: Command-line administration tool (`kasir` binary, `[[bin]] name` in `crates/kasirmu-cli/Cargo.toml:11`).
- **Subcommands** (via clap, `crates/kasirmu-cli/src/cli.rs:48`): `migrate`, `init-db`, `product`, `category`, <!-- dead-ref: ok: cites the Command enum at :48; the prose token on that line resolves earlier (verified 2026-12-21) -->
  `inventory`, `sale`, `customer`, `user`, `backup`, `restore`, `export`, `import`, `seed-demo`,
  `export-csv`, `credential-deltas`, `stock-variance`, `rekey` — read live from the `Command` enum, not from this page
  (this line listed three and called two of them stubs long after they were implemented).
- Uses `anyhow` for error propagation.

### kasirmu-lua, kasirmu-payment, and kasirmu-reporting (implemented)
These crates were originally scaffolded and are now fully implemented:

- **kasirmu-lua** — Embedded Lua scripting runtime built on [`mlua`](https://github.com/mlua-rs/mlua). Loads merchant plugins from `plugins/` (relative to the app data directory) and exposes business-rule hooks (`apply_discount`, `calc_line_tax`, `validate_order`). Sandboxed VM with per-invocation budgets (100 000 instructions and 250 ms per hook invocation, 2 s per script load; the abort is uncatchable via `pcall` — the VM stays poisoned until the outermost invocation unwinds), a 10 MiB memory cap, and a restricted global environment.
- **kasirmu-payment** — `PaymentProcessor` trait with Stripe, Square, QRIS/Midtrans, Paddle, and mock implementations. Supports authorize, capture, void, refund, and sale flows.
- **kasirmu-reporting** — Menu-engineering and margin reports plus CSV export, reached through `kasirmu-bridge/src/reports.rs` and both shells' `commands/reports.rs`. The daily-summary and Prometheus-`metrics` modules were **retired on 2026-09-30** (checklist C29): `metrics` was gated on a feature no dependent enabled, so it compiled in no production build, and `daily_summary` had zero external callers while duplicating the live `kasirmu_core::db::reports`.

### kasirmu-security (implemented)
- **Keyring trait** with three platform-native backends: Windows Credential Manager (`windows-sys`), macOS Keychain (`security-framework`), Linux Secret Service (`zbus`).
- **InMemoryKeyring** fallback for development/CI.
- **TlsConfig** — client cert + CA bundle loading, validation, builder API.
- **Mask** — card number masking for PCI-DSS safe display.

### kasirmu-logging
- `tracing` + `tracing-subscriber` with env-filter.
- Single `kasirmu_logging::init()` call wires up log sinks. Used by `apps/desktop-tauri` and `kasirmu-api`.
- JSON formatter available today (`init_json`). Syslog and Windows Event Log sinks are **not** planned — the unwired modules were deleted 2026-09-29 (C29 / D13).

### apps/desktop-tauri & apps/mobile-tauri (Tauri v2 Shells)
Each app crate has an identical command surface, wired through `platform-startup`:
- **Entry point**: `main.rs` → `lib.rs::run()`.
- **State**: `AppState` holds `Mutex<Connection>` (SQLite WAL mode), `Arc<DriverRegistry>`, `AppHandle`.
- **Commands**: the registered IPC surface is indexed by [`docs/guides/developer/api-reference.md`](./docs/guides/developer/api-reference.md), which owns the count — quote the number from there (the 505 figure that used to sit here counted registrations across 49 modules and was superseded by that file's audit of the registered surface).
- **Error**: `AppError` — tagged JSON with `{kind, message}`, `From` impls for `CoreError`, `HalError`, `tauri::Error`.

### platform/ (Platform Crates)
- **platform-core**: Shared DB schema, Store facade, migration runner for all platform crates.
- **platform-kernel**: Module lifecycle, dependency resolution by topological sort, and the event bus.
- **platform-startup**: Initialisation orchestration — DB setup, event-handler registration, audit logging, and HAL hardware registration (`register_hardware` → `apply_config`). (It does **not** run the kasirmu-core migrations — see the Migrations line above.)
- **platform-instance-guard**: The process-level single-instance guard both shells claim before the runtime opens, plus the disk-capacity check.
- **platform-sync**: Offline-first sync engine with `SyncTransport` (reqwest-based HTTP push/pull), conflict detection, retry logic.

> **Correction 2026-12-08 (codebase-docs P4).** The tree above and this list named
> four platform crates. There are five: `platform/instance-guard/` (workspace member
> `platform-instance-guard`) landed 2026-10-07 in `6c7780815`, and it earns its own
> crate because every other crate under `platform/` denies `unsafe_code` while a named
> Win32 mutex is FFI by definition. It is now in both places, and every component's
> own README is reachable from
> [`docs/architecture/codebase-map.md`](./docs/architecture/codebase-map.md). The
> module list (15) and the workspace count (44 packages: 20 crates, 15 modules,
> 5 platform dirs, `foundation`, 3 apps) were re-derived 2026-12-28 after the
> `modules-topology` extraction and are correct.

### modules/ (Business Modules)
15 modules wired via the event bus in `platform-startup`:
- **sales**, **inventory**, **crm**, **tax**, **settings**, **staff**, **reporting**, **terminal**, **currency**, **giftcards**, **kitchen**, **loyalty**, **promotions**, **purchasing**, **topology** (diagram envelope/template persistence, revision history, Apply recovery, terminal replication; session/permission doors stay in the bridge)
- Each module registers event handlers (e.g. `SaleCompleted` → stock decrement, audit log, report update).
- **Currency module** (`modules/currency`): Manages exchange rates, currency listings, and currency-format settings via `CurrencyRepository`. Provides `ExchangeRateRow`, `CurrencyDto`, `CurrencyError` (with `Platform`, `Db`, `Validation`, `NotFound` variants), and 15+ typed DB methods. All settings delegate to `platform_core::settings::Settings`. The original 15 `kasirmu-core` Store wrappers are `#[deprecated]` in favour of direct `CurrencyRepository` calls.

### ui/ (React Frontend)
- **Stack**: React 19 + TypeScript + Vite 8 + `@fluent/react` (i18n) + Vitest (testing).
- **Architecture rule**: Components never call `invoke()` directly — they go through `ui/src/api/` (or a documented infrastructure adapter). `scripts/verify/verify-architecture-boundaries.py` blocks new production direct calls and tracks existing exceptions in an expiring baseline.
- **i18n rule**: All user-visible strings use `@fluent/react`. No hardcoded English in JSX.
- **Types**: `ui/src/types/domain.ts` mirrors Rust types with branded TypeScript (CartId, LineId, Sku, Money). Pilot IPC DTOs are the exception: since 2026-12-25 (`8adefc812`) currency (+exchange-rates)/categories/audit/customers/products commands (42 desktop / 41 tablet) dispatch through each shell's `ipc_specta.rs` tauri-specta Builder ahead of the legacy `generate_handler!` list, with DTOs generated into `ui/src/api/generated/{desktop,tablet}.ts`, routed through `loggedInvoke`, re-exported by the domain wrappers in `ui/src/api/{currency,audit,customers,products}.ts`, and drift-gated by `verify-ipc-bindings.py`. The rest of `ui/src/api/*` remains hand-written.

---

## Build & Run Instructions
1. **Install Rust toolchain** (stable) and `cargo`.
2. **Install Node.js** (≥ 22) for the front‑end — `.nvmrc` and live CI workflows select **26**.
3. **Install Tauri prerequisites** — see [Tauri docs](https://tauri.app/v2/guides/) for platform‑specific SDKs.
4. **Bootstrap workspace**:
   ```bash
cargo build --workspace
cd ui && npm ci --no-audit --no-fund && cd ..  # uses pinned install-script approvals
cd apps/desktop-tauri && cargo tauri dev       # launches Tauri dev window — read the warning below first
   ```

   > ⚠️ **That last command fails at its own pre-dev step, and it is not your checkout.**
   > `apps/desktop-tauri/tauri.conf.json` sets `beforeDevCommand` to
   > `npm run dev --prefix ../ui`; from `apps/desktop-tauri` that prefix resolves to
   > `apps/ui`, which does not exist — while the same file's `frontendDist` is
   > `../../ui/dist`, two levels up from the same depth. `apps/mobile-tauri` carries the
   > same contradictory pair. Blank the hook and start Vite yourself:
   >
   > ```bash
   > # terminal 1 — from apps/desktop-tauri
   > npm run dev --prefix ../../ui
   >
   > # terminal 2 — from apps/desktop-tauri
   > cargo tauri dev --config '{"build":{"beforeDevCommand":""}}' --no-dev-server-wait
   > ```
   >
   > `--no-dev-server-wait` alone is **not** the answer — it stops the CLI waiting for Vite
   > but still runs `beforeDevCommand`, so it fails the same way. Proof of the ENOENT and the
   > only working form: [`docs/guides/developer/QUICKSTART.md`](./docs/guides/developer/QUICKSTART.md).

5. **Run on Android** — Use Tauri's Android mobile target (requires Android SDK). iOS/iPad is out for beta (ADR-79); see the revival guides under docs/guides/platform/.

---

## Extensibility
- New device drivers can be added under `crates/kasirmu-hal/src/drivers/` by implementing the relevant trait.
- Additional business logic can be scripted in Lua files placed in a `plugins/` directory under the app data dir — created at runtime, not present in the repo (`resolve_plugins_dir` at `apps/desktop-tauri/src/state.rs:1534`).
- Payment gateway integrations can be introduced as separate crates linked to `kasirmu-core`.
- New REST endpoints go in `crates/kasirmu-api/src/routes/` and are registered in `lib.rs`.
- See [MODULAR_APP_PLAN.md](./docs/records/superseded/MODULAR_APP_PLAN.md) for detailed execution roadmaps covering dynamic module lifecycle hot-reloading (`platform/kernel`), LAN peer-to-peer KDS sync, and Docker containerized cloud server deployments (`apps/cloud-server`).

---

## License & Commercial Governance
- **Proprietary & Confidential (`All Rights Reserved`)**: See [`LICENSE`](./LICENSE) for terms.
- No commercial deployment, redistribution, or modification is permitted without an executed commercial license agreement from kasir.mu Contributors.
- Internal developer contributions are governed under proprietary contributor agreements; all code strictly adheres to quality gates enforced at pre-commit and beyond (pre-commit, nine steps: LF normalization, bundle parity, FTL dedupe, migration column-type lint, PG drift guard, Go, FTL orphan lint, Rust format **check** over staged `.rs` files — added 2026-10-09, and Rust compile over affected crates — added 2026-12-14; pre-push/CI additionally run `cargo fmt --all -- --check` and clippy, and the workspace-wide fmt left pre-commit on 2026-09-13). The live list of gates is whatever [`docs/operations/ci-pipeline.md`](./docs/operations/ci-pipeline.md) and `scripts/gates.json` say — do not re-derive it from this sentence.

---

## Documentation Requirements

Every module must contain:
- `README.md` — Purpose, usage, configuration

Version history lives in the single root `CHANGELOG.md` (plus per-release
`CHANGELOG-0.0.XX.md` files under `docs/records/releases/`). A per-module
`CHANGELOG.md` was previously required here; 0 of 14 modules carried one and
no tooling reads them, so the rule was dropped by the 2026-09-23 documentation
audit rather than kept as a requirement nothing satisfies.

Every architectural change must create an Architecture Decision Record (ADR).
As of 2026-12-21 there are 87 ADRs in `docs/decisions/` (plus 2 archived) — re-derived this pass, 79 → 83 → 87 —
`ls docs/decisions/*.md | grep -v README | grep -v '\.status\.md$' | wc -l` → 87, where the
two `.status.md` sidecars are frontmatter mirrors and not ADRs. Key documents include:
```
docs/decisions/2026-01-15-module-system-design.md
docs/decisions/2026-02-01-event-bus-design.md
docs/decisions/2026-03-01-frontend-restructure.md
docs/decisions/2026-07-10-workspace-type-instance-design.md
docs/decisions/archived/2026-07-10-subscription-tier-entitlement.md
docs/decisions/2026-07-15-whitelabel-branding-system.md
docs/decisions/2026-07-18-kds-multi-layout-system.md
docs/decisions/2026-07-20-node-based-store-topology-builder.md
docs/decisions/2026-07-24-domain-module-extraction.md
docs/decisions/2026-07-24-react-only-decision.md
docs/decisions/2026-07-25-db-extraction-and-platform-split.md
```

For the full list see the `docs/decisions/` directory.

---

## Non-Negotiable Rules

1. No business logic in platform.
2. No business logic in integrations.
3. No direct module-to-module calls.
4. Events first.
5. SQLite first.
6. Offline first.
7. Module owns backend and frontend.
8. Shared code contains no business logic.
9. Every module is independently testable.
10. Documentation updated with every architecture change.

---

*This document is a living specification. Phase boundaries are guidelines,
not hard deadlines. Every PR should move the codebase closer to the target
architecture.*

> last audited 08-12-26 by docs-auditor

> status: ACCURATE (5 structural majors repaired 31-08-26) · Core Traits rewritten verbatim from foundation/src/contracts.rs (invented `Integration` removed, `DomainEvent` added); Platform Core Services trimmed to the 6 real services; permission delimiter corrected to `domain:action`; Event Flow invented names replaced with real handlers; ADR #43 and foundation/src/ corrected; counts verified accurate at the time (35 members / 13 crates / 14 modules / 61 ADRs — superseded 2026-09-18: 39 members / 17 crates / 14 modules / 71 ADRs). Minor backlog in the top audit comment (no dedicated HAL section; feature flows not shown).


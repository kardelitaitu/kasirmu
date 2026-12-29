<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Full re-audit; the 2026-07-22 marker (which carries the 31-08 correction) is retained as original evidence below. · Verified against the tree: every §Currently Owns path resolves (`crates/kasirmu-core/src/db/products.rs`, the three command files, `ui/src/features/products/` + `ui/src/features/inventory/`, `ui/src/api/products.ts`, `shared-ui/locales/{products,inventory}.ftl`); `modules/inventory/manifest.json` matches the README's manifest block verbatim (id/name/version/deps []/the three permissions) and also carries a `description` + `capabilities` the snippet omits by design; the three lifecycle hook log strings match the code character-for-character (lib.rs:94/103/111 — "validating configuration", "ready to manage products", "cleaning up"); the mirror layer the body describes is real and NOT the runtime path — `InventoryStockHandler` (`modules/inventory/src/handlers.rs:39`) appears in production only as an unsubscribed type (the handler census at `docs/records/superseded/handler-census-phase0.md` records "never registered in production"), `boundary_contract.rs` is present, and live CRUD still lives in `crates/kasirmu-core/src/db/products.rs`. · NOT re-measured: the DB behaviour of the kasirmu-core product path. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · all owned paths verified: crates/kasirmu-core/src/db/products.rs, apps/desktop-tauri/src/commands/{products,product_variants,categories}.rs, ui/src/features/{products,inventory}, ui/src/api/products.ts, shared-ui/locales/{products,inventory}.ftl; modules/inventory/manifest.json deps [] match; Module trait + Kernel::register/load_all/start_all match platform/kernel API · Status "Phase 2.3 POC" consistent with files still in original locations · RE-AUDITED 31-08 by docs-auditor: manifest.json re-verified (id inventory, v1.0.0, deps [], perms view/edit/adjust); boundary_contract.rs present; the crate now has a parity-tested mirror (repository.rs InventoryRepository, service.rs InventoryService, handlers.rs SaleCompleted stock-decrement) that is NOT the runtime path — on_load/on_start/on_stop are stubs (log + "future phases will…" comments), live CRUD still in crates/kasirmu-core/src/db/products.rs. FIXED: the Lifecycle section had copied those future-phase comments and presented them as current behaviour ("warms caches and verifies stock integrity", "flushes state") — corrected to describe the stubs; body notes the mirror layer; normalized footer]
-->

# Inventory Module

**Status:** Active (Phase 2.3 — Proof of Concept)

## Overview

The Inventory module owns the entire product and stock management vertical. It handles product CRUD, barcode lookup, product variants (size/colour/flavour), categories, stock adjustments, and inventory tracking.

## Module Info

| Field        | Value            |
|--------------|------------------|
| ID           | `inventory`      |
| Version      | `1.0.0`          |
| Dependencies | `[]`             |
| Permissions  | `inventory:view`, `inventory:edit`, `inventory:adjust` |

## Currently Owns

- **Backend** — Product CRUD, stock, variants, categories (`crates/kasirmu-core/src/db/products.rs`)
- **Commands** — Product and variant Tauri commands (`apps/desktop-tauri/src/commands/products.rs`, `apps/desktop-tauri/src/commands/product_variants.rs`, `apps/desktop-tauri/src/commands/categories.rs`)
- **Frontend** — Product screens (`ui/src/features/products/`), inventory adjustment (`ui/src/features/inventory/`)
- **API** — TypeScript API client (`ui/src/api/products.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/products.ftl`, `shared-ui/locales/inventory.ftl`)

In the current phase the runtime product/stock path still runs through the files above (notably `crates/kasirmu-core/src/db/products.rs`). The crate now also carries a parity-tested mirror — `repository.rs` (`InventoryRepository`), `service.rs` (`InventoryService`), and `handlers.rs` (a `SaleCompleted` stock-decrement handler) — pinned by `tests/boundary_contract.rs`, but these are **not yet wired into the runtime** (the lifecycle hooks below are stubs). The handler's contract, pinned by its tests even though it is not wired in: a blank, whitespace-padded, or control-bearing `sale_id` is refused outright, and a redelivered `SaleCompleted` deducts once — the first delivery receipts `inventory-handler:sale:<sale_id>:deduct` in `sync_applied_items` inside the deduction transaction, so a replay is a no-op, a refused sale leaves no receipt and can settle on retry, and the namespace never suppresses the sync applier's own `sale:<id>:deduct` arm. The canonical-location `stock_summary` update is part of that contract, not best-effort: if the bound canonical row cannot absorb the deduction without going negative (and the location has not opted into `allow_negative_stock`), the summary refusal refuses the whole deduction — inventory, summary, and replay receipt roll back together, and the same `sale_id` can settle once stock is transferred to the canonical location. A missing canonical row still updates zero rows, leaving a branch-only summary stale until rebuild. A subsequent phase will move the implementation fully into `modules/inventory/`.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are currently **stubs** — each logs a message and returns `Ok(())` without touching the database or event bus:

1. **`on_load`** — logs "validating configuration"; a future phase will register the `sale.completed` stock-decrement handler, validate tables, and pre-load caches
2. **`on_start`** — logs "ready to manage products"; a future phase will warm caches and verify stock integrity
3. **`on_stop`** — logs "cleaning up"; a future phase will flush pending writes and persist state

## Registration

Registered with the kernel during application setup:

```rust
use modules_inventory::InventoryModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(InventoryModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "inventory",
  "name": "Inventory",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["inventory:view", "inventory:edit", "inventory:adjust"]
}
```

## Re-verified 2026-12-29

Re-derived:

- Every path the Currently Owns list names still resolves, including the three command files
  and both locale files.
- The parity-tested mirror is still exactly as described: `InventoryRepository` and
  `InventoryService` plus a `SaleCompleted` handler, pinned by
  `modules/inventory/tests/boundary_contract.rs` — one of only three module crates that carry
  that contract file.
- The handler is real and still not wired into the runtime: `impl EventHandler<SaleCompleted>`
  for `InventoryStockHandler` at `modules/inventory/src/handlers.rs:348` is dead/test-only —
  constructed nowhere in production (its own comment says so); only `handlers_tests.rs` builds it.
- Its receipt names the sorted per-SKU quantity totals: an empty `SaleCompleted` refuses before receipting (leaving the `sale_id` free), a redelivery with the same per-SKU totals — reordered or re-split lines included — is a no-op replay, and different totals under one `sale_id` refuse rather than settle. A legacy plain receipt never matches, and neither does a pre-canonicalization ordered-lines receipt whose order or split differed, so redelivery against either refuses.
- `modules/inventory/manifest.json` still declares `dependencies: []` and the three
  permissions the table lists, and the lifecycle log strings still match the page's quotes.

NOT re-measured: the BOM-ingredient decrement path against a real recipe.

> last audited 29-12-26 by docs-auditor

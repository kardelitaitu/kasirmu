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

In the current phase the runtime product/stock path still runs through the files above (notably `crates/kasirmu-core/src/db/products.rs`). The crate also carries a parity-tested mirror — `repository.rs` (`InventoryRepository`) and `service.rs` (`InventoryService`) — pinned by `tests/boundary_contract.rs`, but these are **not yet wired into the runtime** (the lifecycle hooks below are stubs). The former `handlers.rs` `SaleCompleted` stock-decrement handler was removed 2026-12-30: it was dead/test-only (constructed nowhere in production, never subscribed) and wrote `inventory`/`stock_summary` directly, bypassing the canonical stock writer and its ADR-89 webhook capture; the real BOM-aware deduction runs inside the core checkout transaction. A census test (`no_module_writes_stock_outside_the_canonical_writer`) pins that no module writes stock outside the canonical writer. The mirror `get_product` likewise refuses a stored product `version` at `i64::MAX` (`Validation` on `version`) — the token can never advance, so an update increment would overflow and the delete tombstone would wrap below the last update; `i64::MAX-1` still reads. Pinned by `get_product_refuses_a_stored_version_at_the_i64_ceiling`. A subsequent phase will move the implementation fully into `modules/inventory/`. `product_dto.rs` is the exception — its `map_products_to_dtos`/`map_pwd_to_dto` are the live product-DTO doors behind the bridge and tablet product commands; an invalid price currency refuses `Validation` on `currency` (never relabelled USD, `INVENTORY-DTO-CURRENCY-FALLBACK-01`), a lowercase valid code canonicalises to uppercase, and one such product fails the whole list. The same doors refuse a negative or over-ceiling price (`Validation` on `price`; ceiling `foundation::money::MAX_MINOR_UNITS` = 1,000,000,000,000 minor units, boundary legitimate — "product price {n} exceeds the maximum of 1000000000000 minor units", pinned by `map_dto_refuses_an_over_ceiling_price_instead_of_laundering_it`); the mirror `get_product` likewise refuses an over-ceiling stored price on `price_minor`, pinned by `get_product_refuses_an_over_ceiling_stored_price` and a negative cost (`Validation` on `cost_minor`, reachable from a pre-fix/restored/imported row since the column has no CHECK) rather than forwarding either to the wire; zero price/cost stay legitimate, and one such product fails the whole list. The same doors refuse a non-finite or negative `popularity_score` (`Validation` on `popularity_score`, reachable from a restored/imported row since the column is an unconstrained REAL; infinity would serialize as JSON null); zero (cold start) stays legitimate and one such product fails the whole list. The same doors refuse an image slot outside 1..=5 or claimed twice (`Validation` on `images`, naming the offending slot, reachable from a restored/imported table rebuilt without the slot CHECK or a caller-constructed input) rather than forwarding an invisible or shadowed image; boundary slots 1 and 5 stay legitimate and one such product fails the whole list. The same doors refuse an image hash outside the 16-lowercase-hex `Hash16` grammar in any slot (`Validation` on `images`, hash never echoed; traversal-shaped, uppercase, truncated, overlong, or blank), reachable from a restored/imported `product_images` row (unconstrained TEXT, no CHECK) or caller-constructed input, rather than forwarding a hash consumers interpolate into `{hash}.webp` image paths/URLs; grammar-valid hashes map verbatim and one such product fails the whole list. Pinned by `map_dto_refuses_an_image_hash_outside_the_hash16_grammar`. The mirror `get_product` likewise refuses a stored non-NULL `products.image_hash` outside the same grammar (`Validation` on `image_hash`, hash never echoed; an absent NULL hash stays legitimate) rather than forwarding a hash consumers interpolate into `{hash}.webp` paths. Pinned by `get_product_refuses_a_stored_image_hash_outside_the_hash16_grammar`. The same doors refuse an `image_hash` mirror that disagrees with the slot-1 image assignment (`Validation` on `image_hash` — mirror naming a different primary, claiming a primary no slot-1 row backs, or missing for an assigned slot 1; reachable from a restored/imported row or caller-constructed input, since the only writer keeps both in one transaction), rather than showing one primary on the POS grid and another in detail; alternatives without a primary and no images at all stay legitimate, the hashes are never echoed in the refusal, and one such product fails the whole list. Pinned by `map_dto_refuses_an_image_hash_mirror_that_disagrees_with_slot_one`. The same doors refuse one tax rate assigned twice (`Validation` on `tax_rate_ids`, naming the rate, reachable from a restored/imported table rebuilt without the `product_taxes` primary key) rather than forwarding a catalog that would charge that tax twice; distinct assigned rates stay legitimate and one such product fails the whole list. Pinned by `map_dto_refuses_a_duplicate_tax_rate_assignment`. The same doors refuse a tax rate assigned under a blank, padded, control-bearing, or invisible-only id (`Validation` on `tax_rate_ids`, id never echoed, reachable from a restored/imported `product_taxes` rebuilt without its FK) rather than forwarding a catalog whose assigned tax cannot resolve and would silently fall through to the category/default rate; one such product fails the whole list. Pinned by `map_dto_refuses_a_noncanonical_tax_rate_assignment`. The mirror `InventoryRepository::get_product` likewise refuses a stored negative price (`Validation` on `price_minor`, "price must be non-negative, got {price}") and a stored negative cost by field name — including from a restored/imported table rebuilt without the `CHECK (price_minor >= 0)`; zero price (free item) stays legitimate. The batch door `map_products_to_dtos` also refuses a list carrying two products under one id (`Validation` on `id` — "multiple products share id {id}; refusing to forward an ambiguous catalog") or one SKU under two ids (`Validation` on `sku`), checked before any tax read: a restored/imported table rebuilt without the primary key / tenant-SKU uniqueness, or a caller-constructed list, must not forward an ambiguous catalog identity whose displayed price can differ from the one checkout resolves. Distinct identities, even sharing a display name, stay legitimate. One present barcode under two ids likewise refuses (`Validation` on `barcode` — the stored `uq_products_barcode` uniqueness a rebuilt table lost; an absent barcode shared by many products stays legitimate), checked before any tax read. Pinned by `map_products_to_dtos_refuses_duplicate_product_identity` and `map_products_to_dtos_refuses_duplicate_barcode_identity`. The projection doors likewise refuse an over-ceiling stored cost (`Validation` on `cost_minor`; same `MAX_MINOR_UNITS` ceiling, boundary legitimate — no write door applies it to cost and the column has no CHECK, so a crafted/restored row could freeze an `i64::MAX` cost into `sale_lines.cost_minor` and overflow COGS/margin sums). Pinned by `map_dto_refuses_an_over_ceiling_cost_instead_of_laundering_it` and `get_product_refuses_an_over_ceiling_stored_cost`. The same doors refuse a blank, overlong, or control-bearing stored product name (an ESC byte is a printer command and a newline forges a receipt line, value never echoed; non-ASCII letters and interior plain space stay legitimate; pinned by `map_dto_refuses_a_control_bearing_product_name` and `get_product_refuses_a_control_bearing_stored_name`) (`Validation` on `name` — "product name must not be empty", or over 255 chars "product name must not exceed 255 characters, got {n}"; chars, not bytes, boundary legitimate, reachable from a restored/imported row since `products.name` is unconstrained TEXT with no CHECK, though every write door already refuses both shapes) rather than forwarding a sellable but unidentifiable tile/receipt line; the mirror `get_product` refuses the same shapes, and one such product fails the whole list. Pinned by `map_dto_refuses_a_blank_or_overlong_product_name` and `get_product_refuses_a_blank_or_overlong_stored_name`. The same DTO doors and the mirror `get_product` refuse a stored SKU over 50 chars (`Validation` on `sku`, chars not bytes, boundary legitimate, SKU never echoed) rather than forwarding a sellable identity every other terminal's snapshot door refuses; one such product fails the whole list. Pinned by `map_dto_refuses_an_overlong_product_sku` and `get_product_refuses_an_overlong_stored_sku`. The mirror `get_product` likewise refuses a control-bearing stored barcode (`Validation` on `barcode`, "stored barcode must not contain control characters") instead of reading it as absent — a whitespace-only barcode still reads absent and a padded one still trims. Pinned by `get_product_refuses_a_control_bearing_stored_barcode`. Product DTO projection likewise refuses a blank, padded, or control-bearing stored product `id` (`Validation` on `id`; interior space legitimate). Pinned by `map_dto_refuses_a_noncanonical_product_id`. Both projection doors refuse a blank, padded, control-bearing, or invisible-only `category_id`/`default_supplier_id` reference (`Validation` naming the field, stored value never echoed) rather than forwarding a sellable product whose category tax/KDS routing and supplier silently resolve to nothing; absent references and legacy interior-space spellings stay legitimate, and a visible character beside format characters stays a real, byte-exact reference. Pinned by `get_product_refuses_noncanonical_stored_reference_ids` and `product_dto_refuses_noncanonical_reference_ids`. Both DTO doors also refuse a `category_id` whose joined category name disagrees — one present, the other absent (`Validation` on `category`) — rather than forwarding an entry whose displayed category and charged category tax diverge; linked and unlinked products map. Pinned by `map_dto_refuses_a_category_id_and_name_that_disagree`. The mirror `get_product` id match likewise pins `COLLATE BINARY`, so a rebuilt/restored table declaring `COLLATE NOCASE`/`RTRIM` cannot resolve a case-variant spelling or stored padded id — price included — that the exact spelling alone may name. Pinned by `get_product_exact_match_ignores_column_collation`. Both doors likewise refuse an invisible-only product `id`, SKU, or present barcode (`Validation` on `id`/`sku`/`barcode`, value never echoed) — format characters are neither whitespace nor controls, so such an identity renders blank and visually duplicates every other invisible-only spelling; a visible character beside format characters stays a real, byte-exact identity, and an absent barcode is not an identity. Pinned by `map_dto_refuses_invisible_only_id_sku_and_barcode` and `get_product_refuses_invisible_only_id_sku_and_barcode`. The DTO doors also refuse an invisible-only product `name` and a joined category name that is blank, control-bearing, or invisible-only (`Validation` on `name`/`category`, value never echoed), and the mirror `get_product` refuses an invisible-only stored name the same way — a blank-rendering tile/receipt line or displayed category must not forward under a charged `category_id`; the category-name guard is DTO-only, since the mirror returns no joined name. Pinned by `map_dto_refuses_invisible_only_name_and_blank_or_control_category_name` and `get_product_refuses_invisible_only_stored_name`.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are currently **stubs** — each logs a message and returns `Ok(())` without touching the database or event bus:

1. **`on_load`** — logs "validating configuration"; a future phase will validate tables and pre-load caches (sale stock deduction stays in the core checkout transaction, not a handler)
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

## Re-verified 2026-12-30

Re-derived:

- Every path the Currently Owns list names still resolves, including the three command files
  and both locale files.
- The parity-tested mirror is `InventoryRepository` and `InventoryService`, pinned by
  `modules/inventory/tests/boundary_contract.rs` — one of only three module crates that carry
  that contract file.
- The dead `InventoryStockHandler` (`handlers.rs`, formerly dead/test-only and constructed
  nowhere in production) was removed with its tests and its handler-classification entry;
  no production code subscribed it, and its direct `inventory`/`stock_summary` writes
  bypassed the canonical stock writer and ADR-89 `stock.changed` capture. The writer
  census now pins that no module writes stock outside the canonical writer.
- `modules/inventory/manifest.json` still declares `dependencies: []` and the three
  permissions the table lists, and the lifecycle log strings still match the page's quotes.

NOT re-measured: the BOM-ingredient decrement path against a real recipe (it lives in the
core checkout transaction, not this crate).

> re-verified 30-12-26 with the dead-handler removal

Both product doors (DTO projection `map_pwd_to_dto` and mirror `get_product`) likewise refuse a control-bearing `brand`, `rack_location`, or `unit` (`Validation` on the field, value never echoed) — single-line display text a restored/imported or sync-pulled row could forge with an ESC or newline; `notes` is free text and stays unguarded, and absent/ordinary values read fine. Pinned by `map_dto_refuses_control_bearing_brand_rack_location_and_unit` and `get_product_refuses_control_bearing_stored_brand_rack_location_and_unit`.

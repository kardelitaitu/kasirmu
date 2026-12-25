# Audit stamps relocated from `docs/decisions/2026-07-18-multi-location-inventory.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 18
area: inventory
title: ADR #18: Multi-Location Inventory — Workspace-Bound Stock Locations for Wholesale & Retail
status: Implemented (2026-07-19)
---
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · This is one of the largest ADRs in the directory (now 1,700 lines) so the pass was scoped to its schema and symbol claims plus its path inventory, the same proportion the 2026-09-29 stamp recorded. · REPAIRED: the §Related list and the §Rename-cascade runbook are written in the pre-rebrand spelling throughout — `crates/oz-core/...` for what is now `kasirmu-core`, `apps/desktop-client/...` for a directory that does not exist, and numbered migration files (`035_workspaces.sql`, `060_workspace_instances.sql`, `081_multi_location_inventory.sql`) for a series retired into `crates/kasirmu-core/migrations/20260813_init.sql`. Both now carry a dated correction note; neither was rewritten, because a decision record's as-built file map is evidence and the note says where the files went. · VERIFIED STILL TRUE AND LOAD-BEARING: this ADR establishes the stock-location model everything else builds on, and the model is intact at HEAD — `inventory_locations`, `stock_summary` (composite PK), `stock_movements`, `workspace_inventory_locations`, `inventory_transactions`, `stock_thresholds` and the location-scoped `purchase_orders` columns all resolve in the base schema; `adjust_stock_at_location_with_reason` is live at `crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:190`; the canonical default location UUID `01926b3a-…-001` returns 54 hits under `crates/kasirmu-core`; `resolve_primary_location`/`resolve_all_locations`/`resolve_location_chain_for_sku`/`get_default_location_id` are all in `crates/kasirmu-core/src/location_resolver.rs` (plus their test module); `InventoryStockHandler` is at `modules/inventory/src/handlers.rs`; `rebuild_stock_summary` is live. The §13 finding 1 (migration-number attribution: "079" for a rename that shipped later) is carried exactly as the prior stamp left it — the series is retired, so the number is a historical label, not a pointer, and "correcting" it would be a cosmetic edit to a record. · The §COR-13 appendix (fixed 2026-10-04) and its absent-transaction-type pin sit below §Related; they are a separate later addendum, not part of this ADR's decision, and are correct as written. · Status checker reports no drift. · NOT re-measured: the ~1,000 lines of normative design prose and the §13 finding-by-finding review, which describe intent and history rather than present code state. -->

STAMP MERGED INTO THIS ONE (2026-10-11) — superseded body kept verbatim:

> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the prior pass's one finding is confirmed. The 2026-07-26 stamp recorded F1: §13 cites "079_workspace_types_rename.sql" and attributes the per-location index to 079, but 079 is actually `079_inventory_location_id.sql` — the workspace rename cascade shipped as 091 and the index as 080. That is a migration-number attribution error in the body, left exactly as written: the numbered series has since been retired wholesale in favour of date-stamped files folded into `crates/kasirmu-core/migrations/20260813_init.sql`, so "correcting" 079 to 091 inside a record of a series that no longer exists would be a cosmetic fix to a historical document. The finding is preserved here instead, which is more useful than a repaired number. · THE SCHEMA THIS ADR ESTABLISHES IS INTACT AND LOAD-BEARING. `adjust_stock_at_location_with_reason` is live, now in `crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs` after the `products.rs` split — the same reorganisation that has invalidated path references in three other documents audited in this campaign. `InventoryStockHandler` is at `modules/inventory/src/handlers.rs`, `rebuild_stock_summary` moved with the other ledger helpers into `db/products_stock_adjust/ledger.rs`, and the `stock_summary` composite primary key, `stock_movements.location_id`, `workspace_inventory_locations`, `inventory_transactions`, `stock_thresholds` and the location-scoped `purchase_orders` columns are all present in the base schema. This ADR is the origin of the stock-location model that ADR-19, the topology phase records and the warehouse spec all build on, so its accuracy matters more than most. · At 1,652 lines it is one of the largest ADRs in the directory; the audit was scoped to its schema and symbol claims rather than a line-by-line read, which is the right proportion at that size. · Status checker reports no drift. Prior stamp retained; stacked footer collapsed.

> last audited 11-10-26 by docs-auditor

## 2026-12-25 — re-derived, Implemented confirmed

Schema/model verified load-bearing. Dead UI/API refs successor-mapped,
correction note itself corrected (consolidated inventory.rs), handler
deregistered-not-removed, transit expiry const 24 manual-only, rename
cascade eight sites, nonexistent clippy lint named, ADR-20 number fixed.
FIFO-vs-most-recent refund order contradiction flagged for owner ruling,
not relabelled. Dead-ref count method-dependent (18 unique/23 occurrences
by backtick-path existence); prior 21 not reproduced.

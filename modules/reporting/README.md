<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (2 minor) · Supersedes the 2026-10-08 stamp (kept verbatim below with the 2026-07-22 marker). · REPAIRED: the §Lifecycle hook-message list was the only inaccuracy — it claimed `on_start` logs "ready for reporting" and `on_stop` logs "cleaning up"; the code logs `"reporting module: on_start — ready"` and `"reporting module: on_stop — shutting down"` (`modules/reporting/src/lib.rs:105-111`). Both strings now match. The first line already carried the correct `:130` registration coordinate. · VERIFIED AND LEFT ALONE: the MSL-11 removal story is exact — `SaleCompletedReporter` survives only in explanatory comments (`modules/reporting/src/handlers.rs`, `platform/startup/src/startup_tests.rs:631`), `platform/startup/src/lib.rs:157` registers only `ReportingModule`, `handlers.rs` is a deliberately handler-free module, and the aggregates it describes really do live in `crates/kasirmu-core/src/db/reports`. Manifest deps `[inventory, sales]` + perms match `modules/reporting/manifest.json`. · NOT re-measured: the DB behaviour of `daily_revenue`/`weekly_revenue`/`monthly_revenue` (REP-03/REP-04). -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Supersedes the 2026-07-22 marker below, kept verbatim. Repaired: the §Lifecycle note said `on_load` "does not register the `SaleCompletedReporter` (that wiring lives in platform/startup)". `SaleCompletedReporter` no longer exists anywhere in the tree — MSL-11 removed it (only explanatory comments remain, e.g. modules/reporting/src/handlers.rs:3 and platform/startup/src/startup_tests.rs:535) — and `platform/startup` registers only `ReportingModule` (platform/startup/src/lib.rs:157). The sentence implied wiring that is merely absent from this module rather than removed entirely. Corrected. · Repaired against branch 0.0.41.]

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · behavioral claim verified: SaleCompletedReporter (modules/reporting/src/handlers.rs:25) subscribes to sale.completed and creates+inserts into report_sales table (handlers.rs:38/70); ReportingModule implements Module and registers handler in on_load; modules/reporting/manifest.json deps [inventory, sales] match; Kernel::register/load_all/start_all match platform/kernel API · RE-AUDITED 2026-08-31 by docs-auditor: manifest deps [inventory,sales] + perms [reports:view,reports:export] and SaleCompletedReporter (handlers.rs:32) re-confirmed against current HEAD; three post-08-09 commits (767eb0d0 audit, a8c3d9a9 MSL-4/7, bf1ff807 MSL-8) are enhancements not contradictions — MSL-8 made the report_sales insert idempotent (replayed sale.completed logged+skipped), consistent with the README's "inserts a row per completed sale". OPEN (not a doc drift): refunded sales remain in report revenue since no refund event exists — product decision to confirm; README is module-scope and correctly silent · RE-AUDITED 31-08 (cont) by docs-auditor: CORRECTED the 07-22 "registers handler in on_load" claim — on_load is a lifecycle stub (lib.rs:74-77, logs only); the SaleCompletedReporter is actually constructed+subscribed in platform/startup/src/lib.rs:165 (same pattern as loyalty's handler). Body Event Handlers + Lifecycle updated to say so; the module's own doc comment (lib.rs:45 "Registers the SaleCompletedReporter") is similarly imprecise — code-side, left for the author -- > · REPAIRED 2026-09-26 by DSH: MSL-11 removed the `SaleCompletedReporter` subscription and its `report_sales` projection (no reader in the tree); the aggregate queries it claimed to serve live in `kasirmu_core::db::reports`. Body Overview + Event Handlers rewritten accordingly. The earlier stamps' `SaleCompletedReporter` claims (07-22, 08-31) describe code that no longer exists]
-->

# Reporting Module

**Status:** Lifecycle stub — registered shell with no domain surface; aggregates live in `kasirmu_core::db::reports`

## Overview

The reporting module is a registered shell only: it has no domain surface,
no event handlers, and no report queries or exports of its own.

It owns no event handlers. It previously subscribed `SaleCompletedReporter` to
`sale.completed` to maintain a `report_sales` projection; that table had **no
reader anywhere in the tree** (no Rust, UI, or export path selected from it),
while the handler paid a lazy `CREATE TABLE IF NOT EXISTS` plus an unbounded
append on every completed sale and discarded `event.store_id`, losing store
attribution in multi-store mode. The projection was removed (MSL-11).

The aggregates it was meant to serve are computed directly from the live tables
by `kasirmu_core::db::reports` — `daily_revenue`/`weekly_revenue`/
`monthly_revenue` group by currency, apply the store's UTC offset (REP-03), and
join refunds `FULL OUTER` so a refund-only day still produces a row (REP-04).

## Module Info

| Field        | Value                  |
|--------------|------------------------|
| ID           | `reporting`            |
| Version      | `1.0.0`                |
| Dependencies | `inventory`, `sales`   |
| Permissions  | `reports:view`, `reports:export` |

## Event Handlers

None. The `sale.completed` subscription and its `report_sales` projection were
removed with MSL-11 (see Overview). `modules/reporting/src/handlers.rs` is kept
at the same path as a record of why; it is not wired into the crate
(`lib.rs` declares no `mod handlers`), so nothing in it compiles.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are **stubs** — each logs and returns `Ok(())`. There is no sale-completed reporter to register: `SaleCompletedReporter` was **removed** by MSL-11, and `platform/startup` now registers only `ReportingModule` (`platform/startup/src/lib.rs:157`):

1. **`on_load`** — logs "reporting module: on_load — validating configuration"
2. **`on_start`** — logs "reporting module: on_start — ready"
3. **`on_stop`** — logs "reporting module: on_stop — shutting down"

## Registration

Registered with the kernel during application setup, alongside its
`inventory` and `sales` dependencies: both must also be registered or
dependency resolution refuses to load reporting. Reporting's own
registration is:

```rust
use modules_reporting::ReportingModule;

kernel.register(Box::new(ReportingModule::new()))?;
```

## Manifest

```json
{
  "id": "reporting",
  "name": "Reporting",
  "version": "1.0.0",
  "description": "Reporting module shell: registered vertical with no event handlers; sales, inventory, and financial aggregates are computed directly from the live tables by kasirmu_core::db::reports.",
  "dependencies": [
    "inventory",
    "sales"
  ],
  "permissions": [
    "reports:view",
    "reports:export"
  ],
  "capabilities": [
    "read:inventory",
    "read:sales"
  ]
}
```

## Re-verified 2026-12-09

Nothing on this page had drifted. The MSL-11 removal it describes is complete in both
directions — the handler is gone from the tree, and the aggregates it claimed to serve are
computed from the live tables.

- `ReportingModule` is still registered at `platform/startup/src/lib.rs:157`, and it is the
  only reporting subscription site.
- `modules/reporting/src/handlers.rs` is still an intentionally empty module: doc comments
  only, no `subscribe` call, no handler type.
- The replacement really does exist and really does the three things the page credits it with:
  `daily_revenue` at `crates/kasirmu-core/src/db/reports/revenue.rs:252`, with the
  `FULL OUTER` sales/refunds join at `crates/kasirmu-core/src/db/reports/revenue.rs:101`.
- `SaleCompletedReporter` no longer appears anywhere outside dated records.

NOT re-measured: the report exports the page's opening sentence mentions.

> last audited 09-12-26 by docs-auditor

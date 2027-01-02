<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) ·
     Re-audit opened by a gate-scope change: `check-cite-lines.py` now grades crate and module
     READMEs, so this page's citations are graded for the first time.
     · MINOR, the only defect found: the §Registration citation was unanchored. The coordinate
     `platform/startup/src/lib.rs:156` is CORRECT (`k.register(Box::new(modules_sales::SalesModule::new()))?`),
     but the line's only backticked tokens were `platform_startup::init_module_system` and
     `apps/desktop-tauri/src/lib.rs`, so the checker graded :129 against `init_module_system`,
     which lives at :122 — a false DRIFTED. Fixed by naming the registered symbol on the line.
     This is the third time this campaign has hit the same shape: a correct number graded against
     a neighbour's symbol, which reads as a stale citation and is not one.
     · VERIFIED AND LEFT ALONE: the three lifecycle hooks are still stubs with the exact log
     strings quoted (`modules/sales/src/lib.rs:87-108`, the `on_load`/`on_start`/`on_stop` stubs); `repository.rs`/`service.rs` and
     `tests/boundary_contract.rs` all exist; every §Currently Owns path resolves; manifest.json
     matches the Module Info table row for row (version 1.0.0, deps `[inventory]`, three
     permissions); registration is genuinely in `init_module_system`, called from
     `apps/desktop-tauri/src/app_setup.rs:247`.
     · NOT re-measured: the runtime behaviour of the mirror, and whether the stub hooks ever fire
     in a live shell. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Full re-audit; the 2026-07-22-31-08 marker is retained as original evidence below. · REPAIRED: §Registration said modules are registered "during `AppState::new()`". They are registered in `platform_startup::init_module_system` (`platform/startup/src/lib.rs:156` for this module), called from `apps/desktop-tauri/src/lib.rs:270`, not from `AppState::new()` — corrected, matching the sibling module READMEs' "during application setup". · VERIFIED AND LEFT ALONE: every owned path resolves; the manifest block matches `modules/sales/manifest.json` (deps `[inventory]`, perms `sales:void`/`sales:refund`/`reports:view`) ; the three lifecycle hooks are stubs and their log strings match lib.rs exactly; the PROMO-3 (promotion engine in checkout), COR-7 (`attemptId` → per-split `idempotency_key` replay guard) and LOY-03 (loyalty reversal inside the refund transaction) behaviours are all present in the tree; the `SalesRepository`/`SalesService` mirror is test-only and pinned by `boundary_contract.rs`, real but not the runtime path. · NOT re-measured: the sale-pipeline DB behaviour.  dead-ref: ok: superseded stamp quotes this coordinate without its symbol; the anchored form is in the body below. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · all owned paths verified: crates/kasirmu-core/src/db/sales.rs, apps/desktop-tauri/src/commands/pos.rs, ui/src/features/sales, ui/src/api/sales.ts, shared-ui/locales/sales.ftl; modules/sales/manifest.json deps [inventory] match; Module trait + Kernel::register/load_all/start_all match platform/kernel API · Status "Phase 2.2 POC" consistent with files still in original locations · RE-AUDITED 31-08 (cont) by docs-auditor: manifest deps [inventory] + perms re-verified; boundary_contract.rs present; the crate has a parity-tested SalesRepository/SalesService mirror NOT wired into runtime (live pipeline still in crates/kasirmu-core/src/db/sales.rs). FIXED: Lifecycle claimed on_load 'checks dependencies' and on_start 'Initializes state' — both are "future phases" comments (lib.rs:85-108 are stubs); corrected to describe the stubs. Overview PROMO-3/COR-7/LOY-03 checkout behaviours re-confirmed; normalized footer]
-->

# Sales Module

**Status:** Active (Phase 2.2 — Proof of Concept)

## Overview

The Sales module is the core point-of-sale vertical. It owns the entire sale pipeline: cart management, checkout (promotions applied via the `kasirmu-core` promotion engine — PROMO-3; submissions replay-guarded by a client `attemptId` → per-split `idempotency_key` — COR-7, desktop), payment processing, sales history, void/refund (loyalty points reversed inside the refund transaction — LOY-03), held orders, and end-of-day reports.

## Module Info

| Field        | Value        |
|--------------|--------------|
| ID           | `sales`      |
| Version      | `1.0.0`      |
| Dependencies | `[inventory]` |
| Permissions  | `sales:void`, `sales:refund`, `reports:view` |

## Currently Owns

- **POS helpers** — pure helpers behind the bridge POS doors (`modules/sales/src/pos_helpers.rs`, moved from `kasirmu-bridge` 2026-12-28; the bridge keeps the session-scoped doors, DTOs and wrappers). Stock-route target selection (`runtime_stock_target_instances`) skips absent, non-string, blank, padded, interior-whitespace, or control-bearing targets (the `foundation::identity::classify_identity` gate, as on the kitchen runtime-plan seats; skipped, never trimmed), so a garbled route never shadows a later real warehouse route or faults checkout on a verbatim-mismatched instance id — a padded-only plan is the no-routing path. Pinned by `runtime_stock_targets_skip_padded_and_control_targets`; distinct targets keep runtime-plan (allocation-priority) order. The lines-based promotion preview (`build_preview_cart`) refuses a blank SKU and a control-bearing SKU (after end-trimming) as `Invalid` — `"sku must not contain control characters"` — instead of panicking in `Sku::new`; a padded real SKU previews under its trimmed identity. Tender-state stamping (`stamp_tender_states`, behind both checkout doors) treats a blank optional tender field as absent, not explicit: an empty or whitespace-only `gateway_status`, `gateway_reference`, or `gateway_response` is cleared before the ADR-64 state is derived, so a blank status derives like a missing one (cash `settled`, deferred `pending`, electronic `unconfirmed` unless a real reference/response corroborates it as `confirmed`) instead of rolling the settlement back at the `payments.gateway_status` CHECK or corroborating an unconfirmed tender. A non-blank explicit state keeps its meaning and is never re-derived, including `failed` and including a value the CHECK will refuse, but its spelling is canonicalized trimmed/lowercased like the method (` Settled ` → `settled`, `FAILED` → `failed`, ` Bogus ` → `bogus`, still CHECK-refused) so a padded/cased ADR-64 spelling does not roll the settlement back at the payment INSERT. Pinned by `stamp_tender_states_blank_fields_are_absent_not_explicit` and `stamp_tender_states_canonicalizes_padded_explicit_gateway_status`. A non-blank `gateway_reference` is trimmed (never lowercased — it is an identity, not vocabulary; case and interior spacing stay) before settlement, so a padded credit customer name stamps to the spelling the credit-ceiling sum matches by exact reference equality and a padded gift-card number to the spelling redemption trims to. Pinned by `stamp_tender_states_trims_padded_gateway_reference`. Both method stamps canonicalize spelling: `PaymentKind::stamped_method` trims and lowercases the header rail (non-split), and `stamp_tender_states` rewrites each split's `method` trimmed/lowercased before deriving its state, so a padded ` Pay_Later ` stores as `pay_later`, derives `pending`, and raises the deferred receivable rather than settling as an unconfirmed electronic tender. Pinned by `stamp_tender_states_canonicalizes_padded_method_names`.
- **Backend** — Sales CRUD and business logic (`crates/kasirmu-core/src/db/sales.rs`)
- **Commands** — POS pipeline Tauri commands (`apps/desktop-tauri/src/commands/pos.rs`)
- **Frontend** — Sale screens (`ui/src/features/sales/`)
- **API** — TypeScript API client (`ui/src/api/sales.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/sales.ftl`)

In the current phase the runtime sale pipeline still runs through the files above (notably `crates/kasirmu-core/src/db/sales.rs`). The pure POS helpers in `pos_helpers.rs` are wired into the runtime behind the bridge doors. The crate also carries a parity-tested mirror — `repository.rs` (`SalesRepository`) and `service.rs` (`SalesService`) — pinned by `tests/boundary_contract.rs`, but these are **not yet wired into the runtime** (the lifecycle hooks below are stubs). A subsequent phase will move the implementation fully into `modules/sales/`. The mirror's `create_sale_tx` refuses, before any row is written, the money `validate_sale_charges` refuses (ceiling, discount range, tip/service/tender/unit-price sign, base-conversion coherence), non-positive line quantities, duplicate line ids (`Validation` on `id`), duplicate or non-positive line positions (`Validation` on `line_position`; distinct positions with gaps stay legal), a line `sku` that is not the trimmed, non-empty, control-free spelling the cart producer carries (`Validation` on `sku`; interior whitespace stays legitimate — stock deduction and the report snapshot joins match the stored SKU verbatim against `products.sku`, so a blank, padded, or control-bearing SKU would sell goods whose stock never decrements; pinned by `create_sale_tx_refuses_sku_the_cart_producer_cannot_carry`), a present non-empty line `modifiers_json` that does not decode as the KDS fanout's `Vec<KdsModifier>` (`Validation` on `modifiers_json` — "line {id} modifiers_json is unreadable: {e}"; `None`/empty stay the legacy no-modifiers shapes, so a paid sale can never persist a blob whose kitchen ticket cannot be created; pinned by `create_sale_tx_refuses_modifiers_json_the_kds_fanout_cannot_read`), and header money that disagrees with the lines — `subtotal` must equal the checked sum of line totals and `tax_total` the checked sum of line tax, refusing `Validation` on `subtotal`/`tax_total` respectively (overflow refuses on the same fields; an unstamped hand-built sale with subtotal 0 against real lines refuses here) — and a header `total` above `subtotal + tax_total + tip_minor + service_charge_minor` refuses `Validation` on `total` before any row is written — a total no non-negative discount explains (`total == subtotal + tax - discount + tip + service`); exactly at that sum (zero discount, exclusive tax) and below it (discount residual and/or inclusive tax) stay legitimate — so even a caller that commits after the error leaves no orphan header or partial lines. The stated `discount_percent` must also be granted by the total: the residual (`subtotal + tax_total + tip_minor + service_charge_minor − total`) must cover at least `ceil(subtotal × discount_percent / 100)` — the ceiling, because the cart producer complement-truncates — refusing `Validation` on `discount_percent` before any row is written; inclusive tax and any further fixed/promotion reduction only widen the residual and stay legitimate, as do the exact-complement boundary and a 100% discount with its zero total. Pinned by `create_sale_tx_refuses_discount_percent_the_total_never_granted`. A line total that does not divide by its quantity also refuses `Validation` on `line_total` before any row is written — the producer stores an effective (possibly overridden) unit price times `qty`, and reward pricing recovers that unit price as `line_total / qty`, so an indivisible total would truncate the derived price; equality with `unit_price * qty` is not required, since `unit_price` keeps the catalog price under an override while the total carries the charged one. Pinned by `create_sale_tx_refuses_line_total_that_does_not_divide_by_qty`; this guard is mirror-only, the runtime settlement doors have no equivalent yet. The mirror's `SalesService::process_checkout` likewise refuses an empty cart (`Validation` on `cart`, matching the bridge checkout door) before writing anything; a zero-total cart with lines (comped items) stays legitimate. It also refuses a deferred tender (`open_bill` / `pay_later` / `credit`, judged on the trimmed/lowercased stamp) with `Validation` on `payment_method` before writing anything: this door takes no customer and writes no payment or receivable row, so completing one would persist a kasbon debt nobody owed, where the runtime settlement door raises the receivable in the sale transaction. Pinned by `process_checkout_refuses_deferred_tender_it_cannot_raise_receivable_for`. It likewise refuses a `gift_card` tender (`Validation` on `payment_method`, judged on the same canonical stamp): gift-card value is debited from a named card inside the runtime settlement transaction (ADR-82), and this door takes no card number and writes no payment or redemption row, so completing one would hand over the goods while the card kept its full balance to spend again. Pinned by `process_checkout_refuses_gift_card_tender_it_cannot_debit`. The mirror's `process_checkout` likewise stamps the trimmed/lowercased canonical `payment_method` and refuses a blank, control-bearing, or reserved `split` spelling (`Validation` on `payment_method`), and `create_sale_tx` refuses a present `payment_method` that is not that canonical stamp (`None` stays the legacy no-method shape; canonical custom rails and the `split` marker stay legitimate) — the shift drawer buckets match the stamp verbatim, so a padded/cased spelling would file a cash sale under other tender. Pinned by `process_checkout_stamps_canonical_payment_method_and_refuses_unusable` and `create_sale_tx_refuses_non_canonical_payment_method`. The mirror's `process_checkout` also stamps the persisted header `subtotal` as the checked sum of line totals (overflow refuses `Validation` on `subtotal` before anything is written), matching the foundation header contract; it previously persisted subtotal 0 against a real total. The mirror's `get_sale` read is likewise fail-closed on stored line currency: a `sale_lines.currency` that is unparseable or disagrees with the sale header refuses as `Validation` on `currency` rather than re-denominating the line money into the header currency at par; matching line currencies read back unchanged. The POS price doors also refuse an over-ceiling unit price (`PosHelperError::Invalid`, ceiling `foundation::money::MAX_MINOR_UNITS` = 1,000,000,000,000 minor units, boundary legitimate — "unit price {n} exceeds the maximum of 1000000000000 minor units"): a stored catalog price above the ceiling (plain, priced variant, or parent fallback) refuses in `catalog_unit_price` instead of reading back as sellable truth, an over-ceiling override refuses in `run_override_line_price_unchecked` with the persisted cart unmoved, and an over-ceiling preview line refuses in `build_preview_cart`. Pinned by `price_doors_refuse_over_ceiling_unit_price`. The wire doors refuse it too: `line_unit_price` (add-line) and `shortfall_line_unit_price` (shortfall reconstruction) refuse an over-ceiling wire unit price `PosHelperError::Invalid` at their shared resolver, so it can neither persist into the active cart nor rebuild a basket settlement must refuse; the boundary stays legitimate. The same helper canonicalises the SKU first: a padded catalog SKU resolves to the catalog price (so the override-privilege check applies), a blank/control SKU refuses `Invalid` instead of reading as free-text, and a padded unknown SKU still reads as no catalog price; it backs the add-line override check and checkout as well as shortfall reconstruction. Pinned by `catalog_unit_price_resolves_padded_sku_and_refuses_unusable_sku`. The stored side resolves the same way: an unpriced variant whose stored `parent_sku` is padded still inherits the parent catalog price, and a blank or control-bearing stored `parent_sku` refuses `Invalid` instead of reading as free-text exempt from the override privilege; a priced variant and a genuinely unknown parent are unaffected. Pinned by `catalog_unit_price_resolves_padded_stored_parent_sku`. A present sale-line `serial_number` must be the trimmed, non-empty, control-free spelling a serial lookup matches, and one serial may appear on only one line — duplicates refuse `Validation` on `serial_number` instead of recording one physical unit sold twice. Pinned by `create_sale_tx_refuses_duplicate_or_noncanonical_serial_number`.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are currently **stubs** — each logs a message and returns `Ok(())`; none touch the database or event bus yet:

1. **`on_load`** — logs "validating configuration" (a future phase will register event handlers, validate tables, and check the `inventory` dependency)
2. **`on_start`** — logs "ready to process sales" (a future phase will spawn the sync watcher and initialize in-memory state)
3. **`on_stop`** — logs "cleaning up" (a future phase will flush pending writes and cancel background tasks)

## Registration

Registered with the kernel during module-system initialization (`platform_startup::init_module_system`, called from `apps/desktop-tauri/src/lib.rs`). This module's own registration is the `k.register(Box::new(modules_sales::SalesModule::new()))?` call at `platform/startup/src/lib.rs:156`:

```rust
use modules_sales::SalesModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(SalesModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "sales",
  "name": "Sales",
  "version": "1.0.0",
  "dependencies": ["inventory"],
  "permissions": ["sales:void", "sales:refund", "reports:view"]
}
```

> last audited 09-12-26 by docs-auditor

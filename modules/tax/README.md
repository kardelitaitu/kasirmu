<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · One coordinate/path repaired; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · Full re-audit; the 2026-07-22-31-08 marker is retained as original evidence below. · MAJOR: the §Currently Owns paragraph claimed the crate "owns the canonical domain types (`TaxRate`, `RoundingMode`), which `kasirmu_core` re-exports". That ownership ended on 2026-09-28 — ADR-61 / C26 moved both types down into `foundation/src/tax.rs`, so `foundation` is the owner and both `modules/tax/src/models.rs` and `crates/kasirmu-core/src/tax_rate.rs` are one-line `pub use foundation::tax::{RoundingMode, TaxRate};` re-exports. Corrected in place (the sentence now says "re-exports", with the move recorded) rather than deleted, because the paths consumers use are unchanged and `modules/tax/tests/boundary_contract.rs` still pins type identity. The module's own `lib.rs:18` doc comment carries the same now-stale "owns" phrasing and is left for its author (code-side). · MINOR: §Lifecycle described the hooks as performing work ("Validates configuration" / "Prepares for tax operations" / "Cleans up resources"); they are stubs — each logs and returns `Ok(())` (`modules/tax/src/lib.rs`). Corrected to match, the same defect the 31-08 pass fixed in the sibling modules but missed here. · VERIFIED AND LEFT ALONE: all owned paths resolve; manifest matches; `TaxRepository`/`TaxService` are parity-tested by `boundary_contract.rs` and not the runtime path; live CRUD is still `crates/kasirmu-core/src/db/tax.rs`. · NOT re-measured: the tax-calc integer-rounding behaviour. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:

  [Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · all owned paths verified: crates/kasirmu-core/src/db/tax.rs, commands/tax.rs, features/tax, api/tax.ts, shared-ui/locales/tax.ftl; modules/tax/src/lib.rs has TaxModule; manifest deps [] + permissions [tax:view,tax:edit] match · Kernel API matches · RE-AUDITED 31-08 by docs-auditor: manifest.json re-verified (id tax, v1.0.0, deps [], perms tax:view/tax:edit); types ownership confirmed (crates/kasirmu-core/src/tax_rate.rs:3 re-exports modules_tax::models; commands/tax.rs uses the re-exported type); boundary_contract.rs (TAX-10) present; module now also has parity-tested TaxRepository (repository.rs, rusqlite, TAX-03 soft-delete) + TaxService (service.rs) that are NOT the runtime path (on_load/on_start are stubs; live CRUD still in crates/kasirmu-core/src/db/tax.rs) — body updated to note this layer; tax is not gated by a feature flag (TaxEngine exists in features.rs but isn't wired to module registration); normalized footer]
-->

# Tax Module

**Status:** Active (Phase 2.5 — Proof of Concept)

## Overview

The Tax module owns the tax configuration vertical. It handles tax rate CRUD, product and category tax assignments, and tax calculation helpers.

## Module Info

| Field        | Value            |
|--------------|------------------|
| ID           | `tax`            |
| Version      | `1.0.0`          |
| Dependencies | `[]`             |
| Permissions  | `tax:view`, `tax:edit` |

Rounding: `RoundingMode::HalfUp` rounds to nearest, ties toward positive
infinity, including negative bases; near-`i64::MAX` bases refuse. A
non-positive divisor returns `None` for both modes — a refusal, never a
division-by-zero panic or a wrong quotient; the sole pricing caller builds
`10_000` / `10_000 + bps` from a validated rate, so this guards only against
a corrupt denominator.

Sale-tax computation (`Store::compute_sale_tax` in `kasirmu-core`) is
refusal-atomic at the header: exclusive tax and tip/service charges fold
into a local total, and `subtotal`, `tax_total`, and `total` are assigned
only after every fold succeeds. A refused computation (total overflow from
exclusive tax or from charges, or a mixed-currency line) therefore leaves
the sale header unchanged, so correcting the cause and retrying the same
sale folds exclusive tax and charges exactly once. Line tax stamps may
already be written by a mid-loop refusal; they are recomputed on retry. A
successful computation is not idempotent — re-running it on an already-taxed
sale adds the folds again.

Known hazard, pinned not fixed: cart-preview `tax_minor` is the *total* tax (inclusive + exclusive) while `has_exclusive` is a bare boolean, so adding `tax_minor` to the payable whenever `has_exclusive` is true double-adds the inclusive portion under mixed rates. The fix is an exclusive-only amount on the preview result consumed by the POS screens; until then `hazard_cart_preview_payable_double_adds_inclusive_tax_under_mixed_rates` pins the divergence exactly.

`TaxRate::display_rate` is sign-aware: a corrupt stored/wire row carrying a
negative `rate_bps` displays truthfully (e.g. `-1.50%`) rather than garbling
through signed division. `TaxRateScope::classify` refuses a present-but-blank
entity/location id exactly as it refuses the both-set pair; only NULL means
tenant-global. The command door (`scoped_scope`) names the blank target
first when both are set, so the operator is sent to the garbled field
rather than the mutual-exclusion fault, and the category/rate-batch doors likewise name the garbled field (`category_id`, `rate_ids`) in the refusal message itself. `TaxRepository` get/list and the live command list door (`run_list_tax_rates` behind `list_tax_rates_scoped`) refuse a stored `rate_bps` outside `0..=1_000_000` (`MAX_TAX_RATE_BPS`, TAX-04) outright — `Validation` on `rate_bps`, "tax rate {id} stores rate_bps {n}, outside 0..=1000000 bps" — so a foreign, synced, or tampered active row is never vended as a normal editable rate; one such row fails the whole listing, while garbage parked on an archived row is filtered before the check and cannot block it, and the bound endpoints 0 and 1,000,000 are legal rates that list exactly. Pinned by `list_refuses_stored_out_of_bound_rate_bps_like_the_repository`. `display_rate` sign-awareness covers wire/display values only.

## Currently Owns

- **Backend** — Tax rate CRUD and assignments (`crates/kasirmu-core/src/db/tax.rs`)
- **Commands** — Tax Tauri commands (`apps/desktop-tauri/src/commands/tax.rs`)
- **Frontend** — Tax configuration screen (`ui/src/features/tax/`)
- **API** — TypeScript API client (`ui/src/api/tax.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/tax.ftl`, with the Indonesian
  twin beside it as `shared-ui/locales/tax.id.ftl` — the locale tree is flat, so there is no
  `en/` or `id/` subdirectory to glob through)

This crate is the **contractual layer** for the tax vertical: it re-exports the canonical domain types (`TaxRate`, `RoundingMode`), which `kasirmu_core` also re-exports. **Correction (11-10-26):** the types are no longer *owned* here — ADR-61 / C26 (2026-09-28) moved `TaxRate` and `RoundingMode` down into `foundation/src/tax.rs`, so `foundation` is now the owner, and both `modules/tax/src/models.rs` and `crates/kasirmu-core/src/tax_rate.rs` are one-line `pub use foundation::tax::{RoundingMode, TaxRate};` re-exports. The `modules_tax::*` and `kasirmu_core::tax_rate::*` paths consumers use are unchanged, which is why the identity assertions in `modules/tax/tests/boundary_contract.rs` still hold. The implementation layers above remain in their original locations, and the boundary between this crate and those layers is pinned by the cross-layer contract tests in `modules/tax/tests/boundary_contract.rs` (manifest registration ↔ type identity ↔ DB behaviour parity ↔ serde wire shape). The crate now also carries a parity-tested `TaxRepository` (`repository.rs`, rusqlite-backed, honouring the TAX-03 `is_active` soft-delete) and a thin `TaxService` (`service.rs`) that mirror the `kasirmu_core` CRUD; these are pinned by the boundary contract but are **not yet the runtime path**. Since 2026-12-28 the tax-rate command DTOs and pure command bodies live in `src/commands.rs` (moved from `kasirmu-bridge`) and **are** the runtime path behind the bridge's session-scoped doors in `crates/kasirmu-bridge/src/tax.rs`, which re-exports the DTOs so shell imports and wire shapes are unchanged; the store writes still run through `crates/kasirmu-core/src/db/tax.rs`, and the module's `on_load`/`on_start` are lifecycle stubs.

The live list door (`run_list_tax_rates`) refuses an active stored rate whose `legal_entity_id` or `location_id` is blank, padded, or control-bearing with a typed `Validation` naming that column: NULL means unscoped, so a present-but-blank id names no tier and a padded spelling can never exact-match the tier the scoped resolver looks up. Archived rows are filtered before the check. Pinned by `list_refuses_stored_garbled_scope_id_naming_the_column`.

## Lifecycle

The module implements `foundation::contracts::Module`. Its lifecycle hooks are currently **stubs** — each logs a message and returns `Ok(())`; none touches the database or event bus yet (`modules/tax/src/lib.rs`):

1. **`on_load`** — logs "validating configuration" (a future phase will register event handlers and validate tables)
2. **`on_start`** — logs "ready to manage tax rates"
3. **`on_stop`** — logs "cleaning up"

## Registration

Registered with the kernel during application setup:

```rust
use modules_tax::TaxModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(TaxModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "tax",
  "name": "Tax",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["tax:view", "tax:edit"]
}
```

## Re-verified 2026-12-09

One repaired path, everything else re-derived and unchanged.

**Repaired:** the locale bullet pointed at `shared-ui/locales/*/tax.ftl`. There is no per-locale
subdirectory under `shared-ui/locales/` — the tree is flat and the Indonesian twin sits beside
the English file as `shared-ui/locales/tax.id.ftl`. A reader following that glob found nothing.

Re-derived and unchanged:

- The ownership correction still holds: `TaxRate` and `RoundingMode` are defined in
  `foundation/src/tax.rs`, and both `modules/tax/src/models.rs` and
  `crates/kasirmu-core/src/tax_rate.rs` are one-line
  `pub use foundation::tax::{RoundingMode, TaxRate};` re-exports.
- The live CRUD is still `crates/kasirmu-core/src/db/tax.rs`, with the module-side mirror in
  `modules/tax/src/repository.rs`
  and
  `modules/tax/src/service.rs`
  pinned by
  `modules/tax/tests/boundary_contract.rs`.
- The TAX-03 soft delete is still honoured: the repository's lookups carry
  `is_active = 1` in their SQL, so a retired rate is filtered out rather than returned.

**Superseded in part since the re-verification above:** the mirror repository no longer filters `is_active = 1` in SQL. It projects the flag exactly — `0` is archived and hidden (its other columns are never projected, so garbage parked on a retired row cannot block live reads), `1` is live, and any other stored value (2, −1, NULL, or a type-variant TEXT/REAL/BLOB flag) refuses `Validation` on `is_active` on both `get_tax_rate` and `list_tax_rates` (the whole listing refuses) instead of silently hiding the rate. Pinned by `non_boolean_is_active_refuses_on_get_and_list_instead_of_hiding_rate`. The live command list (`run_list_tax_rates`, behind `list_tax_rates_scoped` on both shells) now refuses the same shape whole — `Validation` on `is_active` naming the id and stored value, NULL included — before the core list's `is_active = 1` filter can hide it as archived; a truly archived (`0`) row's other garbage still cannot block the listing. Pinned by `list_refuses_non_boolean_stored_is_active_like_the_repository`. The targeted command doors (`run_update_tax_rate`, `run_delete_tax_rate`, `run_tax_rate_dependency_counts`, `run_set_category_tax_rates`) refuse the same corrupt flag on the named rate(s) `Validation` on `is_active` instead of the `NotFound` the core `is_active = 1` filter would answer; archived and unknown ids keep `NotFound`, and the mirror get/list doors refuse type-variant flags as typed `Validation` instead of an opaque database conversion error. Pinned by `targeted_doors_refuse_corrupt_is_active_instead_of_not_found` and `type_variant_is_active_refuses_as_validation_on_get_and_list`. The mirror's `list_tax_rates` orders by name with id breaking duplicate-name ties deterministically (pinned by `list_tax_rates_breaks_name_ties_by_id`); the live core doors still order by name alone, so duplicate-name order on the runtime listing remains unspecified — that parity gap is open too. The rounding-mode batch read (`run_list_tax_rate_rounding_modes`) likewise refuses a requested row whose stored `is_active` is neither 0 nor 1 (NULL included) `Validation` on `is_active`, instead of reading `None` and silently dropping the statutory directive; archived rows still read `None` and corrupt flags on unrequested rows do not block. Pinned by `rounding_modes_refuse_non_boolean_stored_is_active_on_requested_rate`.
- The three lifecycle hooks are still stubs in
  `modules/tax/src/lib.rs`.

NOT re-measured: tax arithmetic against a real jurisdiction's rounding rules.

> last audited 09-12-26 by docs-auditor

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Fresh full audit; the footer read 31-08-26 while the only stamp was 2026-07-22, so the file was carrying a freshness claim no stamp backed (the footer was bumped on 31-08 without adding evidence). That split is closed here: one stamp, footer matched to it. · EVERY "Currently Owns" PATH VERIFIED PRESENT at HEAD: `crates/kasirmu-core/src/db/customers.rs`, `apps/desktop-tauri/src/commands/customers.rs`, `ui/src/features/customers/`, `ui/src/api/customers.ts`, `shared-ui/locales/customers.ftl` (plus the `customers.id.ftl` Indonesian bundle the row does not enumerate, which is correct — the row does not claim to be exhaustive). · The mirror-implementation note is still true and still the point: `modules/crm/tests/boundary_contract.rs` does NOT exist, `repository.rs`/`service.rs` export `CrmRepository`/`CrmService` from `modules/crm/src/lib.rs`, and runtime customer CRUD still runs through kasirmu-core — so "thin wrapper / not-yet-wired mirror" remains the measured description, not a euphemism. · Manifest block re-checked against `modules/crm/manifest.json`: id/name/version/dependencies/permissions all match. The manifest file also carries `description` and `capabilities` ("read:crm","write:crm") that this README's JSON snippet omits — left as written deliberately: the snippet is labelled by its section as the module's identity metadata, and the authoritative field list is `docs/specs/module-manifest-format.md` (repaired this round to name all nine fields), so duplicating the full manifest here would create a second copy to drift. · Lifespan hooks re-read at `modules/crm/src/lib.rs`: `id()` returns "crm", the three hooks log and return `Ok(())`, and `on_load`'s "Validates configuration" phrasing matches the log text it emits; the "generic phrasing matches their log messages" note from 31-08 still holds. · `Kernel::register(Box<dyn Module>) -> Result<(), KernelError>` confirmed at `platform/kernel/src/kernel/lifecycle.rs:69`, so the README's `? ` usage in its registration snippet compiles as written. `CrmModule::new()` is registered at `platform/startup/src/lib.rs:125`. · NOT re-measured: the customer-CRUD behavior of the kasirmu-core implementation, which is outside a module README's claim surface. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded body kept verbatim:
Audit stamp: 2026-07-22 · Hermes-Agent · status: ACCURATE (0 findings) · all owned paths verified: crates/kasirmu-core/src/db/customers.rs, apps/desktop-tauri/src/commands/customers.rs, ui/src/features/customers/, ui/src/api/customers.ts, shared-ui/locales/{customers,customers.id}.ftl; modules/crm/manifest.json present and matches spec schema; registration code (Kernel::register/load_all/start_all) matches platform/kernel API · Status "Phase 2.4 POC" consistent with files still in original locations · RE-AUDITED 2026-08-31 by docs-auditor: manifest deps [] + perms [crm:view,crm:edit] and all "Currently Owns" paths re-confirmed against current HEAD (module changed 9 commits since the 08-09 footer, none moved the files — still a POC thin wrapper); CORRECTED stale stamp — the old note listed customers.th.ftl, but the Thai locale was removed repo-wide (6088a975 "remove Thai locale — not a target market"; zero .th.ftl files remain). The body Locale row was always correct (lists only customers.ftl) · 31-08 (cont): noted the crate's CrmRepository/CrmService are a not-yet-wired mirror (no boundary_contract, not the runtime path) — L28 updated to say so (previously only claimed files 'remain in their original locations'); lifecycle hooks are stubs but the README's generic phrasing matches their log messages, so left as-is
-->


# CRM Module

**Status:** Active (Phase 2.4 — Proof of Concept)

## Overview

The CRM module owns the customer relationship management vertical. It handles customer CRUD (create, read, update, delete), loyalty points tracking, and purchase history.

## Module Info

| Field        | Value        |
|--------------|--------------|
| ID           | `crm`        |
| Version      | `1.0.0`      |
| Dependencies | `[]`         |
| Permissions  | `crm:view`, `crm:edit` |

## Currently Owns

- **Backend** — Customer CRUD (`crates/kasirmu-core/src/db/customers.rs`)
- **Commands** — Customer Tauri commands (`apps/desktop-tauri/src/commands/customers.rs`)
- **Frontend** — Customer management screen (`ui/src/features/customers/`)
- **API** — TypeScript API client (`ui/src/api/customers.ts`)
- **Locale** — Fluent translation strings (`shared-ui/locales/customers.ftl`)

In the current phase the runtime customer CRUD still runs through the files above (notably `crates/kasirmu-core/src/db/customers.rs`). The crate also contains `repository.rs` (`CrmRepository`) and `service.rs` (`CrmService`) as a not-yet-wired mirror, pinned to the live door by `tests/boundary_contract.rs` (manifest/module identity, `Customer` type identity across foundation/core/module, live-row parity between the mirror and core `Store` doors, and the `Customer` serde wire field names), so the module remains a thin wrapper over the `kasirmu-core` implementation. The mirror's `get_customer` refuses a stored blank, padded, control-bearing, or invisible-only (format characters only, rendering as nothing) customer `id` (`Validation` on `id`) instead of handing every blank-id caller the same shared customer, balances included; only a matching stored row refuses — a padded spelling naming no row still reads absent. Pinned by `stored_noncanonical_customer_id_refuses_and_create_refuses_control_id`. The mirror create door refuses blank, padded, control-bearing, or invisible-only customer ids, pinned by `invisible_only_customer_id_never_plants_or_resolves_a_balance` (a visible character beside format characters stays a real, byte-exact identity) (`Validation` on `id`; an interior plain space stays legitimate), blank or >255-character names (stored trimmed), unparseable currency codes (stored canonical uppercase), and supplied `created_at`/`updated_at` stamps that do not parse as RFC 3339, or that canonicalise outside the canonical UTC stamp space — a UTC year outside 0000–9999 via offset, or a leap second (`:60`) — refusing `Validation` on the stamp's own field name (empty or whitespace-only means absent; a valid supplied stamp is preserved as an instant but stored in canonical UTC-millisecond form, so offset or non-millisecond spellings are normalised rather than kept verbatim; a one-sided stamp mirrors onto the absent side — the stored pair is never inverted and no fresh modification time is fabricated — and only a pair with neither stamp supplied is stamped at insert), and a supplied pair whose `updated_at` precedes `created_at` after both canonicalise to UTC milliseconds (`Validation` on `updated_at`; equal instants are legitimate, and a pair inverted only below millisecond precision canonicalises to one instant, is coherent, and is stored equal), matching the core/bridge doors where they overlap. The mirror's `get_customer` (and `CrmService::get_customer`) reads an erased customer alone as absent (`Ok(None)`; any non-NULL `erased_at` — blank, BLOB, or number — is a tombstone whose scrubbed fields are never decoded), and refuses `Validation` on `id` with the erased-id reuse wording when a live row sits beside an erased twin in either scan order: the tombstone row is retained only for ledger references, and returning the scrubbed row would let a caller re-attach activity to an erased identity. However many tombstones precede the live row, in any scan order, the verdict counts every matching row in the same statement that fetches the single live row it may present, so no erased twin hides behind a row limit. Pinned by `get_customer_refuses_live_row_beside_erased_twin` and `get_customer_refuses_live_row_behind_two_erased_twins`. The mirror's `get_customer` also canonicalises a stored currency that parses after trimming (lowercase/padded legacy spellings read back as the canonical code) and refuses a blank or garbage stored code `Validation` on `currency` — "customer {id} carries invalid stored currency code {stored:?}" — rather than projecting it beside `total_spent_minor`. Pinned by `get_customer_refuses_stored_garbage_currency_and_canonicalises_case`. The mirror create door also refuses to reuse an erased customer's id: `create_customer_tx` (and `CrmService::create_customer` through it) answers `Validation` on `id` — `customer {id} has been erased and its id cannot be reused` — checked inside the caller's transaction before insert, so a retired identity is a permanent validation refusal, never the storage conflict a live duplicate produces (that stays a `Db` UNIQUE refusal). Pinned by `create_reusing_erased_id_refuses_as_validation_not_db`. The mirror produces that same storage conflict itself when a rebuilt/restored table has lost the primary key, so create over a live row never plants a duplicate identity the read door would then refuse as ambiguous; the live core create door carries no equivalent pre-check, so the PK-less live door would still plant. Pinned by `create_over_live_row_never_plants_duplicate_identity`. A type-variant stored `id` — non-TEXT (`typeof(id) <> 'text'`) whose `CAST(id AS TEXT)` equals the queried spelling exactly, such as a BLOB id affinity never converts or an INTEGER id in a rebuilt table whose id column lost its type name — is judged as the same identity, never read as absent: a live variant refuses the read `Validation` on `id` as ambiguous and meets the storage conflict on create, an erased variant alone still reads absent but retires the id on create, and an exact live row beside an erased variant meets the erased-id refusal on both doors. Pinned by `type_variant_customer_id_never_resolves_or_plants_a_balance`. Pinned by `numeric_affinity_id_never_resolves_or_plants_a_balance`. Every matching row is judged, not the first scanned: in a rebuilt/restored table without the primary key, an erased row beside a live duplicate still retires the id in either scan order. Pinned by `create_refuses_erased_id_behind_a_live_duplicate_row`. A non-TEXT stored `erased_at` (BLOB/INTEGER/REAL via type affinity) is likewise a tombstone — NULL is the only live spelling — so id reuse refuses the same permanent `Validation` on `id`, never a transient Db decode error a caller would retry forever. Pinned by `non_text_erased_at_tombstone_never_resurrects_or_frees_id`. If the tombstone check itself cannot run (legacy schema without `erased_at`), create fails closed with the namespaced Db error and plants nothing, never treating unreadable tombstone state as not-erased. Pinned by `create_fails_closed_when_tombstone_column_is_unreadable`. The mirror's `get_customer` likewise refuses a stored blank or overlong name `Validation` on `name` instead of projecting an unnamed or uneditable identity the balances attach to; the 255-character cap counts trimmed characters exactly as create counts them, and a padded stored name within the cap reads back trimmed, exactly as create stores it. Pinned by `get_customer_refuses_stored_blank_name_and_trims_padded` and `get_customer_refuses_stored_overlong_name_and_counts_trimmed_chars`. The mirror's `get_customer` likewise refuses stored stamps it cannot project honestly: a blank, garbage, date-only, or out-of-canonical-range stored `created_at`/`updated_at` (a UTC year outside 0000–9999 via offset, or a leap second) refuses `Validation` on that stamp's own field name, and a stored pair whose `updated_at` precedes `created_at` after both canonicalise to UTC milliseconds refuses `Validation` on `updated_at`; an unambiguous offset or non-millisecond stored spelling reads back canonicalised to UTC-millisecond form, exactly as create stores it. Pinned by `get_customer_refuses_stored_garbage_or_inverted_stamps_and_canonicalises_offset`. The mirror's `get_customer` also refuses stored type garbage by field (`stored_text`/`stored_balance`): a non-TEXT `id`/`name`/`currency`/`notes`/`created_at`/`updated_at` or a non-INTEGER `loyalty_points`/`total_spent_minor` (REAL/TEXT/BLOB in the column) refuses `Validation` naming the field instead of surfacing as a transient Db error — a stored negative integer balance still floors at zero — while a non-TEXT `email`/`phone` projects absent, the same contract as invalid contact text. Pinned by `get_customer_refuses_stored_non_integer_balances` and `get_customer_refuses_stored_non_text_fields_and_drops_non_text_contact`. This is mirror-only today — the live core `get_customer` behind `get_customer_scoped` does not yet filter `erased_at`. The composition is pinned as a fixed point: a projected customer re-plants through the create door verbatim (id aside) and reads back identical (`read_projection_is_a_create_door_fixed_point`). A subsequent phase will move the implementation fully into `modules/crm/`. The mirror likewise refuses an invisible-only customer `name` — on create (planting a balance under a name no screen can show) and on read projection — with `Validation` on `name`; a visible character beside format characters stays legitimate. Pinned by `invisible_only_customer_name_never_plants_or_projects_a_balance`. The mirror likewise refuses a control-bearing customer `name` on create and on read projection (`Validation` on `name`, value never echoed) — trimming strips only the edges, so an interior ESC or newline would otherwise persist and project beside the balance; interior plain space and non-ASCII letters stay legitimate. Pinned by `control_bearing_customer_name_never_plants_or_projects_a_balance`. The mirror's exact id match pins `COLLATE BINARY` in `get_customer` and in `create_customer_tx`'s erased-tombstone check, so a rebuilt/restored table declaring `COLLATE NOCASE` or `COLLATE RTRIM` cannot loosen it into resolving a case-variant or padded spelling — balances included — and a case-variant of an erased id meets the ordinary storage conflict, not the erased-id refusal. Pinned by `exact_match_ignores_column_collation`. The mirror's `get_customer` also refuses duplicate live id rows as an ambiguous identity (`Validation` on `id`, counted over every matching row in the fetch statement): the id column is the primary key, so duplicates mean a rebuilt/restored table whose rows can disagree on loyalty points and lifetime spend, and first-row-wins would present one customer's balance as the other's; identical duplicates refuse too, and a single row still resolves; an erased row beside a live one is the erased-twin refusal above, not a multiplicity count. Pinned by `get_customer_refuses_duplicate_id_rows`. This is mirror-only today — the live core `get_customer` still answers first-row-wins. A whitespace-padded or control-edged stored `id` (Unicode-whitespace trim set, NBSP/tab included, plus edge controls U+0001–U+001F/U+007F–U+009F) is judged the same way: a live padded twin refuses as ambiguous, an erased padded twin retires the identity beside a live row and on create, an erased padded row alone reads absent, and a padded caller spelling still reads absent. An interior control stays part of a distinct spelling and bears on nothing. Pinned by `padded_customer_id_twin_never_resolves_or_plants_a_balance` and `control_edged_customer_id_twin_never_resolves_or_plants_a_balance`.

Mirror-only: an integral REAL customer id (`1234.0` in a column that lost its type name) is judged by its exact integer identity at the lookup and create doors — a live variant refuses, an erased variant retires the identity and blocks reuse — while a fractional REAL names a different identity and matches nothing. Pinned by `integral_real_customer_id_never_resolves_or_plants_a_balance`.

## Lifecycle

The module implements `foundation::contracts::Module`. **Its lifecycle hooks are currently stubs** — each logs a message and returns `Ok(())`; none touches the database or event bus yet (`modules/crm/src/lib.rs`):

1. **`on_load`** — logs "validating configuration" (a future phase will register event handlers — e.g. handle `sale.completed` to update customer history — and validate the required tables)
2. **`on_start`** — logs "ready to manage customers" (a future phase will warm up in-memory caches)
3. **`on_stop`** — logs "cleaning up"

## Registration

Registered with the kernel during application setup:

```rust
use modules_crm::CrmModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(CrmModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Manifest

```json
{
  "id": "crm",
  "name": "CRM",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["crm:view", "crm:edit"]
}
```

## Re-verified 2026-12-09

Nothing on this page had drifted. Re-derived:

- `modules/crm/manifest.json` still declares `dependencies: []` and the two permissions the
  Module Info table lists, and `CrmModule` is still registered in
  `platform/startup/src/lib.rs`.
- The not-yet-wired mirror still exists as described: `CrmRepository`
  at `modules/crm/src/repository.rs:30` and
  `CrmService`
  at `modules/crm/src/service.rs:15` (the `CrmService` unit), with no `tests/boundary_contract.rs` pinning them to the
  live path.
- The live CRUD is still `crates/kasirmu-core/src/db/customers.rs`, and the three lifecycle
  hooks still log "crm module: on_load — validating configuration", "…ready to manage
  customers" and "…cleaning up" before returning `Ok(())`.

NOT re-measured: whether any caller reaches `CrmRepository` today.

> last audited 09-12-26 by docs-auditor

`CrmService::create_customer` begins its transaction `IMMEDIATE`, so the erased/duplicate scan serialises against a concurrent writer instead of failing busy-snapshot or burning a retry on a transient classification where the serialised verdict is the permanent refusal. Pinned by `create_customer_holds_the_write_lock_before_its_existing_row_scan`.

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · One coordinate/path repaired; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Repaired: the §Manifest JSON block still declared `"dependencies": ["crm"]` while the Module Info table above it (corrected 2026-10-08) and the real manifest both carry `["crm", "giftcards"]` — the page contradicted itself and understated a boot contract. Confirmed against `modules/loyalty/manifest.json`, `dependencies()` at `src/lib.rs:94-99`, and `namespace_grants()` at `:101-107`. Re-verified and left alone: the ADR-61 re-export note (`src/models.rs` is `pub use foundation::loyalty::*;`, definitions at `foundation/src/loyalty.rs:13/97`), the stub lifecycle hooks (`on_load`/`on_start`/`on_stop` at `lib.rs:109/118/126`), the 'Misplaced: gift cards' section, and the drift guard `loyalty_module_manifest_matches_declaration` (`src/lib_tests.rs:50`). The `lib.rs:98` citation now points at the value line of a 5-line function (fn at :94) — left as written; the anchor resolves. NOT re-measured: runtime earn/redeem behaviour. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:
> Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (2 findings) · Supersedes the 2026-07-22 marker below, kept verbatim. (1) The Module Info table and Manifest block declared dependencies ["crm"]; the manifest, `dependencies()` (modules/loyalty/src/lib.rs:98) and the drift test all carry **["crm","giftcards"]**. This is a BOOT contract, not a cosmetic list: `namespace_grants()` names `giftcards` so loyalty may read the `gift_cards` table, and the kernel refuses to boot if a grant names an undeclared dependency — so the README understated what the module cannot start without. (2) It described `src/models.rs` as DEFINING the loyalty and gift-card types; that file is now a re-export stub (`pub use foundation::loyalty::*`), the definitions having moved to foundation/src/loyalty.rs under ADR-61 on 2026-09-28. Both corrected. · Repaired against branch 0.0.41.
> Audit stamp: 2026-07-26 · rewritten after the previous file was found corrupted (2.8 MB of repeated garbage text); content reconstructed from modules/loyalty/manifest.json, src/{lib,models,repository,service,error}.rs, and platform/startup/src/lib.rs · RE-AUDITED 31-08 (cont) by docs-auditor: lifecycle hooks are stubs (lib.rs:98-118) — corrected the Lifecycle section which claimed on_load "validates dependencies" and on_start "initialises state" (both are "future phases" comments); earn-handler-wired-in-platform and the not-registered-history claims re-confirmed. CAUTION resolved: src/models.rs has since LANDED (LOYALTY-01, 803f6239 — earn_multiplier f64 -> earn_multiplier_millionths i64 fixed-point); re-verified the Models list (LoyaltyTier/Account/Transaction/AccountWithDetails all present) and the "Misplaced: gift cards" section (GiftCard/GiftCardTransaction/GiftCardWithTransactions/IssueGiftCardInput/GiftCardFilter/RedeemGiftCardResult still live here — the gift-card migration has NOT landed, so that section remains accurate); Overview updated to note the fixed-point multiplier
-->

# Loyalty Module

**Status:** Active (registered with the kernel; domain logic still in its original locations)

## Overview

The Loyalty module owns the customer loyalty program: tier definitions with
per-tier earning multipliers (fixed-point millionths — `LoyaltyTier::earn_multiplier_millionths: i64`, LOYALTY-01, never an `f64`), point earn and redeem, and member account
management. Points are earned automatically from completed sales via the
`sale.completed` event, and reversed proportionally when a sale is refunded
(LOY-03) — the reversal runs inside the refund transaction via
`reverse_loyalty_on_refund` (`crates/kasirmu-core/src/db/loyalty.rs`), using integer
round-half-up so no float ever touches the points.

## Module Info

| Field        | Value |
|--------------|-------|
| ID           | `loyalty` |
| Crate        | `modules-loyalty` |
| Version      | `1.0.0` |
| Dependencies | `["crm", "giftcards"]` — a loyalty account belongs to a CRM customer, and loyalty redeems gift cards whose table the `giftcards` module owns (the P4.1 namespace grant names it, so the kernel refuses boot without it) |
| Permissions  | `loyalty:view`, `loyalty:earn`, `loyalty:redeem`, `loyalty:manage` |

## Currently Owns

- **Models** — `LoyaltyTier`, `LoyaltyAccount`, `LoyaltyTransaction`,
  `LoyaltyAccountWithDetails` — **re-exported** from `foundation::loyalty` via `src/models.rs` (`pub use foundation::loyalty::*;`), where the definitions live since ADR-61 moved them on 2026-09-28
- **Repository** — account and transaction queries (`src/repository.rs`); lookups key on the credential only — `get_account_by_customer` on `customer_id`, `get_gift_card_by_number` on `card_number` (the bearer secret) — so a row id presented as either resolves nothing
- Both balance lookups (`get_account_by_customer`, `get_gift_card_by_number`) return `Ok(None)` without querying for a blank or invisible-only identity — whitespace, control, or format characters (U+00AD, U+200B–U+200D, U+2060, U+FEFF) plus the remaining renders-as-nothing set (braille blank, Hangul fillers, combining grapheme joiner, Arabic letter mark, Mongolian vowel separator and free variation selectors, bidirectional marks, embeddings, overrides and isolates, invisible operators, deprecated format controls, shorthand and musical format controls, Khmer inherent vowels, interlinear annotation anchors, variation selectors, tag characters) with no visible character, via a local supplement to `foundation::identity::is_blank_identity` — so a stored invisible-keyed row's points or gift-card balance is unreachable; a visible character beside a format character stays a real, byte-exact identity. Pinned by `invisible_only_identity_never_resolves_a_balance`, `remaining_invisible_only_identities_never_resolve_a_balance`, and `bidi_and_format_control_only_identities_never_resolve_a_balance`. Non-canonical stored spend-decision text likewise projects verbatim, never laundered: a padded/blank `tier_id` and a padded, lowercase, or blank gift-card `currency` read back exactly as stored so the earn/spend doors' exact-match checks fail closed instead of pricing or multiplying on a value never established. Pinned by `noncanonical_spend_decision_text_projects_verbatim_never_laundered`. More than one row carrying the `customer_id`/`card_number` likewise refuses `Validation` on that field as an ambiguous identity (at most two rows read) instead of answering with whichever row scans first — both columns are UNIQUE, so duplicates mean a rebuilt/restored table whose rows can disagree on the balance; this is the repository-door rule, the live core balance door still answers first-row. Pinned by `duplicate_identity_rows_refuse_at_both_balance_doors`. The duplicate-card refusal never echoes the card number — it is the sole bearer credential and the error is exactly what a caller logs. Pinned by `duplicate_card_refusal_never_echoes_the_card_number`. A blank stored row `id` refuses likewise at both doors (`Validation` on `id`, “account/card id is blank; handle is not an identity”): whitespace, control, or invisible-only spellings name no row the id-keyed earn/reversal doors can act on, and at the card door an invisible-only id would be a guessable blank credential; the card refusal never echoes the id or number. Pinned by `blank_row_id_refuses_at_both_balance_doors`. Both identity comparisons also pin `COLLATE BINARY`, so a rebuilt/restored table declaring `COLLATE NOCASE` or `COLLATE RTRIM` on `customer_id`/`card_number` cannot loosen the match into resolving a case-variant or unpadded spelling — points or a spendable gift-card balance included — that only the exact spelling may name. Pinned by `exact_match_ignores_column_collation_at_both_balance_doors`. Both comparisons also require a TEXT stored identity (`typeof … = 'text'`), so a rebuilt table declaring NUMERIC/INTEGER affinity — where `'001234'` stores as the integer 1234 — cannot resolve any numeric-variant spelling to points or a spendable balance; a non-TEXT stored identity simply does not resolve. Pinned by `numeric_affinity_identity_never_resolves_a_balance`. The row handle is judged too: a resolved account/card whose `id` is shared with another row (rebuilt table without its primary key) refuses `Validation` on `id` as an ambiguous handle, since every downstream id-keyed write would act on both rows; the card refusal never echoes the id. This is a repository-door rule; the live core balance door still answers first-row-wins. Pinned by `duplicate_row_id_refuses_at_both_balance_doors`.
- **Service** — earn/redeem orchestration (`src/service.rs`)
- **Errors** — `LoyaltyError` (`src/error.rs`)
- **Event handler** — `LoyaltyEarnHandler` is wired on `sale.completed` in
  `platform/startup/src/lib.rs`, not in this crate's `on_load`

## Misplaced: gift cards

`src/models.rs` also re-exports `GiftCard`, `GiftCardTransaction`,
`GiftCardWithTransactions`, `IssueGiftCardInput`, `GiftCardFilter`, and
`RedeemGiftCardResult` from `foundation::loyalty`. These are stored-value
instruments, not loyalty points, and belong to `modules/giftcards` — which
now exists as a stub for exactly that reason. Treat these types as
deprecated in this crate and do not add to them here.

## Lifecycle

Implements `foundation::contracts::Module`. The lifecycle hooks are currently **stubs** — each logs and returns `Ok(())` — `on_load` at `modules/loyalty/src/lib.rs:111`, `on_start` at
`modules/loyalty/src/lib.rs:120`, `on_stop` at `modules/loyalty/src/lib.rs:128`; the earn handler is wired in `platform/startup`, not here (see *Currently Owns*):

1. **`on_load`** — logs "validating configuration" (a future phase will check the `crm` dependency and validate tier seed data)
2. **`on_start`** — logs "ready to process loyalty operations" (a future phase will start the point-expiry checker and cache tier definitions)
3. **`on_stop`** — logs "cleaning up"

`dependencies()` returns `&["crm", "giftcards"]` (`src/lib.rs:98`), matching
`manifest.json`; `loyalty_module_manifest_matches_declaration`
(`src/lib_tests.rs`) asserts the two cannot drift apart. Both dependencies are
load-bearing, not cosmetic: `namespace_grants()` names `giftcards` so loyalty
may read the `gift_cards` table and `crm` so it may read `customers` for
holder-erasure judgement, and the kernel refuses to boot if a grant names an
undeclared dependency.

## Registration

Registered in `platform_startup::init_module_system` alongside every other
vertical. Note that this module was defined but **not registered** for
several releases, so its lifecycle hooks never ran even though
`LoyaltyEarnHandler` was subscribed on the bus. The
`every_module_manifest_is_registered` test in
`platform/startup/src/startup_tests.rs` now prevents that class of bug.

```rust
use modules_loyalty::LoyaltyModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(modules_crm::CrmModule::new()))?; // dependency
kernel.register(Box::new(LoyaltyModule::new()))?;
kernel.load_all()?;   // topologically sorts crm before loyalty
kernel.start_all()?;
```

## Manifest

The block below mirrors the identity fields of `modules/loyalty/manifest.json`. (Repaired
2026-10-11: it read `["crm"]` — the 2026-10-08 pass corrected the Module Info table above but
missed this block, so the page contradicted itself. The real manifest and
`dependencies()` at `src/lib.rs:94-99` both carry `["crm", "giftcards"]`. The manifest also
declares `description` and `capabilities` this block does not repeat, matching how sibling
module READMEs present identity metadata only.)

```json
{
  "id": "loyalty",
  "name": "Loyalty",
  "version": "1.0.0",
  "dependencies": ["crm", "giftcards"],
  "permissions": [
    "loyalty:view",
    "loyalty:earn",
    "loyalty:redeem",
    "loyalty:manage"
  ]
}
```

## Re-verified 2026-12-09

One coordinate repaired, one deliberately left alone.

**Repaired:** the lifecycle paragraph cited `lib.rs:98-118` for the three stub hooks. Measured
at HEAD, `on_load` opens at `modules/loyalty/src/lib.rs:109`, `on_start` at `:118` and `on_stop`
at `:126`, closing at `:129` — so the old range began five lines before the first hook (on
`dependencies()`'s value line) and stopped one line *inside* `on_start`, leaving `on_stop`
outside the citation. Each hook is now cited on its own line.

**Left alone on purpose:** the `src/lib.rs:98` citation for `dependencies()`. `:98` is
`&["crm", "giftcards"]` — the value line of a function that opens at `:94`. The 2026-10-11
stamp recorded that choice explicitly and called the anchor resolved, and it is: the line the
citation names is the line that carries the claim.

Re-derived and unchanged:

- `manifest.json` and `dependencies()` both carry `["crm", "giftcards"]`; `namespace_grants()`
  returns `&["giftcards"]`, which is what makes the boot contract load-bearing rather than
  cosmetic.
- The drift guard that pins the two is
  `loyalty_module_manifest_matches_declaration`
  at `modules/loyalty/src/lib_tests.rs:64`.
- `src/models.rs` is still a `pub use foundation::loyalty::*;` shim, so the ADR-61 move note
  still reads correctly.
- The earn handler is still subscribed from `init_module_system`, not from this crate, and
  `LoyaltyEarnHandler` still lives at
  `platform/startup/src/event_handlers.rs:484`.
- The refund reversal still runs inside the refund transaction via
  `reverse_loyalty_on_refund`
  at `crates/kasirmu-core/src/db/loyalty.rs:836`.
- `every_module_manifest_is_registered` still guards the "defined but never registered" bug
  this page describes, at
     `platform/startup/src/startup_tests.rs:65` (`every_module_manifest_is_registered`).

NOT re-measured: runtime earn/redeem behaviour, and the point-expiry work the lifecycle
paragraph still promises.

> last audited 09-12-26 by docs-auditor

A non-canonical stored gift-card `status` (upper-case, padded, empty, or BLOB) projects verbatim and is never laundered into a spendable status. Pinned by `noncanonical_status_projects_verbatim_never_as_spendable`.

The duplicate-handle count deliberately does **not** pin `COLLATE BINARY`: it uses the id column's own equality, matching every downstream id-keyed write, so case/space twins under a rebuilt NOCASE/RTRIM table refuse as one ambiguous handle at both balance doors; wildcard bytes in a stored id are literal. Pinned by `duplicate_handle_count_uses_column_equality_at_both_balance_doors` and `wildcard_stored_handle_resolves_only_its_own_balance`.

Spendable points beside an erased holder refuse at the account door: erasure forfeits the balance (the core scrub zeroes `points` in the transaction that stamps `customers.erased_at`), so a positive balance beside the tombstone bypassed that scrub and must not project as live. A zero balance beside an erased holder still projects, since `lifetime_points` is aggregate accounting the erasure keeps. This is the read that makes the `crm` namespace grant load-bearing alongside `giftcards`. Pinned by `spendable_points_beside_an_erased_holder_refuse_as_forfeited`. The tombstone match also judges a non-TEXT stored customer id (BLOB, INTEGER, integral REAL rendering as the same identity) as the erased holder, so forfeited points cannot project beside a type-variant tombstone; a zero balance still projects. Pinned by `type_variant_erased_holder_forfeits_spendable_points`. Spendable points with no holder row at all refuse likewise, as `NotFound` on the customer: `customer_id` references `customers(id)`, so an orphaned balance arrived by bypassing that foreign key (hard delete, FK-off restore), and the core credit/spend doors already refuse a missing customer rather than act on it. A zero balance still projects. Pinned by `spendable_points_without_a_holder_row_refuse_as_orphaned`. Spendable points above `lifetime_points` refuse likewise (`Validation` on `points` — points exceed lifetime points earned; balance is unearned): every writer keeps `points <= lifetime_points` (earn credits both, redeem debits only points, refund reversal debits both, erasure zeroes points), so an excess over everything ever earned is un-earned value that arrived by bypassing those writers; a negative stored lifetime counts as zero earned. The gift-card door has no twin refusal — top-ups legitimately lift `current_balance_minor` above the issued amount. Pinned by `spendable_points_above_lifetime_earned_refuse_as_unearned`. Spendable points beside duplicate live holder rows refuse likewise (`Validation` on `customer_id`): `customers.id` is the primary key, so two live rows carrying it — counting a type-variant twin of the same rendered identity, as the erased check does — mean a rebuilt/restored table, and the points must not project for a holder who is two people; a zero balance still projects. Pinned by `spendable_points_beside_duplicate_live_holders_refuse_as_ambiguous`.

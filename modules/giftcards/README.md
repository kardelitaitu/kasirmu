<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
# Gift Cards Module

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · Re-audit of the gift-cards stub page; the 2026-08-31 stamp is merged at the bottom as plain text (delimiters stripped so it cannot nest). · MAJOR: the page's central claim about WHERE the six stored-value types live was stale in the same way this campaign has now recorded in several module READMEs. It said they "currently" sit in `modules/loyalty/src/models.rs`, which "defines and re-exports" them. They do not: that file is a 13-line shim (`pub use foundation::loyalty::*;`) because the types MOVED into `foundation/src/loyalty.rs` on 2026-09-28 under ADR-61/C26, precisely so `kasirmu-core` can re-export them without depending on a module. All six definitions are in foundation/src/loyalty.rs (GiftCard :97, GiftCardTransaction :142, GiftCardWithTransactions :163, IssueGiftCardInput :172, GiftCardFilter :189, RedeemGiftCardResult :202), and `modules/loyalty/src/lib.rs` re-exports the six by name, which is why downstream `use modules_loyalty::GiftCard` still resolves. The promotion checklist inherited the same mistake — step 1 told a promoter to move the types "from modules/loyalty/src/models.rs", when the move is now out of `foundation`. · WHY IT MATTERED: this is a promotion checklist, i.e. instructions a future author follows literally. Sending them to a file that no longer holds the types is the failure mode the skill exists to catch, and the sibling `modules/loyalty/README.md` had ALREADY been corrected to say `foundation::loyalty` (2026-10-08) while this page was not — a one-sided repair across a pair, the same class recorded in the website docs. · VERIFIED AND LEFT ALONE: manifest.json declares exactly giftcards:view/issue/redeem/manage and dependencies ["sales"], matching the Module Info table; `dependencies()` returns &["sales"] with the same rationale comment; GiftCardsModule is genuinely lifecycle-only — on_load logs "stub — no handlers registered yet" and no subscribe/handler call exists in the crate; Feature::GiftCards maps to "gift-cards" (features.rs:489); the GiftCard* Debug redaction the old stamp mentioned is in foundation now. · The live implementation paths added to the body (kasirmu-core/src/db/gift_cards.rs, both Tauri command files, ui/src/features/gift-cards/, ui/src/api/giftCards.ts) were each confirmed present. · NOT re-measured: the redemption transaction behaviour the checklist's money-bug warning describes — that is a test-run question. · Superseded 2026-08-31 body follows as plain text:

Superseded audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: GiftCard* types live in modules/loyalty/src/models.rs; manifest.json declares giftcards:view/issue/redeem/manage; GiftCardsModule is a lifecycle-only stub; Feature::GiftCards flag exists. -->

<!-- Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (0 findings) · verified against HEAD: GiftCard* types live in modules/loyalty/src/models.rs; manifest.json declares giftcards:view/issue/redeem/manage; GiftCardsModule is a lifecycle-only stub (on_load/on_start log 'stub — no handlers registered yet'); Feature::GiftCards flag exists -->

**Status:** Promoted 2026-12-31 — command bodies live here and `src/models.rs` re-exports the `GiftCard*` types and pure decision rules from `foundation` (`loyalty` + `gift_card`); the SQL repository and transactional service still live in core

## Overview

The Gift Cards module will own stored-value instruments: card issuance, balance
tracking in `Money` minor units, partial redemption against a sale, and
per-card transaction history.

## Module Info

| Field        | Value |
|--------------|-------|
| ID           | `giftcards` |
| Crate        | `modules-giftcards` |
| Version      | `0.1.0` |
| Dependencies | `["sales"]` — redemption debits a card as part of a sale's tender |
| Permissions  | `giftcards:view`, `giftcards:issue`, `giftcards:redeem`, `giftcards:manage` |
| Feature flag | `gift-cards` (`crates/kasirmu-core/src/features.rs`) |

## Why this stub exists

This module corrects a misplaced ownership. The six stored-value types —
`GiftCard`, `GiftCardTransaction`, `GiftCardWithTransactions`,
`IssueGiftCardInput`, `GiftCardFilter` and `RedeemGiftCardResult` — are defined in
`foundation/src/loyalty.rs` (they MOVED there on 2026-09-28 under ADR-61/C26, so
that `kasirmu-core` can re-export them without depending on a module), and
`modules/loyalty/src/models.rs` re-exports them through `pub use foundation::loyalty::*`.
Loyalty itself re-exports the six by name from its `lib.rs`, which is why downstream
`use modules_loyalty::GiftCard` paths still compile.

Gift cards are stored value; loyalty is points and tiers. They are different
verticals with different permissions and different audit requirements, and they
were only ever colocated by convenience — the relocation to `foundation` moved
them out of `loyalty`'s *source* but not out of its *public surface*.

The live implementation is `crates/kasirmu-core/src/db/gift_cards.rs`, the Tauri
commands are in `apps/{desktop,mobile}-tauri/src/commands/gift_cards.rs`, and the UI
is `ui/src/features/gift-cards/` with `ui/src/api/giftCards.ts`.

## Currently Owns

The public domain surface: `src/models.rs` re-exports the six `GiftCard*`
types plus the pure rules (issue/redeem/top-up validation, expiry and
currency guards, settlement bounds, list-query shape, ledger notes) as
this vertical's API, and `lib.rs` re-exports the types at the crate root.
The definitions sit in `foundation` because `kasirmu-core`'s checkout
settlement redeems a card inside its own transaction and core may not
depend upward on a business module (ADR-61 / C26). Since 2026-12-31 the
crate also owns the gift-card command bodies in `src/commands.rs`
(issue/get/list/balance/redeem/top-up/freeze/unfreeze over a locked
connection), moved here from `kasirmu-bridge`; the bridge keeps the
session/permission doors and the error-arm rebuild, so callers must gate
first. `GiftCardsModule` itself still only registers with the kernel,
declares its dependency on `sales`, and logs its lifecycle transitions;
no handlers yet.

Known hazard, pinned not fixed: `GiftCardFilter`'s hand-written `Debug` redacts `search` (it can carry the full bearer card number), but the assembled `GiftCardListQuery` and its `GiftCardListParam`s derive `Debug`, so rendering the query or its params prints that same term as a bound LIKE pattern. The SQL text never contains it. Do not log the query/params until the query types gain a redacting `Debug` (or lose `Debug`); pinned by `list_query_debug_unredacts_the_bearer_search_term_the_filter_redacts`.

Money doors refuse an agreed non-canonical denomination: when card and sale/top-up/replay/due agree on a currency code that is not a canonical denomination (empty, short, garbage, lower-case, or padded — agreement is not validity, and lower-case/padded codes refuse here rather than canonicalising as at other doors) the door refuses `Validation` on `currency`; differing codes keep the exact currency-mismatch refusal. Pinned by `money_doors_refuse_agreed_noncanonical_denomination`, `money_doors_refuse_garbage_denomination_when_both_sides_agree`, and `replay_and_due_doors_refuse_noncanonical_denomination`. The refusal does not need a challenger: a caller that names no currency (`None`) against a non-canonical stored denomination still refuses `Validation` on `currency` at redemption and top-up — frozen top-up included, so a frozen garbage-denomination card cannot reactivate — because `None` means the caller could not name its currency, not that the stored denomination is waived; a blank caller currency (`Some("")`) is not absence either and refuses as a currency mismatch against a canonical card. An absent caller against a canonical denomination passes. Pinned by `unchallenged_denomination_still_refuses_at_redeem_and_top_up_doors`.

Known hazard, pinned not fixed: top-up amounts are capped per amount at the money ceiling (1,000,000,000,000 minor units), but no door bounds the cumulative balance — the amount door sees no balance and the card door takes no amount — so a card already at the ceiling accepts another full-ceiling top-up, and repeats mint stored value bounded only by the core UPDATE's i64-overflow guard. The durable fix gives the card door the amount (refuse when balance + amount exceeds the ceiling, checked) or adds the ceiling to that UPDATE predicate. Pinned by `top_up_doors_never_bound_the_cumulative_balance_against_the_money_ceiling`.

Redemption amounts are capped per tender at the money ceiling (1,000,000,000,000 minor units) in the amount door, exactly as the top-up twin caps its amount, so stored value inflated past the ceiling in ceiling-sized top-up pieces (or carried in on a corrupt/synced row) redeems in ceiling-sized legs, never one oversized leg; the due and replay doors compose the amount door, so an oversized debit refuses on retry too. Pinned by `redemption_doors_bound_a_single_tender_against_the_money_ceiling`.

Known hazard, pinned not fixed: the sale-scope door checks the store stamp only for agreement with the resolved store, so a blank (or padded) store stamp agreeing with an equally blank (or padded) resolved store admits settlement onto a sale whose store origin is unknown — agreement is not validity, the store twin of the agreed-garbage denomination the money doors now refuse. The durable fix refuses a blank store stamp or blank resolved store in the sale door. Pinned by `sale_store_scope_admits_agreement_on_blank_store_identity`.

Issue refuses a control- or invisible-bearing card number (`Validation` on `card_number`): the trimmed spelling must carry a visible character — blank, invisible-only, or control-only numbers refuse as "card number is required" — and must contain no control character and no character from the invisible format class (every Unicode `Cf` code point, variation selectors, the combining grapheme joiner, and the other renders-as-nothing fillers, judged by foundation's `is_invisible_format_char`), so no visually identical twin mints beside the plain spelling under the exact UNIQUE constraint. Edge padding still issues (core stores the trimmed spelling) and an interior plain space stays legitimate; the refusal reports after the amount doors and before currency/`created_by`/expiry. Lookup doors stay exact, so already-issued cards still resolve. Pinned by `issue_door_refuses_control_and_invisible_bearing_card_numbers` and `issue_door_refuses_invisible_format_characters_beyond_the_old_refused_set`.

Known hazard, pinned not fixed: unfreeze judges the status string alone (no expiry), so a frozen card past expiry — or with unparseable expiry, which money doors read as expired — reactivates to `active` while redemption and top-up still refuse it; no value moves, but `active` presents as spendable. The durable fix gives the unfreeze rule the card/expiry and refuses `expiry_date` as top-up does. Pinned by `unfreeze_reactivates_expired_card_the_top_up_door_refuses_to_reactivate`.

Known hazard, pinned not fixed: the issue door judges `created_by` by `trim().is_empty()` alone, so an invisible-only, control-only, invisible/control-bearing, or edge-padded issuer identity mints stored value. `created_by` is caller-supplied (the bridge issue command does not stamp the session user over it) and core stores it verbatim, so minted value can be attributed to an issuer nobody can read, a padded spelling no exact staff-id lookup matches, or an invisible-bearing twin of a real staff id -- the issuer twin of the control/invisible card number the issue door now refuses. The durable fix judges `created_by` with the same identity classifiers in the foundation validator and stamps the session user at the bridge. Pinned by `issue_door_admits_invisible_or_control_only_created_by`.


## Promotion Checklist

- [x] Command bodies in `commands.rs` (2026-12-31, from `kasirmu-bridge`)
- [x] Domain surface in `models.rs` — the six `GiftCard*` types and the pure
      decision rules are re-exported here (definitions in `foundation`, per
      the tier rule above; moving the definitions into this crate would make
      core depend upward on a module)
- [ ] `repository.rs` — card and transaction tables (namespace: `giftcards_*`);
      blocked on the checkout composition moving above core, since redemption
      runs inside core's settlement transaction today
- [ ] `service.rs` — issuance and redemption. Every redeem must debit the card
      and record the sale line **in the same transaction**; a partial redeem
      that debits a card without a matching tender line is a money bug
- [ ] Balances are `Money` (`i64` minor units) and must never go negative —
      enforce with a CHECK constraint, not just application code
- [ ] Remove the loyalty re-exports and update this README

See `modules/README.md` for the full promotion path.

## Re-verified 2026-12-09

Nothing on this page had drifted since the 2026-10-11 repair.

- The six stored-value types are still defined in `foundation/src/loyalty.rs` and re-exported
  through `modules/loyalty`, not owned here.
- The live implementation paths all resolve, including both Tauri command files and
  `ui/src/features/gift-cards/`.
- The flag is still `gift-cards` at `crates/kasirmu-core/src/features.rs:489`, and
  `modules/giftcards/manifest.json` still declares `["sales"]` with the four permissions
  listed.
- The crate was then lifecycle-only: each hook logs "giftcards module: on_load (stub — no
  handlers registered yet)" and returns `Ok(())`, with no subscription anywhere in it.
  The hooks still log only; what changed on 2026-12-31 is the command surface
  above them (see Currently Owns).

The promotion checklist was then unstarted; its command-bodies item landed
2026-12-31. NOT re-measured: the redemption transaction
behaviour its money-bug warning describes.

> last audited 09-12-26 by docs-auditor

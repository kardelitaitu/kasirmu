---
num: 82
area: security
title: "ADR-82: Gift-card redemption is a settlement operation, not a standalone debit"
status: ACCEPTED (2026-12-26) - owner ruling; implementation follows this record
---

# ADR-82: Gift-card redemption is a settlement operation, not a standalone debit

**Status:** ACCEPTED (2026-12-26) - owner ruling
**Date:** 2026-12-26
**Owner:** the owner (ruling); sales lane owns enforcement
**Related:** ADR-73 (split sale payment method), ADR-74 (a reprint prints the tenders it
recorded), crates/kasirmu-core/src/db/gift_cards.rs, crates/kasirmu-bridge/src/gift_cards.rs,
crates/kasirmu-core/src/db/sales_checkout.rs, crates/kasirmu-core/src/db/sales_lifecycle.rs
**Tags:** security, money, gift-cards, settlement, transactions

---

## 1. Context

Redemption debits the card and writes a gift-card ledger row. It does not require the sale
to exist, to belong to this tenant, to be open, or to be for at least the amount debited.
It writes no payments row. The sale's recorded tender is therefore decided elsewhere, by
the client.

Consequence: a holder of GIFTCARDS_REDEEM can consume a full card balance against a small
sale, or against an invented sale id, and the excess appears in no till. The customer's
stored value is destroyed and the gift-card liability no longer reconciles. The UI clamp is
not a control - it is in the webview.

## 2. Decision

**D1 - Redemption happens inside settlement.** A single transaction debits the card, writes
the gift-card ledger row, writes the payments tender row, and finalizes the sale. Either
all of it commits or none of it does.

**D2 - The cap is re-derived, not accepted.** The amount due is computed from the sale
inside the transaction. The caller does not supply the ceiling.

**D3 - The sale must be real and open.** Same tenant, same store, status that permits
settlement. An unknown or finalized sale id is refused.

**D4 - Balance check and debit are one statement.** UPDATE ... WHERE balance >= amount, then
inspect the affected-row count. A read-then-write pair reintroduces the race.

**D5 - Idempotency stays keyed on (card, sale).** A replay returns the original outcome.

**D6 - The legacy lane refuses gift cards.** complete_sale is documented as a lane that can
lose its audit row across three transactions. It must refuse gift-card tender with an
explicit error rather than accept money non-transactionally. The UI routes gift-card tenders
to a modern door.

**D7 - Refunds credit the card in the refund transaction.** Where refund-to-gift-card is not
implemented, it must be an explicit "not supported" rather than a cash refund that leaves
stored value unaccounted for.

## 3. Consequences

- Gift-card tenders become one atomic money movement with the sale.
- A pre-settlement debit that was later "compensated" by the client is gone, and with it the
  compensation path that could be skipped.
- The legacy lane loses a capability it never had safely; any deployment depending on it
  needs a migration task, not an exception.
- Tests must pin: over-cap refusal, unknown sale id, wrong tenant, closed sale, concurrent
  double-spend, replay, and rollback when settlement fails.

## 4. Alternatives rejected

- **Validate the existing debit instead** - leaves a window between debit and settlement in
  which the sale can fail, which is the current money-loss path.
- **Cap in the webview** - already the case, and already bypassable.
- **Accept the legacy lane with a warning** - warnings do not roll back a debit.

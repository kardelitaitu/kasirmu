---
num: 76
area: loyalty
title: "ADR-76: A loyalty point is a store-currency minor unit, and a redemption names its rate"
status: PROPOSED — awaiting the owner's ruling; needs a migration, so post-freeze
---

# ADR-76: A loyalty point is a store-currency minor unit, and a redemption names its rate

**Status:** PROPOSED — awaiting the owner's ruling; needs a migration, so post-freeze
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** loyalty lane after the ruling
**Related:** `LOYALTY-POINTS-CROSS-CURRENCY-01` (`docs/records/findings/audit-open-findings.md`), `crates/kasirmu-core/src/db/loyalty.rs:25` (`POINTS_TO_MINOR_RATIO = 1`), `:529-533` (discount guard), `crates/kasirmu-core/src/db/loyalty_tests.rs:187-217` (`redeem_points_note_uses_sale_currency_exponent`), `crates/kasirmu-core/migrations/20260813_init.sql:300-308`
**Tags:** loyalty, money, multi-currency, schema, freeze

---

## 1. Context

`loyalty_accounts` has no currency column, and `POINTS_TO_MINOR_RATIO = 1` means one point is one
minor unit of whichever sale redeems it. Earning is proportional to spent minor units, so points
earned on an IDR sale and redeemed on a USD sale convert at a rate nobody chose: 1,000,000 points from
an IDR 1,000,000 sale redeem as a USD 10,000 discount, and the only guard (`loyalty.rs:529-533`,
`discount_minor > sale_total_minor`) compares the two magnitudes anyway.

A refusal — "points earned on a {currency} sale cannot be redeemed against a {sale_currency} sale" —
was written, run, and rejected by the suite: `redeem_points_note_uses_sale_currency_exponent`
(`loyalty_tests.rs:187-217`) deliberately EARNS on a USD sale and REDEEMS on an IDR sale to pin that
the ledger note formats with the SALE's exponent. Cross-currency redemption is an exercised, pinned
path, so this is a product decision, not a bug fix.

## 2. The decision

**D1 — A point is denominated in the store's currency, not the sale's.** `POINTS_TO_MINOR_RATIO = 1`
stays, but it now means one minor unit of the store currency. Earning converts the sale's total into
the store currency at the rate in force at checkout and stores the converted value; a missing or
inverted rate refuses the earn with a named error rather than inventing a number.

**D2 — Redemption converts at the redemption-time rate, and fails closed.** The requested discount
is expressed in the sale currency; the points it costs are derived by converting through the store
currency at the redemption-time rate. No rate (or a rate that cannot be parsed) refuses the
redemption with a message naming the missing pair — never a silent one-to-one conversion, which is
today's behaviour by accident.

**D3 — The ledger note keeps printing in the sale's currency.** The pinned exponent behaviour is
correct: the note describes the discount actually applied, and that discount is in the sale currency.
D3 is what keeps `redeem_points_note_uses_sale_currency_exponent` true after D1/D2.

**D4 — The migration is additive and backfills as the store currency.** `loyalty_accounts` gains
`currency TEXT NOT NULL DEFAULT <store currency>`; existing balances are treated as store-currency
balances (true for every single-currency install, which is most of them). The reconciliation for a
multi-currency install is a data task the migration logs rather than guesses.

## 3. Options considered

**A — Store-currency denomination + conversion (recommended).** D1–D4. One schema column, one
conversion at each door, fail-closed on a missing rate, and the multi-currency case becomes
arithmetic instead of a silent exchange-rate guess.

**B — Refuse cross-currency redemption.** Cheapest, but it changes a pinned, exercised path and says
"no points for you" to the merchant whose customer paid in USD. Acceptable only if the owner wants a
stop-gap before A; not a final shape.

**C — Keep as-is and document.** Points become an accidental FX instrument (1 point = 1 minor unit in
whatever currency is handy). Rejected: the redemption can exceed the sale's own value
(`LOYALTY-SPEND-NEGATIVE-BASE-01`'s guard is the only brake) and the ledger would call the result a
discount it was never priced as.

## 4. Consequences

- A migration and a backfill rule — outside the freeze window by the plan's "No schema migrations"
  clause, so this ADR decides and does not build.
- Every earn/redeem path gains a conversion call; the loyalty suite's currency fixtures grow a
  cross-currency earn→redeem case that must produce the converted value, not 1:1.
- The cloud's loyalty reports inherit the store-currency meaning; the register's
  `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` is a sibling question about which totals may be summed.

## 5. What this ADR does NOT decide

- The functional-currency source when a store has none configured (the `Settings` default is the
  current answer; this ADR assumes it).
- Whether points should expire, or whether tiers price in points (out of scope here).
- Any display/rounding policy for fractional points — D1's conversion must define one and this ADR
  leaves it to the implementation's own decision record.

## 6. Status of the underlying finding

`LOYALTY-POINTS-CROSS-CURRENCY-01` stays **OPEN** until D1–D4 land with a cross-currency pin. This
ADR exists so the owner rules once, and so the next reader knows the pinned behaviour was a reason
for the refusal, not an accident.

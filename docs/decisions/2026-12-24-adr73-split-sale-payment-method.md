---
num: 73
area: money
title: "ADR-73: A split sale's `sales.payment_method` is a marker, and each split carries the rail"
status: ACCEPTED (2026-12-25) — owner ruling; implemented and finding CLOSED (`83ca46db1`)
---

# ADR-73: A split sale's `sales.payment_method` is a marker, and each split carries the rail

**Status:** ACCEPTED (2026-12-25) — owner ruling. Implemented: `stamped_method` at all four doors plus the legacy breakdown reading, landed `83ca46db1`; `MOBILE-SPLIT-TENDER-MARKER-01` is CLOSED in the register. The sections below are the record as proposed; this line and §6 carry the outcome.
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** product ruling (owner, 2026-12-25); implementation landed `83ca46db1`
**Related:** MOBILE-SPLIT-TENDER-MARKER-01 (`docs/records/findings/audit-open-findings.md`), `docs/plans/_active/plan-freeze-window-0.0.42.md` §3.1, `apps/mobile-tauri/src/commands/pos/checkout.rs:512`, `crates/kasirmu-bridge/src/pos/checkout.rs:925-931`, `crates/kasirmu-core/src/db/sales_checkout.rs:463-495`, `crates/kasirmu-core/src/db/reports/sales_summary.rs:85`
**Tags:** money, reporting, payments, parity, tenancy

---

## 1. Context

A sale with a header tender plus `payment_splits` is stamped differently by the two shells.
The bridge stamps the canonical marker (`PaymentKind::Split`, `crates/kasirmu-bridge/src/pos/checkout.rs:925-931`).
The tablet stamps the raw header method lowercased (`apps/mobile-tauri/src/commands/pos/checkout.rs:512`)
even when splits are present. Consequences, both measured and recorded in the finding:

- **Reporting splits one sale across two truths.** The payment-method breakdown groups on
  `sales.payment_method` (`crates/kasirmu-core/src/db/reports/sales_summary.rs:85`): a split
  sale is a `split` bucket on desktop and a `cash`/`card` bucket on the tablet.
- **The desktop marker can be refused.** Core re-validates the header against the location's
  rail surface (`crates/kasirmu-core/src/db/sales_checkout.rs:463-495`,
  `refuse_unoffered_tender`), and `"split"` is not a rail code — so on a store that
  configures a payment-method surface, the bridge's split sale is refused while the
  tablet's raw value completes. That is the same sale completing on one shell and not the
  other.

Copying either side changes behaviour on the other, which is why the finding asks for a
ruling rather than a repair.

## 2. The decision

**D1 — `sales.payment_method` is a MARKER on a split sale, not a tender.**
Its value is `split` whenever `payment_splits` is non-empty, on every shell. A single-tender
sale keeps stamping its rail unchanged.

**D2 — The splits are the per-rail truth.**
The breakdown and any per-rail report read `payment_splits` (method + amount) and treat
the header as the bucket key only. A `split` bucket that cannot be decomposed is a bug,
because the splits are exactly what decompose it.

**D3 — Validation accepts the marker exactly when splits exist.**
`refuse_unoffered_tender` (or its caller) treats a header of `split` as valid IFF
`payment_splits` is non-empty, and validates every split's method against the same rail
surface. A `split` header with no splits, and a rails-only split list, stay refused.

**D4 — Parity is pinned, not promised.**
One test books the same split sale through the tablet door and the bridge door and asserts
`sales.payment_method`, the `payment_splits` rows, and the breakdown bucket are identical.
This is the invariant that stops the two shells diverging again.

## 3. Options considered

**A — Marker + split decomposition (recommended).** D1–D4. No schema change; the reporting
bucket becomes honest and stable, the rail surface keeps its meaning, and the desktop
refusal on configured stores disappears. Cost: the percent-of-payments report must learn
to split the `split` bucket from the splits table (it already can read them, but today it
groups only by header).

**B — Dominant rail.** Stamp the largest split's method. No reporting change, but a sale
whose card leg is 51% is reported as `card`, and a 40/30/30 split is reported as `cash`
plus two invisible rails — the header stops being decomposable at all. Rejected: it makes
the header lie about a row whose true composition is known.

**C — A new `payment_kind` column.** Keep the header as the dominant rail and add a
`payment_kind` enum for the marker (schema migration). Rejected under freeze by the plan's
"No schema migrations" clause, and it duplicates what `payment_splits` already encodes.

## 4. Consequences

- Desktop split sales complete on stores with a configured rail surface (today they can be
  refused) — a behaviour change that must be announced to the owner with the ruling.
- The percent-of-payments report gains a `split` bucket plus per-rail rows; the census and
  the reports docs need the new reading.
- No money arithmetic moves: the split amounts are unchanged, and `Money` invariants stand.

## 5. What this ADR does NOT decide

- Whether a split sale's header must equal the sum of its splits (a separate validation
  question; the checkout path already recomputes totals).
- The cloud's email report bucket for splits (it reads PG `sales`, so it inherits whatever
  the terminal stamps; the parity pin is on the terminal side).
- When any of this is built. Implementation is post-freeze work by whoever accepts the
  ruling.

## 6. Status of the underlying finding

`MOBILE-SPLIT-TENDER-MARKER-01` is **CLOSED** (2026-12-25, `83ca46db1`): the ruling was made
and the implementation landed with its parity pin. This ADR remains the record of why the
marker shape won over the dominant-rail and new-column options.

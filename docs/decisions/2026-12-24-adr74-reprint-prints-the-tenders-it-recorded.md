---
num: 74
area: receipts
title: "ADR-74: A reprinted receipt prints the tenders it recorded, or says it cannot"
status: ACCEPTED (2026-12-25) — owner ruling; D2 interim landed (`c0c14c6f8`), D3 read path scheduled Wave 3
---

# ADR-74: A reprinted receipt prints the tenders it recorded, or says it cannot

**Status:** ACCEPTED (2026-12-25) — owner ruling. D2's paper-only interim landed `c0c14c6f8` (REPRINT stamp, unprovable tenders omitted); D3's read path is scheduled as Wave 3 slice 1a (`docs/plans/_backlog/plan-wave3-post-freeze-scheduling.md`, 2027-01-04–08). The sections below are the record as proposed; this line and §6 carry the outcome.
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** receipt/paper lane after the ruling
**Related:** REPRINT-FABRICATES-TENDER-01 (`docs/records/findings/audit-open-findings.md` §9717), `ui/src/features/sales/SalesHistoryScreen.tsx:668-700`, `ui/src/features/sales/PaymentModal.tsx:1730-1760`, `crates/kasirmu-core/src/db/payments.rs:136-150`, `ui/src/api/sales.ts:583-628`
**Tags:** receipts, payments, integrity, i18n, freeze

---

## 1. Context

The checkout paper and the reprint disagree about a sale's tenders. Checkout prints one row per
tender from `paymentSplits` (`ui/src/features/sales/PaymentModal.tsx:1807-1815`) and, for
`pay_later`, a credit block on the outstanding balance. `handleReprint`
(`ui/src/features/sales/SalesHistoryScreen.tsx:674-724`, the tender array at `:716-724`) instead builds
`payments: [{ method: detail.paymentMethod ?? <localized label>, amount: { minorUnits: detail.total.minor_units } }]`
— one row for the whole total, whatever the tenders actually were. Measured consequences:

- A split sale (CASH 20 000 + CARD 27 000 on 47 000) reprints as `CASH 47 000` — a tender the
  customer never made, on the document used for disputes and warranty claims.
- A `pay_later` reprint shows a fabricated full-total tender and no receivable block, so the copy
  reads as settled where the original said what was owed.
- Legacy rows with `paymentMethod = null` print the generic localized label as a payment method.

The true data exists — the `payments` table and `Store::list_payments_for_sale`
(`crates/kasirmu-core/src/db/payments.rs:138-150`) — but no IPC surface exposes it: `SaleDetail`
(`ui/src/api/sales.ts:594-628`) carries `paymentMethod`/`tenderedMinor` only, and
`list_payments_for_sale` has no bridge caller. **Corrected 2026-12-24:** an earlier draft named two
more screens as inheriting the fabrication; re-reading them, neither does — `TableManagementScreen`
prints a *pre-checkout bill* with no tender rows at all
(`buildPreCheckoutBillReceipt`, `ui/src/features/tables/TableManagementScreen.tsx:714-720`), and
`RestaurantReceiptsScreen:933-960` prints a hardcoded **sample** receipt from the settings screen, not
a sale. `handleReprint` is the only fabricating reprint path.

## 2. The decision

**D1 — A reprint never fabricates a tender.** If the recorded tenders are unavailable to the print
path, the copy omits the tender lines rather than printing one full-total row. A printed document is
evidence; a printed tender the customer did not pay with is the worst kind of wrong.

**D2 — Interim (this freeze window) is paper-only: stamp, do not invent.**
Every reprint carries `REPRINT`; when the detail cannot prove the tender breakdown (more than one
recorded tender, or `pay_later`, or `paymentMethod = null`), it carries one localized line stating
that the tenders recorded at checkout are unavailable on this copy, and omits the tender rows. A
single-tender sale keeps its one row — one recorded tender whose amount equals the total is not a
fabrication.

**D3 — Post-freeze read path: expose the recorded tenders, not a schema change.**
Add `payments` (method + amount per row) and the outstanding balance to `SaleDetail` from
`list_payments_for_sale`, then rebuild the reprint from those rows and, for `pay_later`, from the open
balance. Read-only, no migration, no new table. All three reprint call sites go through one helper so
the three screens cannot drift again.

**D4 — Parity is pinned.** One test books a split sale and one a `pay_later` sale through the checkout
paths, then asserts the reprint's tender rows equal the recorded `payments` rows, the `pay_later` copy
carries the open balance, and no row's amount equals the sale total unless exactly one tender was
recorded.

## 3. Options considered

**A — Stamp now, read path later (recommended).** D1–D4. Within freeze (paper + copy change only),
turns a false document into an honest one immediately, and leaves the durable fix one post-freeze
commit away.

**B — Hide Reprint for split and credit sales.** Honest but costs the merchant the very feature the
reprint exists for (a warranty copy of a split sale). Rejected as a permanent shape; acceptable only
if the owner prefers silence over a stamped explanation.

**C — Leave as-is until the read path lands.** Rejected: the fabrication is live on every split and
credit reprint, and the freeze exists to stop breaking things, not to keep printing them.

## 4. Consequences

- Three call sites (`SalesHistoryScreen`, `RestaurantReceiptsScreen`, `TableManagementScreen`)
  converge on one reprint-argument builder.
- One or two new Fluent keys (the `REPRINT` stamp and the unavailable-tender statement) in every
  locale bundle; the i18n gates cover them like any other string.
- A split reprint may look emptier than it does today; that is the point.

## 5. What this ADR does NOT decide

- Whether reprinting needs its own permission (`receipts:reprint`).
- Whether an archived copy must be byte-identical to the original at checkout time.
- How the cloud-side email report shows tenders (it reads PG `sales`/`payments`, unrelated to this
  paper path).

## 6. Status of the underlying finding

`REPRINT-FABRICATES-TENDER-01` is **PARTIAL** (2026-12-25): D2 shipped the honest copy
(`c0c14c6f8`); D3's read path closes it with its parity pin and is scheduled in Wave 3
slice 1a. This ADR remains the record of why the copy stamps rather than invents. Current-state addendum (2026-12-31): D2's tender row now applies to completed sales only — reprinting a non-completed sale (voided, pending, active, or unrecognised status) stamps `REPRINT — <localized status>`, prints no tender row and no tenders-unavailable line, since the recorded tender survives a void and an unstamped copy would read as proof of a reversed payment. A refund leaves the status `completed`, so it carries its own stamp: any refunded quantity stamps `REPRINT — Refunded` (localized), a fully refunded sale prints no tender row and no tenders-unavailable line, and a partial refund keeps the recorded tender row.

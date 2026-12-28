---
num: 77
area: reports
title: "ADR-77: A total names one currency — aggregates group, they never add across currencies"
status: ACCEPTED (2026-12-25) — owner ruling (Option A, group by currency); implementation scheduled Wave 3 slices 1b/2a
---

# ADR-77: A total names one currency — aggregates group, they never add across currencies

**Status:** ACCEPTED (2026-12-25) — owner ruling, Option A: aggregates group by currency; conversion, if ever shown, is a dashboard presentation choice on top. Implementation is scheduled as Wave 3 slices 1b (shift drawer, 2027-01-04–08) and 2a (staff analytics DTO + card, 2027-01-11–15) in `docs/plans/_backlog/plan-wave3-post-freeze-scheduling.md`; acceptance is not implementation, and both findings below stay OPEN until D2/D3 land with their pins. The sections below are the record as proposed; this line and §6 carry the outcome.
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** reports lane after the ruling
**Related:** `SHIFT-DRAWER-CURRENCY-MIX-01`, `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` (`docs/records/findings/audit-open-findings.md`), `crates/kasirmu-core/src/db/shifts.rs:524-534` (breakdown groups by `p.method` alone, `GROUP BY p.method` at `:531`), `:725-734` (`ShiftPaymentBreakdown` has `method`/`count`/`total_minor`, no currency), `crates/kasirmu-core/src/db/reports/` (staff analytics), `ui/src/features/analytics/cards/StaffCard.tsx`
**Tags:** reports, money, multi-currency, shifts, analytics, freeze

---

## 1. Context

Two surfaces still add across currencies, both measured on 2026-12-23:

- **The shift drawer.** One shift, one USD cash sale (5 000 minor) and one IDR cash sale (500 000
  minor): `get_shift_report(...).payment_breakdown == [("cash", 505000)]`, and `close_shift`'s
  expected drawer sums the same way. The query groups by `p.method` alone
  (`shifts.rs:524-534`, `GROUP BY p.method` at `:531`); `ShiftPaymentBreakdown` (`:725-734`) and `shifts` itself have no currency
  column, so the drawer cannot tell a USD dollar from an IDR rupiah.
- **Staff analytics.** `staff_analytics_summary` returns `sale_total_minor = 512 000` for a cashier
  whose sales were USD 7 000 + USD 5 000 + IDR 500 000 — three sales, two currencies, one number —
  while the same shift's `shift_sales_minor` reads 505 000.
- **Siblings already ruled the other way.** The AR ageing and payables sweeps landed per-currency
  buckets (`ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01`'s neighbours), which is why these two stand out:
  the repo has a precedent, not a void.

The `payments` table already carries `currency` (`20260813_init.sql:364-371`), so the drawer is a
grouping fix; the staff DTO needs a shape change, not a migration.

## 2. The decision

**D1 — A total names one currency.** Any aggregate shown as money either groups by currency or
converts through a stored, named rate; a bare sum across currencies is a defect, not a rounding
artefact.

**D2 — The shift drawer groups by `(method, currency)`.** No schema change: the payments rows carry
the currency. `ShiftPaymentBreakdown` gains a `currency` field and one row per pair; `close_shift`'s
expected drawer becomes a per-currency set. A mixed-currency shift is then readable
(`cash USD 5 000`, `cash IDR 500 000`) instead of arithmetically nonsense.

**D3 — Staff analytics returns per-currency totals.** `staff_analytics_summary` and
`staff_analytics_daily` carry a currency on each money field (or a rows-per-currency shape); the
card renders one line per currency rather than ranking cashiers by a cross-currency number.

**D4 — Mixed-currency shifts are allowed and visible, not hidden.** Filtering the drawer to a
guessed currency was explicitly rejected in the register: hiding real money is worse than showing it.
If the product later declares single-currency-per-shift, that is a checkout rule (ADR-sized on its
own), not a report filter.

**D5 — Pins.** One two-currency shift pins the per-currency drawer rows and their sum-of-rows
property; one mixed-currency cashier pins the per-currency staff totals, and asserts no field equals
the cross-currency sum the defect produced (505000 / 512000).

## 3. Options considered

**A — Group by currency everywhere (recommended).** D1–D5. No migration; two DTO changes, one query
change, two screens and their i18n. The precedent is the AR/payables sweeps.

**B — Convert to the store currency at a stored rate.** Also defensible and sometimes preferred for
dashboards, but it needs a rate source and a decision about which instant's rate a historical total
uses; the drawer in particular must show what is actually in the till, in the currency it is in.
Rejected for the drawer; left open for the dashboard as a presentation choice on top of A.

**C — Declare single-currency-per-shift and refuse mixed sales.** A checkout rule that touches the
sale path and the money invariants; out of scope under freeze and a different decision.

## 4. Consequences

- `ShiftPaymentBreakdown` and the staff analytics DTOs change shape: bridge commands, IPC parity
  maps, the two shells' screens and both locales move together. That is why the implementation is
  post-freeze, not in this window.
- The drawer's own arithmetic becomes checkable per currency; `close_shift` keeps its single expected
  total only if the owner chooses B for the dashboard.
- Register entries `SHIFT-DRAWER-CURRENCY-MIX-01` and `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` close
  together when D2/D3 land with their pins.

## 5. What this ADR does NOT decide

- Which currency a dashboard *converts* to, if any (the presentation question behind Option B).
- Whether `shifts` gains a currency column later (only needed if a shift is declared single-currency).
- The cloud email report's own grouping (it reads PG tables and follows the same D1 rule, but its
  DTOs are a separate surface).

## 6. Status of the underlying findings

Both stay **OPEN** until D2/D3 and their pins land. The owner ruled the two as one principle on
2026-12-25 (Option A); "just filter the drawer" remains visibly the rejected option, for the right
reason: it would hide money rather than label it. No code has moved under this record yet.

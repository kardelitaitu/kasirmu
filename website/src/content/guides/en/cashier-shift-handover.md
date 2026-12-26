---
title: "Cashier Shift Handover: Count, Reconcile, Hand Over"
description: "Run a clean cashier shift handover: opening float, expected cash, counted drawer, variance handling, and a worked example that reconciles exactly."
target: "cashier shift handover"
commercialParent: "features"
pair: "cara-serah-terima-shift-kasir"
updated: "2026-12-25"
order: 17
---

A shift handover is the moment one cashier's drawer becomes another cashier's responsibility. Done well, it takes five minutes and nobody argues about money later. Done casually — "there should be about enough in there" — every shortage for the rest of the day belongs to everyone and no one.

The method is the same in a notebook or a POS: agree the opening float, record what moved the drawer during the shift, count what is actually there, and explain the difference before the next cashier touches the till.

## Step 1: Open With a Counted Float

The incoming cashier counts the drawer before selling anything and records that amount as the opening balance. Not the amount the previous shift *said* was there — the amount actually counted, by denomination if the float is large.

Two rules keep this honest. First, one open shift per cashier: if the previous shift was never closed, close and reconcile it before opening a new one, or two people's sales blur into one drawer. Second, a fixed standard float (say $50 in small notes and coins) makes every handover comparable; top up or remove the excess at handover so the next shift always starts from the same number.

## Step 2: Record Everything That Moves Cash

Expected cash at close is not just opening plus sales. Four things move the drawer during a shift:

1. **Cash sales** — only the cash tender. A $20 sale paid $10 cash and $10 card puts $10 in the drawer, not $20.
2. **Cash collected on customer credit** — a regular settling last week's tab in cash adds real money that no sale today explains.
3. **Cash refunds** — money handed back out of the drawer.
4. **Cash payouts** — safe drops, bank deposits, manager pickups, small supplier payments. Record each with amount and reason at the moment it leaves, not from memory at close.

Card, QRIS, and other electronic tenders never touch the drawer, so they never enter the expected-cash figure — they reconcile against the payment provider instead.

Expected cash = opening balance + cash sales + credit collected − cash refunds − cash payouts

## Step 3: Count Blind, Then Compare

At handover, the outgoing cashier counts the drawer *before* looking at the expected figure. Counting toward a known target is how small shortages get "found" in a miscounted stack of notes. Count twice if the first count disagrees with expectation; most variances are counting errors, not missing money.

Worked example from one shift:

| Item | Amount |
| --- | --- |
| Opening balance | $50 |
| Cash sales | + $420 |
| Credit collected in cash | + $30 |
| Cash refunds | − $15 |
| Safe-drop payout | − $200 |
| **Expected cash** | **$285** |
| Counted in drawer | $282 |
| **Difference** | **− $3 (short)** |

Total sales that shift were $680 — $420 cash, $210 card, $50 other — but only the cash tender belongs in the drawer maths. The $3 shortage is small, real, and now attributable to exactly one shift, which is the entire point.

## Step 4: Handle the Variance Before Handing Over

A difference is information, not an accusation. Work through it in order:

- **Recount** by denomination, including under the tray and in the coin section.
- **Check the records**: an unrecorded payout, a refund rung as a void, a credit payment taken but not logged. These explain most overages too — an overage usually means a sale or collection was not recorded, which is its own problem.
- **Write it down**: the closing note records the difference and the likely cause while memories are fresh. "Short $3, recounted twice, possible change error on a large note" is a useful record; a blank note is not.
- **Reset the float** to the standard amount and hand over. The incoming cashier counts and opens their own shift — the handover is complete only when both counts exist.

Patterns matter more than single shifts: the same cashier short small amounts every Friday is a training or process problem to solve, and you can only see it if every shift closed with an honest count. The daily roll-up of these shifts is covered in our [daily store sales report guide](/en/guides/how-to-create-daily-store-sales-report/).

## Where a POS Helps

In kasir.mu, opening a shift records the opening balance against the cashier and terminal, and one cashier cannot hold two open shifts at once. During the shift, cash payouts are recorded with amount and reason as they happen. At close, the cashier enters the counted cash and the system computes expected cash from the formula above — cash tender only, credit collections added, cash refunds and payouts subtracted — then stores the difference as over or short with the closing note. Shift history and the per-shift report (payment breakdown, hourly sales, voids, refunds, payouts) sit behind the shift permissions, so cashiers open and close their own shifts while managers review everyone's.

What the system cannot do is count the drawer. The blind count, the recount, and the honest note are still human habits — the software just makes sure the number you compare against was never a guess. See [features](/en/features/) for the shift and reporting tools, or start with the [daily sales report guide](/en/guides/how-to-create-daily-store-sales-report/) for the end-of-day rhythm these handovers feed, and the [returns and refunds guide](/en/guides/customer-returns-refunds-small-shop/) for the mid-shift refunds that move the drawer.

Who may approve what during a shift? See our [staff roles guide](/en/guides/staff-roles-permissions-pos/).

Cash leaving the drawer mid-shift? See our [safe drops guide](/en/guides/cash-drawer-safe-drops-shift-reconciliation/).

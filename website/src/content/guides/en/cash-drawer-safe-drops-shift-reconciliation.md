---
title: "Cash Drawer Safe Drops and Shift Cash Reconciliation"
description: "Record mid-shift cash payouts so expected cash at shift close is opening float plus cash sales minus safe drops, counted against reality."
target: "cash drawer safe drop shift reconciliation pos"
commercialParent: "pricing"
pair: "cara-setoran-kasir-safe-drop"
updated: "2026-12-26"
order: 33
---

A drawer that only gets counted at closing tells one story: the number is wrong and nobody knows when it went wrong. Safe drops — cash removed mid-shift for the bank or the manager's safe — are where that story usually breaks. Recorded properly, they turn shift closing from an accusation into arithmetic.

## Step 1: Start From a Known Float

Reconciliation needs a starting point everyone agrees on. Count the opening float at shift start and record it, even when it is "always Rp200.000". The day it is not, an unrecorded float makes every later number arguable.

Keep the float boring: small denominations for change, the same target every day. A float that drifts upward quietly becomes uncounted cash sitting in the drawer overnight.

## Step 2: Record Every Payout When It Happens

Each time cash leaves the drawer mid-shift — bank drop, manager pickup, paying a supplier at the door — record the amount and the reason at that moment, tied to the open shift. A payout written down at closing from memory is a guess, and guesses cluster suspiciously close to whatever makes the drawer balance.

Reasons matter. "Bank drop" and "manager pickup" are different stories with different evidence. A payout with no reason is indistinguishable from a shortage that someone explained away.

Worked example: opening float Rp200.000, cash sales Rp3.450.000, one bank drop of Rp2.000.000 at midday. Expected cash at close is 200.000 + 3.450.000 − 2.000.000 = Rp1.650.000. The count comes to Rp1.640.000. The variance is Rp10.000 — small, named, and worth a calm question, not a mystery.

## Step 3: Count Blind, Then Compare

Count the drawer before looking at the expected figure. Counting toward a known target bends the count; everyone who has "found" the missing note after seeing the expected total knows how. Blind count first, then compare, then investigate the difference if there is one.

Record the counted amount as counted, even when it disagrees. Adjusting the count to match expected cash destroys the one signal that tells you whether cash handling is actually under control.

## Step 4: Review Variances as a Pattern, Not an Event

A single small variance is noise: a coin miscount, a note stuck to another. The same variance every Friday, or always on one person's shifts, is information. Review payouts and variances together weekly — frequent large payouts with vague reasons deserve the same attention as repeated shortages.

Set a threshold that triggers a same-day conversation, and keep it the same for everyone. A threshold applied selectively reads as suspicion; applied evenly it reads as procedure.

## Common Mistakes

Paying expenses from the drawer without recording them is the fastest way to make reconciliation meaningless. So is the informal top-up: adding personal cash to cover a shortage so the count matches. Both hide exactly the signal the count exists to produce.

Another classic: one shared drawer across two shifts with no count between them. When the evening count is short, the morning shift cannot clear itself and the evening shift cannot be checked. Count at every handover, however busy the queue looks.

## Where kasir.mu Fits

kasir.mu records cash payouts against the open shift with amount and reason, and computes expected cash as opening float plus cash sales minus payouts, so the closing count compares against arithmetic instead of memory. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [shift handover guide](/en/guides/cashier-shift-handover/) and [daily sales report guide](/en/guides/how-to-create-daily-store-sales-report/); see [pricing](/en/pricing/) for plan details.

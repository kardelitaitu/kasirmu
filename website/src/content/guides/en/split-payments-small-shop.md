---
title: "Split Payments at the POS: Cash, QRIS, and Card on One Bill"
description: "Accept split payments on one sale — part cash, part QRIS or card — with each tender recorded separately so the drawer and reports still reconcile."
target: "split payment pos cash qris card one bill"
commercialParent: "pricing"
pair: "cara-bayar-split-payment-kasir"
updated: "2026-12-26"
order: 28
---

A customer has Rp60.000 in cash for a Rp185.000 bill and wants to put the rest on QRIS. Another table of four wants to split evenly, two by card and two by cash. Split payment is the difference between a smooth checkout and an awkward negotiation at the till — but only if the records stay clean. One sale paid three ways must still reconcile as one sale, with each tender visible on its own.

## Step 1: One Sale, Several Tenders

The clean model is simple: a sale has one total, and payments are separate records against it. Each tender carries its own method and amount, so Rp60.000 cash plus Rp125.000 QRIS sits on the same Rp185.000 sale instead of becoming two fake sales. Reports then answer both questions correctly — revenue counts the sale once, while the cash drawer expectation counts only the cash tender.

That separation is what makes end-of-day reconciliation work. The drawer should contain the cash tenders, the QRIS settlement should match the QRIS tenders, and neither number is polluted by the other. Shops that record a split as a single "mixed" payment lose that check entirely.

## Step 2: Record the Tender State Honestly

Not every tender is final the moment it is recorded. Cash in the drawer is settled immediately. An electronic tender is only as good as its confirmation: a QRIS or card payment with a gateway reference is confirmed, while one recorded without corroboration should stay visibly unconfirmed until settlement proves it. Deferred tenders — open bill, pay later, credit — are pending by definition, not revenue in hand.

Keeping those states distinct protects the books. A split where the cash half is settled and the QRIS half is unconfirmed is a normal, honest state; pretending both are equally final is how small discrepancies become month-end mysteries. Idempotency keys on gateway tenders also matter here: if a cashier retries a timed-out payment, the retry must not charge the customer twice.

## Step 3: Worked Example — Table of Four

Four friends, bill Rp320.000, split evenly at Rp80.000 each: two pay cash, two pay QRIS. The sale records four tenders of Rp80.000 — two settled cash, two electronic. The drawer expectation rises by Rp160.000, the expected QRIS settlement is Rp160.000, and the sale total remains Rp320.000 counted once in revenue.

If one QRIS payment fails mid-split, only that tender is voided or retried; the other three stand. That is the operational advantage over splitting the order itself into four sales, which would break table totals, kitchen flow, and any promotion applied to the whole bill.

## Step 4: Set Rules Before the Rush

Decide the house rules in advance: minimum split amount, whether splits are allowed on discounted bills, and who may void a tender. Train cashiers to confirm the remaining balance out loud after each tender — "Rp80.000 received, Rp240.000 remaining" — because most split errors are arithmetic under queue pressure, not system failures.

Refunds follow the tender, not the sale: a split-paid sale refunded to the original methods keeps the drawer and settlement honest, while refunding everything in cash quietly converts electronic revenue into drawer cash.

## Where kasir.mu Fits

kasir.mu records each tender as its own payment against the sale, with method, amount, gateway reference, and tender state — cash settled, deferred pending, electronic confirmed only with corroboration. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [QRIS guide](/en/guides/how-to-accept-qris-at-pos/) and [table management guide](/en/guides/table-management-open-bills-cafe/); see [pricing](/en/pricing/) for plan details.

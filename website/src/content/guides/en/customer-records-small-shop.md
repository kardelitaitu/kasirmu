---
title: "Customer Records at the POS: History Without Spreadsheets"
description: "Keep customer records with purchase history and loyalty balance at the till, permission-gated, so regulars are recognised without a spreadsheet."
target: "customer records pos purchase history small shop"
commercialParent: "pricing"
pair: "cara-kelola-data-pelanggan-toko"
updated: "2026-12-26"
order: 27
---

Every shop keeps customer knowledge somewhere: a notebook, a chat thread, one senior cashier's memory. It works until that cashier is off, the notebook is full, or a regular asks what they bought last month and nobody can answer. Customer records at the point of sale turn that scattered knowledge into a lookup — name, contact, purchase history, and loyalty balance in one place, attached to real transactions instead of recollection.

## Step 1: Record Less, But Record It Consistently

A useful customer record is small: name, phone or email, and whatever your shop genuinely uses — usual order, delivery address, member tier. Fields nobody fills become fields nobody trusts. Decide the minimum at the till, because a record created in five seconds during a rush beats a perfect profile nobody creates.

Search is the other half. Staff must find the customer by partial name or phone digits while a queue waits; if lookup is slower than asking, staff will ask and the records rot. Paginated search with a total count keeps that lookup fast even after years of records accumulate.

## Step 2: Attach Sales, Not Notes About Sales

The value is history that writes itself. When a sale is attached to a customer, their record gains the transaction — date, total, items — without anyone typing a summary later. Over months that becomes answers: who buys every Friday, whose average basket is growing, which regular has not visited in six weeks.

In kasir.mu, customer history is read-only and bounded per page, so a heavy-spending regular cannot bloat the screen, and it sits behind a customers:view permission. That permission split matters: cashiers can attach a sale to a customer at the till, while browsing everyone's history is a narrower trust.

## Step 3: Put Loyalty Beside History

Points only motivate when the balance is visible at the moment of payment. A customer record that shows points, lifetime points, and tier next to purchase history lets staff answer "how many points do I have?" from the same screen that rings the sale — no separate app, no printed card arithmetic.

Worked example: a regular spending Rp150.000 weekly earns at your configured rate; after ten visits their history shows Rp1.500.000 of purchases and a balance worth a free drink. That pair of numbers is the retention conversation — the history proves the relationship, the balance gives the next visit a reason.

## Step 4: Treat Records as Personal Data

Names and phone numbers are personal data, and customers handed them over for a purpose. Collect what the purpose needs, keep access permission-gated, and delete records on request rather than arguing. A record deleted cleanly is better than a record kept resentfully; the sale history your books need can remain in aggregate reports without keeping a person's details forever.

Review duplicates monthly — the same regular under two spellings splits their history and their points, and both halves look like strangers. Merge by choosing one surviving record and re-pointing future sales to it.

## Where kasir.mu Fits

Customer records in kasir.mu are store-scoped with search, history, and loyalty summary, gated by customer permissions. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Records are the foundation under our [loyalty points guide](/en/guides/loyalty-points-small-shop/) and [gift cards guide](/en/guides/gift-cards-small-shop/); see [pricing](/en/pricing/) for plan details.

For credit sales to regulars, see our [customer credit (kasbon) guide](/en/guides/customer-credit-kasbon-receivables/).

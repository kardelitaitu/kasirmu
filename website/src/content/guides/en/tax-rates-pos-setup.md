---
title: "Setting Up Tax Rates at the POS Without Breaking Receipts"
description: "Configure POS tax rates properly: inclusive vs exclusive pricing, category rates, effective dates, and location scope, so receipts and reports agree."
target: "pos tax rate setup inclusive exclusive pb1 ppn"
commercialParent: "pricing"
pair: "cara-atur-pajak-kasir"
updated: "2026-12-26"
order: 29
---

Tax is where small shops quietly lose money or trust: a rate typed into the wrong field, prices that already include tax being taxed again, or a rate change applied to last month's receipts. The fix is treating tax as configuration with a history — named rates, clear inclusive or exclusive behaviour, and effective dates — instead of a single percentage buried in settings.

## Step 1: Decide Inclusive or Exclusive First

This choice changes every price in the shop. With tax-inclusive pricing, the shelf price already contains the tax: a Rp110.000 item at 10% carries Rp10.000 of tax inside it, and the receipt breaks it out. With tax-exclusive pricing, tax is added at the till: Rp100.000 becomes Rp110.000 payable. Indonesian retail usually displays inclusive prices; some cafes and restaurants add PB1 on top.

Pick one behaviour per rate and label it plainly. The expensive mistake is mixing them — menu prices written inclusive while the POS adds tax again — which overcharges every customer by the rate and is usually discovered by a regular, not by the owner.

## Step 2: Use Category Rates Where Reality Differs

Not everything in a shop is taxed alike. Prepared food, packaged goods, and services can carry different treatment, so rates should attach to categories rather than forcing one global percentage onto every line. A category rate means a new product inherits the right treatment from its category instead of depending on whoever created it remembering a dropdown.

Keep the rate list short and named for humans — "PB1 10%", "PPN 11%", "No tax" — with one clear default. A list of near-duplicate rates is how two branches end up reporting different tax on identical sales.

## Step 3: Date Every Change

Rates change by regulation, and receipts must reflect the rate that applied on the day of the sale. Effective-from and effective-to dates on each rate make that automatic: a new rate starts on its date, the old one ends, and historical reports keep the numbers customers actually saw. Editing a rate in place rewrites history; dating a successor preserves it.

The same discipline applies to scope. A rate can be global, scoped to a legal entity, or scoped to one location — useful when branches sit in different tax regions. Scope deliberately, because moving a rate between scopes can leave the vacated scope without a default.

## Step 4: Guard the Configuration

Tax settings change money, so they belong behind a settings permission, not on the cashier's everyday screen. Deleting a rate that historical sale lines reference should be refused or at least warned about with the reference count, so nobody can orphan last quarter's receipts with one tap.

Worked check before going live: ring a known basket both ways. Three items at Rp50.000 with 10% exclusive tax must total Rp165.000 with Rp15.000 tax shown; the same basket priced inclusive at Rp55.000 each must also total Rp165.000, with the same Rp15.000 broken out. If those two receipts disagree, the configuration — not the cashier — is wrong.

## Where kasir.mu Fits

kasir.mu stores named tax rates with inclusive flag, default marker, category assignment, global/entity/location scope, and effective-date windows, edited behind settings permissions. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [daily profit guide](/en/guides/calculate-daily-business-profit/) and [profit and loss guide](/en/guides/simple-profit-and-loss-statement/); see [pricing](/en/pricing/) for plan details.

---
title: "Product Bundles: Sell Sets Without Discount Chaos"
description: "Build product bundles as one SKU with component quantities and price overrides, price the set against margin, and keep stock honest."
target: "product bundles pos bundle pricing small shop"
commercialParent: "pricing"
pair: "cara-buat-paket-bundling-toko"
updated: "2026-12-26"
order: 26
---

A bundle is a promise: these items together, at this price, in one tap. Done well it raises basket size without training customers to wait for discounts. Done badly it is a margin leak with a cute name — components priced by memory, stock that never quite reconciles, and a set price nobody can explain. The fix is structure: one sellable SKU, named components with quantities, and a price you derived rather than guessed.

## Step 1: Bundle What Customers Already Buy Together

Start from receipts, not imagination. If coffee and a pastry share a basket most mornings, that pair is a bundle candidate; a random slow mover stapled to a bestseller is a clearance problem wearing a bundle costume. Good bundles share an occasion — breakfast set, starter kit, refill pack — so the customer reads the set as convenience, not as a discount negotiation.

Keep the component list short. Two to four items is a set a cashier can explain and a customer can verify at a glance. Every extra component multiplies stock-outs: the bundle is only sellable while every component is available, so a six-item set inherits six chances to be unavailable.

## Step 2: Give the Bundle Its Own SKU

In kasir.mu a bundle is a single SKU that groups component products, each with its own quantity. That matters at the till: the cashier scans or taps one item, the receipt shows one named set, and reporting can tell bundle sales apart from the same items sold loose. Reusing a component's SKU for the set, or ringing components manually with an ad-hoc discount, destroys that distinction within a week.

Name the bundle for the occasion, not the contents list — "Paket Sarapan" sells; "Kopi+Susu+Roti" reads like a stock code. The description field is where the contents belong, because that is what prints and what new staff read when a customer asks what is inside.

## Step 3: Price the Set Against Margin, Not Against Hope

A bundle price can override the sum of components, and each component can carry its own price override inside the set. Use that deliberately. First add up component prices, then decide the set discount as a percentage of margin, not of revenue: on a Rp60.000 set at 40% margin you have Rp24.000 of margin, so a Rp5.000 bundle saving returns about a fifth of it while pulling the full basket through. A Rp10.000 saving returns over 40% and needs volume to justify itself.

Worked example: coffee Rp18.000 plus pastry Rp15.000 sells loose for Rp33.000. As a breakfast set at Rp29.000 the customer saves Rp4.000, and if the pair's combined cost is Rp19.800, margin falls from Rp13.200 to Rp9.200 per set. That trade only wins if the set converts customers who would have bought coffee alone — track set sales against solo coffee sales for two weeks before calling it a success.

## Step 4: Keep Components Honest

Quantities are part of the definition: two shots, one pastry, one cup. When a component's recipe or size changes, update the bundle the same day, or the set quietly becomes a different product at the old price. Deactivate a bundle rather than deleting it when it ends — inactive bundles stop selling while history stays readable, which is what you want when comparing this season's set against last season's.

Permissions matter here too. Creating and editing bundles sits behind product permissions, so the person who can invent a set price is not automatically every cashier. Review active bundles monthly: any set that sells less than its components did loose is shelf decoration, not merchandising.

## Where kasir.mu Fits

Bundles in kasir.mu are store-scoped, permission-gated, and priced in minor units with an optional bundle-level override and per-component overrides. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair bundles with the guardrails in our [promotions guide](/en/guides/promotions-discounts-small-shop/) so a set and a sale week do not stack into a loss, and check [pricing](/en/pricing/) for plan details.

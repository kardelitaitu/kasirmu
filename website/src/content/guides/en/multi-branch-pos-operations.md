---
title: "Running a Multi-Branch Shop Without Losing Control"
description: "Run two or more branches without losing control: per-location stock, transfers, shared catalogue, plan limits, and honest multi-branch trade-offs."
target: "multi branch pos operations"
commercialParent: "pricing"
pair: "cara-kelola-kasir-multi-cabang"
updated: "2026-12-25"
order: 20
---

Opening a second branch doubles more than rent. It doubles the ways stock, cash, and prices can quietly disagree with each other — unless each branch is a first-class location in your system, not a second copy of the first shop with its own spreadsheet. The discipline that works is simple to state: one catalogue, stock counted per location, every movement between branches recorded, and a layout you can copy instead of rebuild.

## Step 1: Model Each Branch as a Location

Give every branch its own location record, with its own registers, workspaces, and stock. A sale at branch A deducts branch A's shelf, a refund restocks the location the original sale deducted from, and a shift count belongs to the drawer it happened in. When locations blur together, every later number — margin, shrinkage, reorder point — blurs with them.

Check your plan before you sign the lease. In kasir.mu the location quota is part of the tier: Free and Plus cover one location, Pro covers two, Premium five, and Enterprise is unlimited, with registers per location capped the same way (1, 2, 5, then unlimited). A warehouse or stock room node is a Premium feature — below Premium the allowance is zero, not one. The [pricing page](/en/pricing/) lists the current limits; the topology editor flags anything over your limits before you apply it, so you find out at the desk, not at the counter.

## Step 2: Copy the Layout, Then Compare

Branch two should start as a copy of branch one, not a fresh invention. Save the working layout as a template, or export a branch topology and import it at the new site: registers, kitchen display, printers, and the wires between them arrive together. Then use the compare view to see exactly where branches differ — a missing printer here, an extra register there — instead of discovering differences during the lunch rush.

Layout changes deserve the same audit trail as money. Every applied topology is recorded with who applied it and when; you can preview a past layout over the current one, restore it as an unsaved draft, and pin a known-good deploy so it survives pruning. Applying a restored layout records a new deploy rather than rewriting history, so "what changed on Tuesday" stays answerable. Only managers and owners can apply; everyone else sees a view-only canvas.

## Step 3: Move Stock by Transfer, Never by Vanishing

The classic multi-branch leak is informal stock movement: a box carried from branch A to branch B, recorded nowhere, so A looks short and B looks over at opname. Record it as a transfer instead — lines with quantities, sent from one location, received at the other. While goods are on the road they sit in an in-transit state, owned by neither shelf, which is exactly the truth.

Receiving is where honesty gets tested. Count what actually arrives and record the received quantity per line, not the sent quantity: a transfer of 24 that arrives as 22 should land as 22, with the difference visible as a discrepancy to chase, not absorbed silently into stock. Gate the whole flow behind its own permission — moving stock between branches is an inventory decision, not a cashier convenience — and cancel transfers that will never ship instead of leaving them in transit forever.

## Step 4: Keep Selling When a Branch Goes Offline

Branches fail independently: one site's internet drops while the other trades normally. Each location should keep selling offline and sync when the connection returns, with devices pulling the latest topology on reconnect so a new register appears on every screen without manual setup. What offline cannot do is make two branches' stock instantly consistent — a transfer sent during an outage is only as current as the last sync, so train staff to check before promising a customer that the other branch has it.

## Honest Limits

Multi-branch software removes bookkeeping friction; it does not remove management. Someone still owns the transfer discrepancies, the per-branch opname schedule, and the decision of whether prices stay identical across sites. Consolidated reporting is only as good as the discipline feeding it: if one branch records transfers and the other carries boxes informally, the combined numbers will confidently mislead you.

In kasir.mu, locations, registers, and warehouses are modelled in a visual topology editor with per-branch templates, compare, and deploy history; stock is tracked per location, transfers run send/receive with in-transit tracking and per-line received quantities behind the `inventory:transfer` permission, and plan limits are enforced before a layout applies. See [features](/en/features/) for the location tools and [pricing](/en/pricing/) for the tier limits. Start branch two as a copy, record every box that moves, and the second shop stays a branch — not a second business you happen to own.

Moving stock between branches? See our [stock transfers guide](/en/guides/stock-transfers-between-stores/).

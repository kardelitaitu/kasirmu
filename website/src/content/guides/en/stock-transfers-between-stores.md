---
title: "Inventory Transfers Between Stores Without Losing Count"
description: "Move stock between locations with a transfer record: draft, in transit, received quantities checked line by line against what was sent."
target: "stock transfer between stores pos"
commercialParent: "pricing"
pair: "cara-transfer-stok-antar-toko"
updated: "2026-12-26"
order: 32
---

Two stores sharing stock by chat message works until a box goes missing. One branch sends twenty units, the other counts eighteen, and neither side can prove what left the shelf. A stock transfer turns the move into a record with a number, a status, and a receiving check — the same discipline as a supplier order, pointed inward.

## Step 1: Draft the Transfer From the Sending Shelf

Create the transfer at the source location and list each product with the quantity actually being packed, not the quantity the other store asked for. Those two numbers differ often enough — a damaged unit, a miscount, a last-minute sale — that recording the packed quantity is the whole point.

Give the transfer its number in your packing routine: write it on the box. When the box arrives, staff match the physical box to the record before opening it, instead of guessing which delivery it belongs to.

## Step 2: Send It, Then Leave It In Transit

Mark the transfer sent when the box physically leaves. From that moment the stock is in transit: no longer sellable at the source, not yet sellable at the destination. That in-between state is honest, and it stops both stores from counting the same units in their available stock.

Resist receiving the transfer early to "get ahead of paperwork". Receiving before the box arrives makes the destination's stock look healthy while the shelf is still empty, and a lost box then surfaces weeks later as a mystery shortage.

## Step 3: Receive Against the Lines, Not the Total

At the destination, count each line and record the received quantity per product. A transfer of twenty units across four products can total twenty and still be wrong — six of one, four of another. Line-by-line receiving is what makes a short or swapped delivery visible the same day.

Worked example: Store A sends 24 bottled teas and 12 coffee beans. Store B receives 24 teas and 10 beans. The transfer closes with the bean line short by two, named on the record with who received it and when. That is a phone call about two bags, not a month-end argument about shrinkage.

## Step 4: Cancel Cleanly Instead of Deleting

Plans change: the destination no longer needs the stock, or the source discovers it cannot spare it. Cancel the transfer while it is still a draft or pending, so the record shows the decision. Deleting would erase the evidence that anyone ever planned the move, and the next stocktake inherits the confusion.

Once a transfer is in transit, cancellation is no longer the tool — the box is real and moving. Receive it, or send it back as a new transfer in the opposite direction with its own number.

## Common Mistakes

The classic failure is informal borrowing: a staff member carries stock between stores in a bag with no record at all. Both inventories are then wrong in opposite directions, and the next opname at each store "finds" errors that cancel out only if someone remembers the bag.

Almost as common is receiving from memory at the end of the day. Counts done hours after unpacking are guesses wearing a uniform. Receive at the shelf, box open, record in hand.

## Where kasir.mu Fits

kasir.mu stock transfers carry a transfer number, source and destination locations, per-line sent and received quantities, and a draft to pending to in-transit to received or cancelled lifecycle, with who created and who received each move. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [multi-branch guide](/en/guides/multi-branch-pos-operations/) and [purchase orders guide](/en/guides/purchase-orders-supplier-restocking/); see [pricing](/en/pricing/) for plan details.

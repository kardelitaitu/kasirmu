---
title: "Setting Up a Kitchen Display That Keeps Up at Rush Hour"
description: "Route orders to kitchen stations, move tickets from preparing to ready to served, and keep the pass honest when the lunch rush hits your cafe."
target: "kitchen display system cafe"
commercialParent: "pricing"
pair: "cara-pakai-layar-dapur-kafe"
updated: "2026-12-26"
order: 22
---

Paper tickets fail in a predictable way: they arrive out of order, fall off the rail, and nobody can tell whether the kitchen saw the modification or the original. A kitchen display system (KDS) replaces the rail with a queue every station can see — but only if the routing and the ticket discipline are set up before the rush, not during it.

## Step 1: Route by Station, Not by Shouting

Split your menu by where it is made: drinks to the bar, hot food to the kitchen, cakes to the pass. In kasir.mu, each product carries a kitchen zone, and routing rules can override the zone per line — the highest-ranked matching rule wins, and anything unmatched falls back to the product's zone. A display with no station binding receives everything, which is the right default for a one-screen cafe and the wrong one for a three-station kitchen.

Plan for the gaps. If a station has no display claiming it, orders broadcast to all displays rather than vanishing — a ticket seen twice is recoverable, a ticket seen by nobody is a refund. Test routing with a real mixed order before service: one drink, one hot item, one cake, and confirm each lands where its maker stands.

## Step 2: Work the Ticket States Honestly

A ticket moves from preparing to ready to served, and each move should mean something physical: preparing when work starts, ready when the plate is on the pass, served when it leaves. If staff tap through states to clear the screen, the display becomes decoration and the counter stops trusting it — then the shouting comes back.

Mistakes need a way back that does not rewrite history. A served ticket recalled to preparing or ready uses a dedicated recall path, so the pass can recover a wrongly-cleared ticket without resurrecting orders that genuinely left. Viewing and updating tickets are separate permissions: the counter can watch the queue without being able to clear the kitchen's work.

## Step 3: Size the Setup to Your Plan

Kitchen displays are a plan feature, not an afterthought. In kasir.mu the Pro plan includes two Kitchen Display screens, Premium and Enterprise are unlimited, and the Restaurant Starter bundle pairs the POS with a Kitchen Display for cafes starting out. Count your stations honestly — a second screen at the pass is usually worth more than a bigger first screen, because the person plating and the person cooking rarely stand in the same place.

The display itself runs in the app on your counter hardware: today that is an Apple Silicon Mac, with Windows PCs and Android tablets coming soon. It is not a browser page you open on any tablet — plan the hardware as part of the station, the way you would plan the printer. Our [POS hardware guide](/en/guides/pos-hardware-requirements-small-shops/) covers the counter side.

## Step 4: Rehearse the Rush Before It Happens

## What to Watch in the First Week

The display gives you numbers paper never did: how long tickets sit in preparing, which station backs up first, and how often recall gets used. Read them as staffing signals, not blame. If drinks queue while the kitchen idles, your routing or your roster is wrong, not your barista. If ready tickets wait longest, the bottleneck is the pass — running food — and a second screen there or a dedicated runner fixes what another cook will not. Review the pattern at the end of the first week, adjust stations and rules once, and then leave the setup alone long enough for the team to build muscle memory around it.

Run a mock rush with staff ordering from the menu's awkward corners: modifications, split bills, a recalled ticket, an item routed to a station whose display is off. The failures you find in rehearsal are free; the same failures at 12:15 on a Saturday cost refunds. Pair the display with the order discipline in our [cafe rush-hours guide](/en/guides/cafe-order-management-rush-hours/), and check [pricing](/en/pricing/) for the screen limits on each plan. A KDS does not make the kitchen faster — it makes the queue visible, and visible queues get worked.

Tickets need a destination the floor agrees on: our [table management guide](/en/guides/table-management-open-bills-cafe/) is the other half of that state.

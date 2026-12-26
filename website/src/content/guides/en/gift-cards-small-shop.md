---
title: "Selling Gift Cards Without Losing Track of the Money"
description: "Issue, top up, redeem, and freeze gift cards with balances you can trust, and treat unspent value as the liability it is."
target: "gift cards small shop pos"
commercialParent: "pricing"
pair: "cara-jual-gift-card-toko"
updated: "2026-12-26"
order: 23
---

A gift card is cash you collected today for goods you hand over later. That sentence is the whole discipline: every card sold is a liability on your books until it is redeemed, and every redemption is revenue you already banked. Shops get hurt when they treat card sales as profit in December and then feel robbed when the cards come back in January. The fix is boring and total — track each card's balance in the same system that rings the sale, and never let the balance live on paper.

## Step 1: Issue Cards Like Money, Because They Are

Decide denominations against your average basket, not round-number habit. If your average basket is Rp120.000, a Rp100.000 card almost guarantees the recipient adds cash on top, while a Rp50.000 card often becomes a discount on a purchase that would have happened anyway. Offer two or three denominations at most; a wall of choices slows the counter and fragments your liability tracking.

In kasir.mu, issuing, managing, and redeeming gift cards are separate permissions. The cashier who sells a card does not automatically gain the ability to look up balances, freeze cards, or spend stored value — that separation matters because a balance lookup plus a quiet redemption is exactly how stored value walks out of a shop. Give issue rights widely, manage and redeem rights narrowly, and review who holds them whenever staff change.

## Step 2: Redeem Partially, Top Up Deliberately

Recipients rarely spend exactly the card value. A card that can only be spent in one transaction forces awkward basket-building and angry customers at the till. In kasir.mu a redemption is bound to a specific sale and recorded against the card, so partial spends leave a real remaining balance rather than a handwritten note on the card. Redemption is also idempotent per sale: retrying the same redemption against the same sale returns the original transaction instead of draining the card twice, which is the failure mode that turns a network hiccup into a dispute.

Top-ups extend the same logic. A customer adding Rp50.000 to an existing card is cheaper to serve than issuing a new one, and the balance stays in one place. Set a house rule for top-ups on cards near expiry, because adding money to a card that expires next week creates a complaint with a receipt attached.

## Step 3: Expiry and Freezing Are Policy, Not Decoration

If you set an expiry date, say it at the counter and print it where the recipient will see it. In kasir.mu an expired card is refused at redemption and at top-up — the money paths check expiry identically, so nobody can revive a dead card by adding a small top-up. Choose expiry windows your customers would call fair if the roles were reversed; a card that dies in ninety days buys you one argument per card.

Freezing is the lost-card tool. When a customer reports a card lost or stolen, freezing it stops further spending while you sort out identity and reissue. Because freeze and unfreeze sit behind the manage permission, a frozen card cannot be quietly thawed at the till. Keep a simple log of freeze requests — date, card, who asked — so a pattern of "lost" cards from the same person becomes visible.

## Step 4: Count the Liability Every Month

Once a month, list outstanding cards and total the unspent balance. That number is money you owe in goods. If it grows faster than sales, you are selling future margin at today's prices; if cards sit unredeemed for a year, some will never return, but you may not book that hope as income until your policy and local rules say the liability ends. Compare redemptions against the month the cards were sold, not the month they were spent, or December will always look brilliant and January always look broken.

## A Worked Example

Say you sell 200 cards at Rp100.000 in December: Rp20.000.000 collected, Rp20.000.000 owed. If 70 percent redeem in January against baskets averaging Rp130.000, that is 140 redemptions covering Rp14.000.000 of card value plus roughly Rp4.200.000 of fresh cash on top. The remaining 60 cards are Rp6.000.000 of liability still on your books — not profit, not yet. A shop that spent the December cash as profit feels January as a loss; a shop that carried the liability feels it as a busy month with a cash top-up. Same cards, same customers, opposite conclusions.

Gift cards sit beside two neighbours that answer different questions: [promotions](/en/guides/promotions-discounts-small-shop/) buy behaviour this week, and [loyalty points](/en/guides/loyalty-points-small-shop/) buy return visits over months. A gift card buys a new customer, delivered by an existing one. See [pricing](/en/pricing/) for current plan details, and run the counter today on an Apple Silicon Mac — Windows and Android are coming soon.

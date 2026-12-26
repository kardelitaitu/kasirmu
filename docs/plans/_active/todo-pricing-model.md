# Pricing Model: Indonesia and Global

<!-- Created 2026-12-07. Deferred commercial plan; do not rename to done- until the pricing decision and its acceptance work are complete. -->

**Status:** TODO — discussion captured for later implementation

**Owner:** Product / commercial owner

**Scope:** Subscription packaging and price books for Indonesian and global markets

**Acceptance:** Owner approves the price book, billing unit, quota matrix, tax display, payment-fee treatment, migration policy, and launch experiment plan. No implementation is required while this document remains a TODO.

## Objective

Make kasir.mu affordable for Indonesian merchants while establishing a credible global price ceiling. Use a location-based billing model because the merchant's value and operational complexity grow primarily with the number of locations.

Keep the product promise that essential operations are not held hostage by the subscription: checkout, offline operation, basic inventory, receipts, and basic reporting remain available in Free.

## Current baseline

The current public price book is:

| Plan | Indonesia / month | Global / month | Current scope |
|---|---:|---:|---|
| Free | Rp0 | $0 | 1 location, 1 register, offline checkout, static + dynamic QRIS |
| Plus | Rp49.000 | $4.99 | Cloud sync, 2 registers, dashboard |
| Pro | Rp99.000 | $9.99 | 2 locations, 5 registers per location, KDS, analytics |
| Premium | Rp399.000 | $39.99 | 5 locations, unlimited registers, warehouses, loyalty, automation |
| Enterprise | Custom | Custom | White-label, custom hardware, SLA, private cloud |

Source: `docs/guides/user/subscription-tiers.md` and the pricing table in `README.md`.

## Proposed commercial model

### Billing unit

- The account/workspace is free and provides administration, identity, and billing.
- A location is the primary billable unit.
- Each location selects Starter, Growth, or Scale.
- Registers, KDS screens, warehouses, and custom integrations are add-ons.
- Allow mixed plans so a merchant can run a small satellite location on Starter and a restaurant or flagship location on Growth/Scale.
- Do not charge a percentage of sales. Payment-provider fees remain separate and transparent.

### Indonesia price book

Use IDR as an independent local-market price book rather than converting USD at the current exchange rate.

| Plan | Monthly price per location | Annual price | Intended customer |
|---|---:|---:|---|
| Free | Rp0 | — | One small shop testing the product |
| Starter | Rp49.000 | Rp490.000 | One location needing sync and a second register |
| Growth | Rp99.000 | Rp990.000 | Growing retail, café, or restaurant location |
| Scale | Rp149.000 | Rp1.490.000 | Location needing advanced reporting, warehouse, loyalty, or automation |
| Enterprise | Custom; target from ~Rp1M/account | Custom | Larger chains, SLA, private cloud, or integrations |

Recommended volume discounts:

- 2–5 locations: 10% off
- 6–20 locations: 20% off
- 21+ locations: negotiated price and contract support terms

Prices should be displayed as tax-inclusive or clearly labelled as excluding PPN; choose one convention and apply it consistently across the website, checkout, invoices, and license activation.

### Global price book

Use USD and charge per location. Keep the global book materially higher than the Indonesian book because support, payment infrastructure, and willingness to pay differ by market.

| Plan | Annual billing | Monthly billing | Intended customer |
|---|---:|---:|---|
| Free | $0 | $0 | One location, basic offline POS |
| Starter | $9/location | $12/location | Small business needing sync and basic management |
| Growth | $19/location | $24/location | Multi-register or restaurant operation |
| Scale | $39/location | $49/location | Advanced reporting, locations, warehouses, automation |
| Enterprise | Custom | Custom | White-label, SLA, private cloud, integrations |

Annual billing should provide approximately two months free. Local taxes/VAT should be added or displayed according to the buyer's jurisdiction.

## Add-on candidates

Validate these prices with pilots before making them contractual:

| Add-on | Indonesia test | Global test |
|---|---:|---:|
| Additional register | Rp15.000/location/month | $2/register/month |
| Additional KDS screen | Rp25.000/month | $4/month |
| Warehouse | Rp49.000/month | $7/month |
| Custom integration | Quoted | Quoted |

Do not use add-ons to restrict the basic sale, inventory, receipt, or offline workflows.

Support is not sold as an add-on or tier differentiator until a staffed faster
lane exists; Enterprise SLA terms remain contractual.

## Market reference points

These are directional references, not direct like-for-like comparisons:

- Qasir Pro is listed at Rp699.000 per 12 months, with Pro Plus at Rp1.199.000 per 12 months: [Qasir pricing](https://qasir.id/qasir-pro).
- Olsera lists annual Basic, Premium, and Pro prices of Rp1.288M, Rp1.988M, and Rp2.688M: [Olsera pricing](https://www.olsera.com/id/pricing).
- Moka lists Rp299k, Rp499k, and Rp799k per outlet/month: [Moka pricing](https://www.mokapos.com/en/pricing/).
- majoo lists Starter, Advance, and Prime at Rp249k, Rp499k, and Rp999k per outlet/month: [majoo guidance](https://majoo.id/panduan-pengguna).
- Global reference points include Square at $49/location for Plus and $149/location for Premium, and Shopify's $39 base plan plus $89 per POS Pro location: [Square pricing](https://squareup.com/us/en/point-of-sale/software/pricing), [Shopify POS pricing](https://www.shopify.com/pos/pricing).

## Implementation constraints

- Keep internal plan identifiers stable (`free`, `plus`, `pro`, `premium`, `enterprise`) to avoid breaking license, quota, webhook, and billing logic. Display names may change to Starter/Growth/Scale later.
- Update the authoritative tier document, website pricing pages, Paddle/Midtrans price maps, license-server quota logic, checkout metadata, invoices, and plan-gating tests together.
- Preserve grandfathering for existing paid customers when prices or quotas change.
- Indonesia should use local payment routing and fixed IDR prices; global customers should use USD billing and supported international payment methods.
- Treat QRIS, Stripe, and other payment integrations as country-availability capabilities, not universal tier guarantees.

## Experiments and decisions to make later

- A/B test Indonesia Growth at Rp99k vs Rp149k per location.
- Test Scale at Rp149k vs Rp199k per location for multi-location customers.
- Measure conversion, paid-location activation, expansion locations, churn, support cost, and gross margin—not only signup conversion.
- Decide whether annual pricing is the default selection in both markets.
- Decide whether the price display is tax-inclusive in Indonesia and tax-exclusive globally.
- Define the exact location meaning: physical store, workspace, warehouse, or sales terminal.
- Decide whether Free permits one permanent location or one location plus a time-limited trial of additional locations.
- Validate the model with at least 5 Indonesian pilot merchants and 3 international prospects before changing production prices.

## Success metrics

- Indonesian paid-location conversion from Free.
- 30-, 90-, and 180-day retention by plan.
- Average revenue per paid location.
- Expansion revenue from additional locations and add-ons.
- Support minutes and infrastructure cost per paid location.
- Gross margin by market and payment route.
- Trial-to-paid conversion and annual-plan adoption.

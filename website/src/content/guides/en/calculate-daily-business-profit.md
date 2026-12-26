---
title: "How to Calculate Daily Business Profit & Revenue"
description: "A practical guide to calculate daily business profit, gross margin, and net revenue. Revenue vs profit, COGS formulas, overhead costs, and POS audits."
target: "calculate daily business profit"
commercialParent: "pricing"
pair: "cara-hitung-omzet-laba-harian"
updated: "2026-12-08"
order: 11
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED (1 finding, 1 line) · FINDING: ":82 listed \"Negative-Margin Safeguards: Prevents staff from applying excessive discounts that reduce sale prices below recorded wholesale acquisition costs\"" — no below-cost floor exists in the product. Discounts are validated only as a 0–100 percentage (`crates/kasirmu-bridge/src/pos/cart.rs:61-66`, `"discount percent must be between 0 and 100"`) and gated by the SALES_DISCOUNT permission, which controls WHO may discount, not HOW DEEP relative to cost; `git grep -rniE 'below_cost|min_price|floor_price|max_discount|discount_limit' -- ui/src crates apps` returns nothing, and `crates/kasirmu-reporting/src/margin.rs:59-63` documents a negative margin as the normal outcome of a below-cost sale. The bullet now says what ships (a 0–100% cap plus a permission gate) and states plainly that below-cost lines are REPORTED, not refused — which is also the more useful point for the page's argument. Adjacent minor fix: ":81 said live margins appear on \"your analytics dashboard\"", but the dashboard is Plus+ (`tier.rs:270-272` `supports_daily_dashboard`); the per-line margin report itself is gated by REPORTS_VIEW, not by tier (`crates/kasirmu-bridge/src/reports.rs:175-182`), so the sentence now names the per-sale margin and reports rather than the dashboard. VERIFIED: the gross-profit and COGS model (`get_sale_line_margins_scoped`, `query_sale_lines_with_margin`), and the arithmetic in the worked examples (recomputed). · Convention note: user-facing Astro page; the footer below is stripped from the built site. -->

Many independent retail shopkeepers, food stall operators, and boutique founders fall victim to a dangerous visual illusion: the cash drawer is overflowing with bills at the end of the evening, foot traffic is steady, and customers keep ordering. Yet when monthly rent falls due, wholesale supplier invoices arrive, or quarterly utility bills are presented, the business checking account is completely empty.

Entrepreneurs describe this exhausting trap as being "busy but broke." The underlying root cause is almost universal: confusing **gross revenue** (total incoming money) with **net profit** (the actual discretionary earnings that truly belong to the business owner).

Knowing how to calculate daily business profit with mathematical accuracy—and isolating it from gross turnover and cost of goods—is the primary financial skill that determines whether a small venture survives or goes bankrupt. This guide breaks down the core financial formulas, walks through a daily retail case study, and demonstrates how to monitor profit margins without tedious manual calculator sessions.

## The Core Breakdown: Revenue vs Gross Profit vs Net Profit

Before tallying daily receipts, you must distinguish between three distinct financial tiers:

### 1. Gross Revenue (Top-Line Turnover)
Gross revenue represents the total monetary value collected from customer sales transactions over a designated period, before subtracting any expenses whatsoever. If your coffee bar sells 60 specialty drinks at $5.00 each today, your gross revenue is $300.00. This figure indicates sales volume, but tells you nothing about financial solvency because material costs have not yet been deducted.

### 2. Gross Profit
Gross profit is the money remaining from revenue after subtracting the direct costs incurred to acquire or manufacture the products sold. This direct expenditure is termed the **Cost of Goods Sold (COGS)**.

$$\text{Gross Profit} = \text{Daily Revenue} - \text{Cost of Goods Sold (COGS)}$$

### 3. Net Profit (Bottom-Line Earnings)
Net profit is the actual cash remaining after deducting all daily operating overheads (rent, wages, utilities, software fees) from your gross profit. This represents the genuine financial return that can be taken as owner salary (*owner's draw*) or reinvested into store expansion.

$$\text{Net Profit} = \text{Gross Profit} - \text{Daily Operating Expenses (OPEX)}$$

## Calculating Cost of Goods Sold (COGS) with Precision

The single most critical step in calculating daily profit is establishing the exact unit cost of every catalog item:

- **For Retail Stores & Grocers:** COGS equals the wholesale acquisition price paid to the distributor plus inbound freight costs per unit. If a wholesale case of 24 snack boxes costs $24.00 ($1.00 each) and retails for $1.75 each, your gross profit per box is $\text{\$1.75} - \text{\$1.00} = \text{\$0.75}$.
- **For Cafes & Food Service:** COGS is derived from individual recipe ingredient bills (*bill of materials*). A single iced latte requires espresso beans ($0.40), oat milk ($0.75), flavored syrup ($0.25), and a disposable cup and lid ($0.30). Total COGS per serving is $1.70.

## Allocating Daily Operating Overheads (Prorated OPEX)

Fixed operational expenses—such as storefront lease payments, commercial electricity, merchant internet, and baseline staff wages—are billed on a monthly cycle. To calculate daily net profit accurately, you must convert these monthly overheads into a prorated daily allocation:

$$\text{Daily Operating Expense} = \frac{\text{Total Monthly Operating Overheads}}{\text{Operating Days per Month}}$$

Consider a small shop open 26 days per month with the following overhead:
- Retail lease: $1,300 / month
- Electricity and water: $390 / month
- Cashier wages: $2,080 / month
- Trash and incidental expenses: $130 / month
- **Total Monthly Overheads:** $3,900
- **Daily Operating Allocation:** $\text{\$3,900} \div 26 = \text{\$150.00 per day}$.

## Real-World Simulation: Calculating a Single Day's Net Profit

Let us apply this financial framework to a typical working day at an independent coffee shop:

1. **Daily Gross Revenue:** The counter serves 120 customer orders at an average ticket size of $6.50.  
   $$\text{Daily Revenue} = 120 \times \text{\$6.50} = \text{\$780.00}$$
2. **Total Cost of Goods (COGS):** Average ingredient cost per ticket is $2.10.  
   $$\text{Total COGS} = 120 \times \text{\$2.10} = \text{\$252.00}$$
3. **Calculate Daily Gross Profit:**  
   $$\text{Gross Profit} = \text{\$780.00} - \text{\$252.00} = \text{\$528.00}$$  
   *Gross Profit Margin:* $(\text{\$528.00} \div \text{\$780.00}) \times 100\% = 67.7\%$.
4. **Calculate True Daily Net Profit:** Deduct prorated daily overhead ($150.00).  
   $$\text{Net Profit} = \text{\$528.00} - \text{\$150.00} = \text{\$378.00}$$

This calculation gives the founder total financial clarity: of the $780.00 collected in the drawer that day, the true take-home earnings are $378.00. Reconciling this figure against physical cash counts prevents cash shrinkage; review our standard cash audit procedures in [how to create a daily store sales report](/en/guides/how-to-create-daily-store-sales-report/).

## The Perils of Manual Profit Estimation

Attempting to estimate profit margins using handwritten ledger notebooks or arbitrary mental markups leads to severe financial blind spots:
1. **Unrecorded Spoilage and Breakage:** Damaged inventory and expired perishables written off without tracking directly erode gross margin. Explore stock audit best practices in our guide on [grocery store inventory management](/en/guides/grocery-store-inventory-management/).
2. **Blended Margin Distortion:** Retailers stock varied items spanning 10% to 60% gross margins. Calculating a rough single average produces fictitious profit figures that mask unprofitable product lines.
3. **Wasted Evening Hours:** Spending an hour every night multiplying unit wholesale costs across hundreds of receipts steals valuable recovery time from the owner.

## Automated Margin Visibility with kasir.mu

The point-of-sale software from kasir.mu automates retail margin calculations instantly at checkout:
- **Real-Time Gross Profit Tracking:** Every sale automatically references the underlying COGS stored in your master inventory database, showing live profit margins on each sale and in your reports.
- **Discount Control, Not a Cost Floor:** Discounts are capped at 0–100% and gated by a discount permission you assign per staff role, so only the people you authorise can discount at all. The till will not refuse a sale below cost — instead every below-cost line carries a negative margin in the report, which is what makes the loss visible instead of invisible.
- **Transparent and Predictable Overhead:** Software licensing costs should never eat into your hard-earned margins. Explore our straightforward, fee-free subscription options on our [pricing plans page](/en/pricing/).

By isolating top-line revenue from net earnings, tracking cost of goods sold with discipline, and leveraging automated POS reporting, small business founders protect their cash reserves and build an enterprise primed for sustainable long-term profitability.

For cafes, the COGS side starts at the recipe: our [cafe menu costing guide](/en/guides/cafe-menu-costing-food-cost/) works a latte example from ingredient prices to a target food-cost percentage.

Daily profit is the habit; the monthly statement is the verdict. Our [simple profit and loss statement guide](/en/guides/simple-profit-and-loss-statement/) assembles a month of revenue, COGS, and operating expenses into one page.

Once daily margin is visible, a loyalty program can be priced against it instead of guessed: see [loyalty points for small shops](/en/guides/loyalty-points-small-shop/).

> last audited 08-12-26 by docs-auditor

Tax collected is not profit — configure rates cleanly first with our [tax rates setup guide](/en/guides/tax-rates-pos-setup/).

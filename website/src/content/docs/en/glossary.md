---
title: Glossary
description: "Plain-language definitions of the POS terms kasir.mu uses: SKU, HPP/COGS, QRIS, kasbon, stock opname, KDS, shift, tender, and more."
category: reference
order: 5
updated: "2026-12-25"
---

Point-of-sale software borrows words from retail, accounting, and
Indonesian shop practice. This page defines the terms kasir.mu uses, in
the sense the app uses them, so a label on screen never needs guessing.

## Products and stock

- **SKU** (stock keeping unit) — your own code for one sellable item or
  variant, such as `KOPI-250`. Unlike a barcode, you invent it; kasir.mu
  uses it in search, reports, and exports. Bundles get their own
  **Bundle SKU**.
- **Barcode** — the printed code a scanner reads, usually the
  manufacturer's EAN-13. kasir.mu stores a barcode per product and per
  variant and looks the item up when it is scanned.
- **Variant** — one version of a product that differs by size, flavour,
  or similar, with its own price, stock, SKU, and barcode.
- **Bundle** — several items sold together as one line at one price,
  such as a meal set. Stock still comes off each component item.
- **HPP / COGS** — *harga pokok penjualan*, cost of goods sold: what the
  items you sold cost you to buy or make. In kasir.mu the unit cost is
  captured when the sale happens, so margin reports stay true even after
  supplier prices change.
- **Margin** — selling price minus HPP/COGS, often shown as a
  percentage of the selling price. It is not profit: rent, wages, and
  other running costs still come out of it.
- **Stock opname** (stock count) — counting what is physically on the
  shelf and correcting the recorded stock to match. kasir.mu records
  the correction as a stock-count movement, so the difference stays
  auditable. See [Inventory & Warehouses](../inventory/).

## Payments and customers

- **QRIS** — Indonesia's standard QR payment code. One code accepts
  payment from any participating bank or e-wallet app.
- **Static QRIS** — one printed code for the shop; the customer types
  the amount. **Dynamic QRIS** — a fresh code per sale with the amount
  already filled in, so there is nothing to mistype. See
  [Payments & QRIS](../payments/).
- **Tender** — how a payment arrives: cash, QRIS, card, transfer, and
  so on. Reports group money by tender so the drawer can be reconciled
  against each rail.
- **Kasbon** (accounts receivable, *piutang*) — a sale the customer
  takes now and pays for later. kasir.mu tracks the balance per
  customer, records repayments against it, and can write a debt off
  when it will not be collected.
- **Open bill** — an order left unpaid while the customer keeps adding
  to it, typical of table service. **Hold order** parks an order so the
  register can serve the next customer first.

## Counter and kitchen

- **Shift** — one cashier's stretch on one register, from opening the
  drawer with a counted float to closing it. One open shift per
  cashier keeps the money attributable. See
  [Shifts & Reconciliation](../shifts/).
- **Expected cash** — what the drawer should hold at close: opening
  float, plus cash sales and kasbon repayments collected in cash, minus
  cash refunds and payouts.
- **Variance** — counted cash minus expected cash. Positive is over,
  negative is short; either way it is recorded, not hidden.
- **Payout** — cash taken out of the drawer during a shift for a
  business reason, such as a supplier payment or a safe drop, recorded
  with amount and reason so expected cash stays honest.
- **KDS** (Kitchen Display System) — the kitchen screen that queues
  order tickets as pending, preparing, ready, and served, instead of
  printed chits. In kasir.mu it is the **Kitchen Display** workspace.
- **Workspace** — what one screen does: Retail POS, Restaurant POS,
  Kitchen Display, Warehouse, or Admin. One install can run several.
  See [Workspaces](../workspaces/).
- **Terminal / register** — one device running kasir.mu at a counter.
  Terminals are bound to a location and workspace and can carry their
  own feature settings. See [Terminals](../terminals/).

## Sync and licensing

- **Offline-first** — sales, shifts, stock, and settings write to the
  local database first and sync when a connection returns, so a network
  outage never blocks a transaction. See
  [Offline-First Mode](../offline-mode/).
- **Sync queue** — changes waiting to upload. A stuck queue means the
  register has work the cloud has not seen yet; selling continues
  regardless.
- **Grace period** — the window after a paid plan expires during which
  the app keeps working while payment is sorted out, before paid
  features switch off. See [Licensing & Plans](../licensing/).
- **Recovery code** — the 6-digit email code that restores license
  management after a reinstall or a lost register.

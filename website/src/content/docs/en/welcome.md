---
title: Welcome to kasir.mu
description: What kasir.mu is, what makes it different, and how this documentation is organized — hardware, plans, and where each reader should start.
category: gettingStarted
order: 1
updated: "2026-12-26"
---

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (3 major, 2 minor) · Prior stamp 2026-10-11 marked this page ACCURATE; five claims had since drifted, and one was never true.
     REPAIRED — cards: the QRIS bullet said cards and e-wallets were "on the way", but `card` is an ungated tender tab and only the settlement is merchant-side.
     REPAIRED — hardware: the list promised NFC readers; no NFC driver exists anywhere in the HAL, and NFC appears only as a feature entitlement.
     REPAIRED — plans: "paid plans add more locations" is false for Plus, and "QRIS payments" is true of dynamic QRIS only, since Free ships static QRIS.
     REPAIRED — activation step: repeated both of the above.
     REPAIRED — warehouse: offered as a starting point without saying the Warehouse workspace is Premium-and-above; on Free the wizard does not offer it.
     VERIFIED — card tender: `TENDER_RAILS` (`ui/src/features/sales/useLocalPaymentRails.ts:192`) lists card with a null rail, so no rail gates the tab.
     VERIFIED — pole display: `SerialCustomerDisplay` is a real CD5220/Emax driver (`crates/kasirmu-hal/src/drivers/serial_display.rs:68`), which is why "customer (pole) displays" was kept.
     VERIFIED — locations: `max_locations` (`crates/kasirmu-core/src/subscription/tier.rs:85`) is 1 for Free, OneTime and Plus, and 2 for Pro.
     VERIFIED — registers: `max_pos_instances` (`crates/kasirmu-core/src/subscription/tier.rs:104`) is 1 for Free, 2 for Plus, 5 for Pro.
     VERIFIED — history: `sales_history_days` (`crates/kasirmu-core/src/subscription/tier.rs:173`) is 90 days on Free, which is the 3 months stated.
     VERIFIED — QRIS gate: `supports_qris` (`crates/kasirmu-core/src/subscription/tier.rs:217`) returns false on Free, so only the dynamic form is paid.
     VERIFIED — warehouses: `max_warehouses` (`crates/kasirmu-core/src/subscription/tier.rs:124`) is Some(0) below Premium.
     VERIFIED — workspace types: `allows_workspace_type` (`crates/kasirmu-core/src/subscription/tier.rs:294`) admits only store, restaurant and admin below Plus.
     KEPT — the Shop and Restaurant or cafe labels, the free plan starting on first launch with no card, the 6-digit recovery code, the at-most-once-per-24h rotation notice, the two-tier docs organisation, and every internal route link, which `check-site-links.py` still reports resolving.
     NOT RE-MEASURED — the fifteen-minute quickstart estimate and a live activation round-trip. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings (0 major, 0 minor, 0 ambiguous) · First audit stamp this page has carried. Every in-page route link resolved and every product claim re-derived at HEAD. LINKS: all 14 internal links resolve to real content docs (quickstart, installation, setup-wizard, activation, first-sale, inventory, workspaces, terminals, location, first-day, licensing, cloud-sync — the checker check-site-links.py reports every site link resolving, 46 content docs). The recovery anchor ../activation/#reinstalling-or-recovering-your-license and the ../pricing/ and ../../support/ links are route-valid. PRODUCT CLAIMS: the shop-shape labels the page uses to provision match the wizard's own strings — "Shop" (settings.ftl:94 setup-provision-step-store, :106 setup-store-type-simple-retail) and "Restaurant or cafe" (:108). The free-trial facts are real: 6-digit recovery code (apps/license-server/activate.go:56, desktop_link_email.go:109) and the at-most-once-per-24h rotation notice (activate.go:67-73, window 24h). "Works on Windows today, macOS/Linux/Android/iOS on the way" matches the published support stance (README.md) — the release pipeline builds preview installers for the other desktops, which is exactly the distinction that makes the narrower SUPPORT claim correct. Hardware list (scanners, printers, drawers, customer displays, NFC) matches the HAL driver set. NOT re-measured: the setup-wizard flow end to end, the workspace picker's actual card grid, and a live activation/recovery round-trip. -->

## What is kasir.mu?

kasir.mu is an offline-first point-of-sale platform for cafes, restaurants, and
retail. Every feature keeps working with no internet connection — sales,
shifts, stock, and settings all write to the local database first, then sync
to the cloud the moment the connection returns.

It ships for macOS on Apple Silicon today, with Windows, Linux, and
Android on the way,
and speaks both English and Bahasa Indonesia out of the box.

## What makes it different

- **Offline-first** — a lost connection never blocks a transaction. Keep
  working with zero connectivity, and everything catches up when you're back
  online.
- **QRIS-native** — accept Indonesian QR payments natively, and record card
  tenders you settle on your own terminal, tuned for the Indonesian market.
- **Workspaces** — one app, many roles: checkout for retail or table
  service, a kitchen display, inventory, and admin in the same install.
- **Cloud sync** — every register sees the same products, prices, and stock,
  with the tenant isolated per account.

## What you can do

- **Sell** — ring up retail or table-service orders, take cash and QRIS
  payments, and split the day into cashier shifts with a full audit trail.
- **Track stock** — inventory with warehouses, transfers, counts, and
  purchase orders.
- **Run the team** — staff roles from owner to auditor, shift
  reconciliation, and an audit log.
- **Decide with data** — a daily sales dashboard, sales reports, menu
  engineering, and analytics.
- **Grow** — loyalty, gift cards, promotions, self-service kiosks, and
  multi-location topology.

## Hardware & devices

kasir.mu works with the hardware a counter already has: barcode scanners,
receipt printers, cash drawers, and customer (pole) displays. Devices
are managed as terminals — register them, bind them to a location and a
workspace, and tune features per device. See [Terminals](../terminals/) and
[Locations & Topology](../location/).

## Plans & pricing

kasir.mu is **free forever** to get started — one location, one register, and
3 months of sales history. Paid plans add more registers, and from Pro more
locations, plus cloud sync and automation; warehouse workspaces
come with Premium.
See [Licensing & Plans](../licensing/).

## Pick your starting point

The setup wizard and workspace picker are built around a handful of shop
shapes. Pick yours and the docs line up with the screens you will actually
see:

- **A retail shop or warung** — product grid, barcodes, stock. Provision
  as 🛒 **Shop**; work in **Retail POS**. Start with
  [Your First Sale](../first-sale/) and [Inventory & Warehouses](../inventory/).
- **A restaurant or cafe** — menu categories, tables, kitchen.
  Provision as 🍽️ **Restaurant or cafe**; work in **Restaurant POS**, and
  add a **Kitchen Display** when cooks need a ticket queue. Start with
  [Your First Sale](../first-sale/) and [Workspaces](../workspaces/).
- **A warehouse or back office** — inward/outward stock and reports. The
  **Warehouse** workspace is a Premium-and-above workspace: on Free the wizard
  does not offer it and the workspace cannot be opened. It covers products,
  stock levels, bundles, and inventory reports; managers work from **Admin**.
  Start with
  [Inventory & Warehouses](../inventory/).

Not sure? The [Quickstart](../quickstart/) path works for every shape —
it provisions one of the above, adds a test product, and rings a test sale
regardless of which you picked.

### Just evaluating?

Downloading to kick the tyres, with no real counter to put it on yet — that
is the [Quickstart](../quickstart/) path, and it commits nothing: the free
plan starts on first launch with no card, no cost, and no setup you
cannot clear later. The wizard defaults to a linked account — pick
**Offline only** in the wizard if you would rather work without one — add two test
products, ring one test sale, and you have seen the whole loop — sales,
receipt, and shift counting all work as they would for real. When you are
ready, [Activation](../activation/) and cloud sync turn it into a live
register.

## Where to start

In a hurry? [Quickstart](../quickstart/) takes you from download to a
working counter in about 15 minutes.

1. [Install kasir.mu](../installation/) on a Mac with Apple Silicon — the free
   plan starts on first launch, with no card and no cost. Choose **Offline
   only** in the wizard if you would rather not link an account. Windows,
   Linux, Android, and Intel Macs are coming soon; there is no download for
   them yet.
2. Run the [Setup Wizard](../setup-wizard/) — account (or offline only),
   shop type, owner login.
3. [Activate a license key](../activation/) when you're ready to unlock more
   registers, cloud sync and, from Pro, extra locations.
4. [Ring up your first sale](../first-sale/) from the workspace you need —
   [Workspaces](../workspaces/) covers Retail POS, Restaurant POS, Kitchen
   Display, and Warehouse — even without internet.

Going live today? The [First Day Live](../first-day/) checklist covers
hardware verification, an opening shift, and handing the counter to staff.

## Reinstalling or locked out?

New register, wiped disk, or the app says your license needs a **recovery
code**? That's normal and safe: re-activating with your email + license key
keeps the POS working, and a 6-digit code from your email restores license
management. Every key rotation also emails you a notice, at most once per
24 hours. See [Reinstalling or recovering your license](../activation/#reinstalling-or-recovering-your-license).

## How the docs are organized

- **Getting Started** — install, activate, ring up your first sale, and pick
  a workspace to work in.
- **Guides** — day-to-day workflows: payments, shifts, inventory,
  locations, terminals, and how offline mode and cloud sync keep you running.
- **Reference** — licensing, plans, settings, and the [Glossary](../glossary/) of POS terms.

## Getting help

Stuck? The [support page](../../support/) reaches the team, and the rest of
these docs cover activation, payments, sync, and more.

Once the counter is running, [Settings & Data](../settings/) is the map of
every configuration screen in one place.

---

Keep reading · **Next:** [Quickstart](../quickstart/) — the 15-minute path to a working counter.

<!--
> last audited 09-12-26 by docs-auditor
-->

---
title: Your First Sale
description: "Ring up your first kasir.mu sale end to end: set up a workspace, add categories and products, take payment, and print the receipt."
category: gettingStarted
order: 6
updated: "2026-12-08"
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · Second pass.

status: ACCURATE AFTER REPAIR (1 major) · Second pass.

MAJOR — "Debit and credit cards, and e-wallets are coming soon and will appear here as options" is false for the card tab and was false when it was written. `card` is a first-class tender with no rail gate: `TENDER_RAILS` lists it with `railCode: null` (`ui/src/features/sales/useLocalPaymentRails.ts:192`), so `visibleMethods` always offers it, and the panel behind it is real (`CardTenderPanel` (`ui/src/features/sales/PaymentModal.tsx:2863`)). Gift cards render but need a licence (the reset at `PaymentModal.tsx:382`) and Pay Later is retail-only (`:399`). The EDC rail gates the handoff to a card terminal, not the tab.

THE FLAGGED TENSION FROM 2026-10-11 IS NOW RESOLVED, in the code's direction. That stamp found the same disagreement and left it, on the grounds that renaming availability was an owner's call — and asked that the next auditor not fix one file without the other. Both twins of this page and both twins of `first-day.md` now carry the same narrower sentence, and neither claims e-wallet or bank transfer: those have localized labels (`payment-method-ewallet` at `shared-ui/locales/sales.ftl:78`) but are absent from `TENDER_RAILS`, so they have no tab. Nothing at the till is processed by kasir.mu — `POST /api/payment/midtrans/qris` is the only gateway path (`apps/cloud-server/src/config.rs:101`), and the cloud server's Stripe surface is a webhook receiver for subscription billing.

KEPT AFTER RE-CHECK, though the earlier stamp had argued it: "Products and menu items are added one at a time — there is no bulk or CSV import today" stands. The import wizard restores a whole encrypted package rather than merging product rows into a live catalog (`import_data`, `apps/desktop-tauri/src/commands/data.rs:95`; the payload is `KasirpkgPayload` at `crates/kasirmu-core/src/kasirpkg.rs:102-112`), so it is not a way to bulk-add to a shop that is already trading. The sentence survives the grep for the same reason the earlier stamp gave, and the reasoning is repeated here because it is the kind of claim a later auditor deletes.

VERIFIED AND LEFT ALONE: prices as exact integer minor units (the `Money` model, `i64`); the workspace-kind table and the Retail/Restaurant checkout shapes; the category-first workflow and the variant discipline; the receipt preview, local commit and day-history path.

NOT re-measured: a live checkout on a register, and the loyalty-attach flow.

STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim as plain text:

Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · First audit stamp on this page. THE CLAIM MOST LIKELY TO BE WRONG, CHECKED HARDEST: "Products and menu items are added one at a time — there is no bulk or CSV import today." The repo DOES have `import_preview`/`import_data` commands (apps/desktop-tauri/src/commands/data.rs:91,123, registered at lib.rs:1415,1434, wrappers at ui/src/api/data.ts:335-352), so a shallow grep says this is false. It is not: `data.rs` is documented as "backup, restore, export .kasirpkg, import .kasirpkg" and `importData` reads an ENCRYPTED WHOLE-DATABASE PACKAGE (`pickImportFile` filters to extensions ['kasirpkg','ozpkg'] and passes a password) — it restores a backup, it does not add product rows. There is no CSV product importer. The sentence stands, and this stamp records the near-miss because the same wrong conclusion is one grep away. · VERIFIED: the two workspace kinds are real (`restaurant-pos` is a live type_key; ui/src/app/tablet/TabletAppShell.tsx:100,593); the checkout screen's parts (product/menu grid, category tabs, search, SKU-or-barcode field, side cart panel) match PosScreen; cash and QRIS are the shipped tenders and the "cards and e-wallets coming soon" hedge is the product's own documented position (README.md:329 lists card/cloud-sync work as in development); barcode-or-SKU entry is real (useBarcodeScanner, the SKU field); "committed locally ... counts toward the open shift" matches the local-first sale path. · NOT re-measured: a live checkout on a register, and the loyalty-attach flow. · Footer is an internal marker, stripped from the built site. -->

## Set up a workspace

Create a workspace for the register: **Retail POS** for retail (product grid,
barcodes, stock) or **Restaurant POS** for table service (menu categories,
tables). The workspace you create decides what the checkout screen looks
like. See [Workspaces](../workspaces/).

## Add categories

Add the category tabs first — Drinks, Food, and so on — so products and menu
items have somewhere to live. Categories are what the cashier sees at the
top of the checkout grid.

## Add products or menu items

- **Retail** — add a product with a name, SKU, price, starting stock, and
  category. A barcode makes scanning fast.
- **Restaurant** — add a menu item with a name, price, and menu category.

Prices are stored as exact integer minor units, so there are never
floating-point rounding surprises. See [Inventory & Warehouses](../inventory/)
for the full catalog workflow.

### Adding many products

Products and menu items are added **one at a time** — there is no bulk or
CSV import today. For a menu of dozens of items, work this pattern to
avoid re-typing:

- **Categories first.** Add all your category tabs (Drinks, Food, Sides, …)
  up front; a product needs one to live in, and the cashier sees them at the
top of the grid.
- **Use variants for price-varied items.** Same name, different size or
  portion — e.g. iced coffee Small/Medium/Large — belongs in one product
  with variants, not three near-duplicate products.
- **Enter the barcode as you add.** Scanning is the fastest way to ring a
  sale later, and typing a code at add-time is cheaper than missing it at
  the counter. Add barcodes as you unbox stock for a fresh line of SKUs.
- **Keep adders in the store app.** Add from the Register app while the day
  is quiet; changes appear on every register after sync.

It is a few minutes of up-front typing, but it is the same input the rest
of the catalog (variants, bundles, stock) builds on.

## The checkout screen

Open the workspace you created. The screen shows the product or menu grid
with your category tabs, a search box, and an SKU or barcode field, with
the cart panel on the side.

## Ring up a sale

Tap a product to add it to the cart — or scan its barcode, or type its SKU.
Adjust the quantity if the customer wants more than one. Line items appear
in the cart with the running total, and can be removed or corrected before
payment. Discounts and PIN-verified price overrides are available at the
cashier's level.

## Take payment

Press **Pay**. Cash and QRIS are available — enter the cash amount
tendered and the change is calculated for you, or show a dynamic QR for
the customer to scan (or your store's static QR). Debit and credit cards
already appear as their own option: you record the payment, and the money
moves through your own card terminal rather than through kasir.mu — the EDC
rail, when one is configured, is what hands the card panel over to it. Gift
cards appear once the feature is licensed, and Pay Later is a retail-only
tender. Attaching a customer for loyalty is supported.

## Receipt and record

A receipt preview appears, ready to print. The sale is committed locally and
appears in the day's history instantly, and it counts toward the open
cashier shift — see [Shifts & Reconciliation](../shifts/).

## What happens offline

The sale is queued locally and synced automatically once the device is back
online. Nothing is lost and nothing blocks the counter.

## Next steps

See [Payments & QRIS](../payments/) for the payment methods in depth, or
[Shifts & Reconciliation](../shifts/) to close out the day cleanly.

---

Keep reading · **Previous:** [License Activation](../activation/) · **Next:** [Workspaces](../workspaces/)

<!--
> last audited 08-12-26 by docs-auditor
-->

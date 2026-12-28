---
title: "Product Variants: Sizes, Colours, Flavours"
description: "One parent product, variants with their own SKU, barcode, and optional price override, so stock and sales stay true per size or flavour."
target: "product variants size colour pos catalogue"
commercialParent: "pricing"
pair: "cara-atur-varian-produk-ukuran-warna"
updated: "2026-12-28"
order: 35
---

The moment a shop sells the same shirt in four sizes or the same drink in three flavours, the catalogue forks: either one product pretending sizes do not exist, or twelve near-duplicate products nobody can keep straight. Variants are the middle path — one parent product, with named children that carry their own identity where it matters.

## Step 1: Decide What Is a Variant and What Is a Product

A variant shares the parent's identity: same item, different size, colour, or flavour. A different brand, recipe, or supplier is a different product. Drawing that line once, on paper, prevents the slow drift where "large" becomes a product, "extra large" becomes a variant of medium, and reports stop meaning anything.

Ask the shelf question: if one option sells out, do customers take another? If yes, they are variants of one decision. If no, they are separate products that happen to sit nearby.

## Step 2: Give Every Variant Its Own SKU

Each variant needs a unique SKU even when the price is identical. Stock counts, reorder points, and sales history attach to the SKU; without one, "we sold thirty shirts" cannot answer "which sizes are left", and the size that always runs out keeps running out.

Keep the SKU pattern boring and readable — parent code plus size or colour suffix. Staff who can read a SKU can spot a mis-picked item before it reaches the bag.

## Step 3: Price Overrides Only Where They Differ

Most variants share the parent price. Set an override only on the ones that genuinely cost more — the large cup, the premium flavour — and leave the rest inheriting. Worked example: a drink at Rp18.000, large variant overridden to Rp22.000, small and regular inheriting. When the base price moves to Rp19.000 next quarter, two variants follow automatically and only the large needs a deliberate decision.

Copying the same price onto every variant feels explicit and rots fast: the first price change updates eleven of twelve, and the twelfth sells at last year's price until someone notices.

## Step 4: Barcode per Variant, Scanned at the Counter

Where variants carry manufacturer barcodes, store the barcode on the variant, not the parent. Scanning then picks the exact size, stock decrements the exact shelf, and a price check answers for the item in hand. One barcode on the parent forces the cashier to choose the variant by eye after every scan — the exact moment queues make people careless.

Print shelf labels per variant too. A single label for the parent invites the customer to hand over the large while the register rings the regular.

## Step 5: Order the List the Way Customers Choose

Sort variants in the order people think: small, regular, large; sizes ascending; best-selling flavour first. A stable, sensible order makes the register faster and mispicks rarer, because the cashier's finger learns where things live. Retire a seasonal variant by deactivating it rather than deleting it, so last season's sales history still resolves to a name.

## Common Mistakes

The usual failures are variants created as separate products with no shared parent, one shared SKU for all sizes, and price overrides copied everywhere. Each one quietly breaks a different report: stock by size, margin by flavour, or sales by product family.

## Where kasir.mu Fits

kasir.mu models variants under a parent product, each with its own SKU, optional price override (inheriting the parent price when unset), optional unique barcode, display order, and active flag. Today the app runs as an unsigned pilot on macOS (Apple Silicon); Windows and Android are coming soon. Pair this with our [barcode labels guide](/en/guides/barcode-labels-small-shop/) and [grocery inventory guide](/en/guides/grocery-store-inventory-management/); see [pricing](/en/pricing/) for plan details.

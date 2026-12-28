---
title: "Barcode Labels for a Small Shop: Codes, Printing, Scanning"
description: "Set up barcode labels in a small shop: assign product codes, label unbarcoded goods, choose a scanner, and scan items straight into the sale at checkout."
target: "barcode labels small shop"
commercialParent: "pricing"
pair: "cara-membuat-label-barcode-toko"
updated: "2026-12-25"
order: 16
---

Barcodes turn checkout from typing and guessing into one beep. For a small shop the work is mostly before the first scan: every product needs a code, goods without a printed barcode need a label, and the register needs to recognise the code when it arrives. This guide covers that setup honestly — including where a label printer fits and where it does not.

## Start With the Codes You Already Have

Most packaged goods already carry a manufacturer barcode, usually EAN-13 (the 13-digit code on Indonesian retail products). Use it as-is: enter or scan it into the product's barcode field once, and the same code works forever. In kasir.mu, products and each product variant can carry their own barcode, and checkout search accepts name, SKU, or barcode — so a scanned code finds the exact variant, not just the product family.

Two rules keep the catalogue clean:

1. **One code, one item.** Never reuse a code for a different product, even after the first one is discontinued. Old labels on shelves will find the wrong item.
2. **Variants get their own codes.** The 250 g and 500 g pack, or red and blue, are different stock. If the manufacturer prints different codes, store each on its variant; if not, assign internal codes (below).

## Goods Without a Barcode: Internal Codes and Labels

Fresh food, repacked goods, bakery items, and store-made products have no manufacturer code. Assign an internal code instead — a short number your shop controls. A simple scheme works: start internal codes with a prefix you will never see on supplier goods, then number sequentially (for example `900001`, `900002`). Keep a list; the POS product record is that list, since the code lives on the product.

Printing the physical labels is a separate job. A dedicated label printer with its own label software prints sheets or rolls of stickers carrying the code, product name, and price; you stick one on each item or shelf edge. Be clear about the division of labour: kasir.mu stores and scans the codes, while label design and printing happen in the label printer's software. Shelf-edge labels (one per product, scanned or typed at the till) are cheaper than per-item stickers and work well for goods that stay in one place.

Practical label tips:

- Print the human-readable number under the bars, so a damaged label can still be typed in.
- Test-scan one label from each batch before sticking fifty.
- Matte labels scan more reliably than glossy ones under bright shop lights.
- For weighed goods, label the shelf, not each piece, and enter weight at the till.

## Choosing and Connecting a Scanner

A handheld USB scanner is the small-shop default: it behaves like a keyboard, typing the code followed by Enter, so it works with the barcode field at checkout without special setup. Bluetooth scanners suit a counter where the cable would cross the workspace; pair the scanner with the computer first, then it types the same way. Either way, the test is simple: focus the barcode search at checkout, scan a product, and the item should appear in the sale. If nothing happens, the scanner is usually in the wrong mode — most ship with a configuration sheet to switch between keyboard and serial modes; keyboard mode is the one you want.

## Scanning at Checkout, and When It Fails

With codes stored, checkout is scan, beep, next item. Stock decrements with the sale, so barcode discipline is also inventory discipline: an item sold without scanning (typed in as a generic price) leaves its stock count wrong.

When a scan finds nothing, the register tells you no product matches that barcode. That is a catalogue gap, not a scanner fault: add the code to the product (or create the product), then scan again. Resist the shortcut of selling it as a miscellaneous item — the stock and margin records for that product silently stop being true.

For the wider stock picture that scanning feeds, see [kasir.mu pricing](/en/pricing/) for plans, our [grocery store inventory management](/en/guides/grocery-store-inventory-management/) guide, and for the counter hardware around the scanner, [POS hardware requirements for small shops](/en/guides/pos-hardware-requirements-small-shops/).

The other counter peripheral with a setup order that matters is the printer: [thermal receipt printer setup](/en/guides/thermal-receipt-printer-setup/) covers 58mm vs 80mm and USB, LAN, and Bluetooth.

For sizes, colours, and flavours under one parent product, see our [product variants guide](/en/guides/product-variants-size-colour-flavour/).

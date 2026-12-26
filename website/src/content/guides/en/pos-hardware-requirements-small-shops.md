---
title: "POS Hardware: What Do Small Shops Really Need?"
description: "A practical guide to POS hardware for small shops. From smartphones and Android tablets to thermal receipt printers, cash drawers, and barcode scanners."
target: "pos hardware for small shops"
commercialParent: "aplikasi-kasir-android"
pair: "perangkat-kasir-toko"
updated: "2026-12-26"
order: 7
---

<!-- Audit stamp: 2026-12-08 · docs-auditor ·
     status: ACCURATE — 0 findings · First stamp on this page.
     Scope: the product-compatibility claims; prices and vendor recommendations are external facts.
     VERIFIED: the Android floor is
     - `minSdk = 26` (apps/mobile-tauri/gen/android/app/build.gradle.kts:35), i.e. Android 8.0;
     58 mm is a real paper width,
     - `PaperWidth::Narrow` (crates/kasirmu-hal/src/drivers/receipt.rs:47);
     - ESC/POS over Bluetooth is `bt_android_printer` (crates/kasirmu-hal/src/drivers/bt_android_printer.rs:1),
     - over USB is `usb_printer` (crates/kasirmu-hal/src/drivers/usb_printer.rs:10),
     - over the LAN is `tcp_printer` (crates/kasirmu-hal/src/drivers/tcp_printer.rs:20);
     - HID keyboard-wedge scanning is a real transport (crates/kasirmu-hal/src/registry.rs:344);
     - the drawer kick is `PrinterKickCashDrawer` over the printer's RJ11 port (crates/kasirmu-hal/src/drivers/drawer.rs:43).
     NOT re-measured: the $15–$25 printer and $12–$35 scanner ranges (the README quotes $15–$30), the
     RAM floor, the battery and Bluetooth specs, and the vendor list — compatibility is generic ESC/POS
     rather than a whitelist, so no vendor name can be confirmed or refused from this tree.
-->

Many new shop owners, independent cafe founders, and small retailers hesitate to adopt a modern Point of Sale (POS) system because they dread the perceived cost of commercial hardware. Traditional retail imagery reinforces this anxiety: massive desktop computer terminals, bulky dual-facing screens, tangled power bricks, and proprietary hardware packages costing thousands of dollars.

The reality of modern retail technology is entirely different. Today, you do not need proprietary, brand-locked cash registers to run an efficient checkout counter. A modern small business can operate with enterprise-grade speed and reliability using an affordable consumer smartphone or Android tablet that you might already have sitting in a drawer. One timing note for kasir.mu specifically: the macOS app for Apple Silicon is available today, while the Windows and Android apps are coming soon, so read the phone and tablet tiers below as a preparation guide for that launch — the receipt printers, scanners, and cash drawers carry over either way.

However, as customer foot traffic grows, what additional hardware peripherals do you actually need? When does a receipt printer become essential, and is a barcode scanner truly necessary on day one? This guide breaks down the essential POS hardware checklist into phased tiers, helping you protect your working capital and invest only in tools that solve real operational bottlenecks.

## Level 1: The Minimalist Setup (Smartphone or Android Tablet Only)

For micro-merchants, weekend pop-up vendors, mobile service businesses, or home-based shops starting out on a lean budget, once the Android app launches, your upfront hardware expenditure can literally be **$0 (zero)** if you already own a suitable phone.

- **The Primary Device:** Any modern Android smartphone or entry-level tablet running Android 8.0 or newer with at least 4 GB of RAM and 1 GB of free storage, matching kasir.mu's published requirements.
- **How Transactions Work:** The cashier browses catalog categories or taps visual item tiles on the touchscreen, calculates order totals automatically, and logs payment tenders (cash, bank transfer, or static QRIS codes).
- **Issuing Receipts:** Physical paper receipts are not mandatory for many casual purchases. You can offer instant digital receipts delivered directly to the customer's phone via messaging apps or email.
- **Advantages:** Zero initial equipment cost, ultra-portable (ideal for curbside orders or outdoor markets), and occupies zero counter space.
- **Limitations:** Typing or tapping items manually slows down checkout when handling hundreds of varied SKUs, and certain traditional shoppers still expect a tangible paper receipt.

## Level 2: The Standard Retail Setup (Tablet + Bluetooth Thermal Printer)

Once the Android app is available, as daily sales volume expands and customer queues begin to form during peak lunch hours or weekends, quick physical receipt printing becomes a vital element of operational transparency.

- **Dedicated Android Tablet (8-inch to 11-inch Screen):** A larger display allows cashiers to see multi-item orders at a glance, select product modifiers with precision, and review discount subtotals without mis-taps. Budget Android tablets equipped with bright IPS panels and shockproof silicone cases offer an ideal balance of durability and price.
- **Bluetooth Thermal Receipt Printer (58mm Paper Width):** Direct thermal printers use heat-sensitive paper, eliminating costly ink cartridges or replacement ribbons. A 58mm compact thermal printer is quiet, energy-efficient, and widely available online for $15 to $25. Connecting it wirelessly via Bluetooth avoids counter clutter and cable snags.
- **Countertop Tablet Stand:** A weighted aluminum or acrylic tablet stand elevates the device to an ergonomic viewing angle, prevents accidental drops from spills or nudges, and keeps the charging cable neatly secured.
- **Advantages:** Professional counter presentation, crisp physical receipts printed in under two seconds, and significantly faster customer turnaround times.

## Level 3: The High-Speed Retail Setup (Barcode Scanner + Electronic Cash Drawer)

For grocery stores, convenience marts, pharmacies, and hardware shops managing thousands of packaged inventory items, manually searching items on a touchscreen causes severe queue bottlenecks. In this environment, adding two key peripherals pays for itself in labor efficiency:

### 1. Barcode Scanner (Handheld or Presentation)
- **USB or 2.4 GHz Wireless Dongle:** Pointing the scanner at a manufacturer's UPC/EAN barcode registers the exact item in the POS register in milliseconds.
- **Form Factors:** Handheld trigger guns are perfect for medium-paced counters and scanning bulky items, whereas hands-free omnidirectional presentation scanners suit rapid checkout lanes with relentless customer flow.
- **Typical Cost:** $12 to $35 for reliable plug-and-play scanners.

### 2. Electronic Cash Drawer (RJ11 Kick Interface)
- Heavy-gauge steel cash boxes featuring organized compartments for bill denominations and coin dividers.
- Standard cash drawers connect directly to the receipt printer via a modular RJ11 cable. Whenever a cash transaction is finalized and the receipt prints, the printer sends a low-voltage electrical pulse that automatically **kicks the drawer open**.
- This setup ensures that cash remains securely locked away from casual theft whenever the cashier steps away from the counter.
- **Typical Cost:** $25 to $50.

## Key Hardware Specifications to Look for in an Android POS Tablet

If you plan to purchase a new Android tablet ahead of the Android launch, dedicated to your store checkout, avoid buying the cheapest sub-tier device without checking core hardware specifications. Checkout tablets run continuously throughout operating hours:

1. **System Memory (RAM):** 4 GB minimum, matching the published requirement; more headroom is welcome on a device that also runs other apps. Adequate RAM prevents the operating system from abruptly killing the POS app in the background when Android executes routine system maintenance or Play Store updates.
2. **Battery & Thermal Durability:** Look for a 5,000 mAh to 7,000 mAh battery capacity. POS tablets spend hours continuously plugged into chargers; reputable brand devices feature battery protection circuitry that limits charge voltage to prevent swollen cells.
3. **Bluetooth 5.0 and Dual-Band Wi-Fi:** Stable Bluetooth connections ensure receipt printers and barcode guns do not randomly disconnect in the middle of a rush.
4. **Touchscreen Responsiveness:** Opt for capacitive touchscreens with anti-glare coatings or install a matte screen protector to withstand oily fingers and indoor lighting reflections.

## Hardware Freedom with kasir.mu

A cornerstone philosophy of the kasir.mu [Android POS app](/en/aplikasi-kasir-android/) (coming soon) is open hardware compatibility. We never lock shop owners into proprietary, expensive hardware ecosystems.

- **Universal ESC/POS Protocol:** kasir.mu is built to speak standard ESC/POS commands across Bluetooth, USB OTG, and local network (LAN/Wi-Fi) printer interfaces. You can purchase standard thermal printers from any reputable brand (Epson, Star, Panda, Iware, Xprinter, etc.) without proprietary licensing fees.
- **HID Keyboard-Wedge Scanners:** Any plug-and-play barcode scanner recognized as a standard USB or Bluetooth keyboard will work without extra drivers.
- **Local Network Resilience:** Because kasir.mu runs its database locally on-device, your cash drawer kick pulses and Bluetooth receipt printing execute reliably even if your store's internet connection drops completely.

## Phased Budgeting: Scale As You Grow

Avoid spending your entire initial capital budget on top-of-the-line hardware bundles before validating your store's daily sales volume. Follow a disciplined phased progression:

1. **Months 1–3:** Once Android ships, operate using an existing smartphone or tablet paired with a $20 Bluetooth receipt printer (until then, start on the macOS Apple Silicon app and keep the printer for the move). Focus your cash reserves on product inventory and local marketing.
2. **Months 3–6:** Introduce a barcode scanner as your active SKU catalog crosses 200 packaged products and manual entry begins causing checkout delays.
3. **Month 6 and Beyond:** Add an automated electronic cash drawer when daily cash volume warrants formal physical security controls.

For a detailed breakdown of all recurring and one-time expenditures including software licenses, receipt paper rolls, and hardware depreciation, explore our practical guide on [POS system costs for small shops](/en/guides/pos-system-costs-small-shops/).

By selecting the right hardware tiers tailored to your immediate scale, your counter will deliver fast, dependable, and error-free checkout experiences without straining your company's balance sheet.

Hardware is only half of a fast counter — workflow is the other half, as
[cafe order management during rush hours](/en/guides/cafe-order-management-rush-hours/) shows.

For the scanner side of the counter — codes, labels, and checkout scanning — see [barcode labels for a small shop](/en/guides/barcode-labels-small-shop/).


If a kitchen display is on the list, plan it as a station — [kitchen display setup](/en/guides/kitchen-display-system-cafe/) covers screens per plan and routing.
For the printer itself — paper width, connection, and receipt layout — see [thermal receipt printer setup](/en/guides/thermal-receipt-printer-setup/).

> last audited 08-12-26 by docs-auditor

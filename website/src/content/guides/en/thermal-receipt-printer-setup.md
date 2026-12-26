---
title: "Thermal Printer Setup: 58mm vs 80mm for POS"
description: "Choose paper width, connect a thermal receipt printer by USB, network, or Bluetooth, and set receipt layout, copies, and cash drawer kick."
target: "thermal receipt printer pos setup 58mm 80mm"
commercialParent: "pricing"
pair: "cara-setting-printer-thermal-kasir"
updated: "2026-12-26"
order: 25
---

A receipt printer is the one piece of counter hardware customers actually judge you by. A slow, faded, or cut-off receipt makes a tidy shop look improvised, while a clean one closes the sale with confidence. The good news: thermal printers are simple devices. Almost every setup problem comes down to three choices made in the wrong order — paper width, connection type, and receipt layout — so make them in that order.

## Step 1: Pick 58mm or 80mm Paper Before You Buy

Paper width decides how much fits on each line. A 58mm printer prints roughly 32 characters per line; an 80mm printer prints roughly 48. That difference is not cosmetic. On 58mm, long product names wrap, tax and discount lines squeeze, and the total competes for space. On 80mm, item, quantity, and price sit on one readable line and there is room for a logo and a footer note.

Choose 58mm when counter space is tight, receipts are short, and the printer is battery-powered or carried — small warungs and market stalls are the natural fit. Choose 80mm for cafes, restaurants, and minimarkets, where itemised bills, table numbers, and kitchen copies need the width. Whichever you pick, buy paper rolls in bulk for that width only; a roll of the wrong size in the drawer during a rush is a self-inflicted outage.

In kasir.mu the paper width is a setting, not a guess: the receipt layout carries the width in millimetres, and the printer driver formats for narrow (58mm) or standard (80mm) paper accordingly. Set it once when the printer is installed, and every receipt, reprint, and kitchen copy follows.

## Step 2: Connect by USB, LAN, or Bluetooth — In That Order of Reliability

USB is the boring, correct default for a fixed counter: one cable, no pairing, no network to blame. LAN (Ethernet or Wi-Fi through a network printer) is the right choice when several terminals share one printer, or when the printer lives at a packing bench away from the till — give it a fixed address on your router so terminals always find it at the same place. Bluetooth suits mobile and pop-up selling, where the printer travels with the seller; accept that pairing and battery discipline become part of the daily routine.

kasir.mu speaks ESC/POS, the common language of thermal receipt printers, over USB, LAN, and Bluetooth. That matters when buying: an ESC/POS printer from any reputable brand is a candidate, so you are choosing on print speed, cutter quality, and local warranty rather than software lock-in. Avoid printers that only work through a vendor's phone app — if the app disappears, so does your receipt.

One platform note, stated plainly: the kasir.mu app available today is the macOS pilot for Apple Silicon, with Windows and Android coming soon. Printer choices carry over between platforms, so an ESC/POS unit bought now remains the right unit later.

## Step 3: Set the Receipt Layout Once, Then Stop Fiddling

A good receipt answers four questions without squinting: who sold it, what was bought, what was paid, and how to reach the shop. In kasir.mu the layout is configurable per workspace: paper width, margins, whether the store logo prints, how many copies print, whether the table number line shows for dine-in orders, and a footer note of up to 500 characters for opening hours, a thank-you, or a return policy in one line.

Two disciplines keep receipts honest. First, copies: print one copy for the customer by default, and add a second only where a kitchen or packing bench genuinely needs paper — every extra copy is cost and clutter. Second, the footer: keep it factual. A footer promising refunds you do not offer, or hours you do not keep, creates arguments the receipt itself will lose.

If a cash drawer sits under the counter, connect it to the printer's drawer port rather than the computer. kasir.mu can send the standard ESC/POS drawer-kick pulse through the printer, so the drawer opens as part of the sale instead of by a separate button nobody remembers to lock.

## Step 4: Troubleshoot in the Order Things Actually Fail

When receipts stop, check paper first — thermal paper prints on one side only, and a roll loaded backwards produces perfect blank receipts. Second, power and cable: a printer that lost its USB or network connection cannot be fixed in software. Third, width mismatch: if text is cut off on the right, the layout width and the loaded paper disagree. Fourth, fading: thermal heads fade with heat and cheap paper; a receipt that prints light grey usually needs a cleaning card and better rolls, not a new printer.

Keep one spare roll at the counter and one cleaning routine per month. Printers rarely die dramatically; they degrade quietly until a busy Saturday exposes them.

For the rest of the counter, see our [POS hardware requirements](/en/guides/pos-hardware-requirements-small-shops/) guide, and for the scanning side, [barcode labels for a small shop](/en/guides/barcode-labels-small-shop/). Plans and pricing are on the [kasir.mu pricing](/en/pricing/) page.

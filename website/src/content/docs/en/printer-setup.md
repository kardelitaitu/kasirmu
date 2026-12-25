---
title: Printer Setup
description: "Set up a kasir.mu receipt or kitchen printer: USB, Bluetooth, network or serial connection, 58 or 80 mm paper, test print, and cash drawer."
category: guides
order: 10
updated: "2026-12-25"
---

kasir.mu prints receipts and kitchen tickets on thermal printers. Each
workspace has its own printer settings, so a counter register and a kitchen
screen can print their own way. This page walks through connecting a
printer, choosing paper, and proving it works with a test print. If a
printer that used to work stops, start with
[Troubleshooting](../troubleshooting/) instead.

## What you can connect

Receipt and kitchen printers are configured separately. Restaurant
workspaces get both: a receipt printer for the customer, and a kitchen
printer for order tickets (kitchen routing needs a plan with Kitchen
Display enabled). The **Connection** choices are the same for both:

- **Auto Detect** — let kasir.mu find the printer.
- **USB** — a printer plugged into the register.
- **Bluetooth SPP (Wireless)** — pair the printer first, then pick it from
  the paired-device list or enter its **Bluetooth MAC Address**.
- **Network / Ethernet** — enter the **Printer IP / Host**, for example
  `192.168.1.100:9100`. The port is 9100 unless you write a different one
  after the colon.
- **Serial / COM** — enter the **Device Port / Path**, for example `COM3`
  on Windows or `/dev/ttyUSB0` on Linux.
- **Disabled** — no printing from this workspace.

## Set up a receipt printer

1. Power the printer on, load paper, and connect it (cable, pairing, or
   network) before opening settings — Auto Detect and the Bluetooth paired
   list can only offer what the register can already see.
2. Open the workspace settings and find the **Receipt & Printer Settings**
   card ("Configure receipt layout and device printer connections").
3. Under **Printers**, set **Connection** and fill in the address field
   that appears for it: MAC address for Bluetooth, IP/host for network,
   port/path for serial.
4. Set **Paper Size** to match the roll in the printer: **80 mm
   (Standard)** or **58 mm (Compact)**. The layout follows the paper —
   80 mm prints about 48 columns, 58 mm about 32 — so a wrong setting
   shows up as wrapped or clipped lines, not as an error.
5. **Save.** Test prints always use the last saved settings; if you test
   with unsaved changes, kasir.mu warns you that the draft layout is not
   what will print.
6. Press **Test Print**. "Test receipt sent to printer" means the job
   reached the printer; check the paper for clean edges and readable
   columns before your first real sale.

## Kitchen printer (restaurant workspaces)

The kitchen printer has its own **Kitchen Printer Connection** and address
field, separate from the receipt printer, and its own **Print Test Chit**
button — "Send a sample ticket to the kitchen printer to verify paper cut
and network routing". Use the same paper-size rule as above. If the order
saves but the ticket does not print, the sale itself is safe; see
[Troubleshooting](../troubleshooting/).

## Cash drawer

A cash drawer wired into the receipt printer's drawer port opens on a kick
pulse sent through that printer — no separate connection to configure.
**Test Cash Drawer** sends the pulse; "Cash drawer kick pulse sent to
default printer" confirms the signal left kasir.mu. If the drawer stays
shut, check its cable into the printer first, then that the receipt
printer itself test-prints.

## When it does not print

- **Nothing at all, no error you recognise** — power and paper first, then
  confirm the saved connection type and address still match the printer in
  front of you. A network printer whose IP changed is the classic case.
- **"Nothing was printed — check that a printer is set up and reachable"**
  — the saved address did not answer. Re-check it, save, and Test Print
  again.
- **Bluetooth will not save** — "Bluetooth MAC address is required" means
  the address field is empty; pick the paired device or type the MAC.
- **Wrapped or clipped lines** — Paper Size does not match the roll.
- **Test print looks right, real receipts do not** — you tested unsaved
  settings. Save, then test again.

Still stuck after a saved-settings Test Print fails with the printer
powered, loaded, and at the saved address? [Contact
support](../../support/) with the connection type and paper size you
configured — that pair answers most first questions.

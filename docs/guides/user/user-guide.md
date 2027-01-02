<!-- Audited — full stamp history: docs/records/audits/guides-user-user-guide-audit-stamps.md -->

# User Guide — kasir.mu

<!-- Superseded audit marker (2026-09-08 · DSH, body kept verbatim) · retained · status: ACCURATE after repair (2 findings) · first stamp this page ever carried · verified against code: the PIN lockout really is 3 failed attempts in a 60 s window per account (apps/desktop-tauri/src/commands/auth.rs:169-171, max_attempts: 3 at line 215), with two further tiers the guide sensibly omits — 10 per device and 30 globally, both 60 s; the session lock really is 5 minutes (ui/src/hooks/useIdleTimer.ts DEFAULT_MINUTES = 5); the KDS SLA thresholds are now stated correctly (see KDS step 5). Repaired: the KDS colour line merged red (>=10 min) with urgent (>=15 min), and the footer read "Last audited: 2026-08-08 by docs-auditor (repairs applied)" — ISO with a colon, which matches no footer pattern, so detect.sh and check-audit-stamps.py both saw an unstamped file while a human saw an audited one. A footer is only machine-read if it has the machine's shape. NOTE for the next auditor: setAutoLockMinutes() is exported from useIdleTimer.ts, unit-tested with 1-120 clamps, and called by NO production UI — only the E2E suite writes auto-lock-minutes (0.25 for a 15 s lock). The idle timeout is therefore not user-configurable today, and "5 minutes" is correct as shipped; do not "repair" this line into promising a Settings control that does not exist. -->

## Login

1. Enter your **username** on the login screen
2. Tap your **PIN** on the number pad
3. Select your **workspace** (Store POS, KDS, Inventory, etc.)

> If you enter the wrong PIN 3 times within 60 seconds, your account is temporarily locked with a backoff timer (retry-after shown on screen; backoff can grow up to an hour).

## Point of Sale (POS)

### Making a Sale

1. **Add items**: Tap a product card, or scan a barcode
2. **Adjust quantity**: Tap the item in the cart, use +/- buttons
3. **Apply discounts** (if enabled): Select a promotion from the discount menu
4. **Pay**: Tap the **Pay** button

### Payment Methods

- **Cash**: Enter amount tendered → automatic change calculation
- **Card**: Swipe/tap/insert → terminal processes automatically
- **QRIS**: Customer scans the QR code on their phone
- **Split payment**: Select multiple tender types for a single sale

### After Payment

- **Print receipt**: Tap **Print** to send to the receipt printer
- **Skip receipt**: Tap **Skip** to close without printing
- A receipt preview shows before printing — confirm or cancel

### Voiding a Sale

1. Go to **Sales History**
2. Find the sale, tap **Void**
3. Confirm — the sale is marked voided (refund if paid)

Reprinting a sale that is not completed (voided above all) stamps the copy `REPRINT — VOIDED` (localized status) and prints no tender row: the recorded tender survives a void, so an unstamped copy would read as proof of a reversed payment. The tenders-unavailable line is not printed — the tenders are not merely unrecorded.

A refund does not change the sale status, so a refunded sale gets its own stamp: reprinting a sale with any refunded quantity stamps the copy `REPRINT — Refunded` (localized). When every unit has been refunded, no tender row (and no tenders-unavailable line) prints; a partial refund keeps the recorded tender row, since part of the sale still stands.

## Product Lookup

- Tap the **search bar** to search by name, SKU, or barcode
- Scroll through the product grid — grouped by category
- Tap a product to see details: price, stock level, variants

## KDS (Kitchen Display)

For kitchen staff:

1. Select **KDS** workspace
2. View incoming orders as **ticket cards**
3. Tap a ticket to **acknowledge** (mark as in progress)
4. Tap again to **complete** the order
5. Ticket colors indicate age: 🟢 under 5 min · 🟡 5–10 min · 🔴 **10 min and over** · plus a red urgent badge on top of the red background at **15 min**.
   Four states, not three — the line used to read "🔴 ≥15min (overdue/urgent)", which
   merged the red threshold with the urgent one and left 10–15 min unassigned. Source:
   `ui/src/features/kds/hooks/useTicketSla.ts` (`yellowAtSec: 300`, `redAtSec: 600`,
   urgent at 900 s). These are **defaults**: both thresholds are configurable per board
   from the KDS settings panel, so a kitchen that has changed them will not match the
   numbers above.
- If the board restarts offline, it restores the last synced tickets only while that snapshot is provably fresh: synced within the last 24 hours, and not stamped more than 5 minutes in the future. A snapshot whose sync stamp is present but blank, not a string, unreadable, or far-future is discarded rather than shown as current — that usually means the device clock was wrong when it was saved; fix the date/time and let the board sync again. Small clock differences (under 5 minutes) are tolerated. Only a snapshot with no sync stamp at all (legacy state from before the stamp existed) still restores.

## Tables and reservations

- **Quick Seat** opens one tab for the selected party size. Repeated taps while the action is processing do not create another tab.
- **Seat Guests** opens the reserved party's tab once. If the reservation can no longer be read — or its stored record is unreadable — seating is refused before any tab, reservation, or table-status change is written.
- Moving or merging a tab whose stored record cannot be read is refused before anything is written: both tabs stay exactly as they were and "Could not read this tab, so nothing was changed" is shown. The tab is never replaced by an empty one at the same total.
- **Reserve** creates one reservation bill even if the form is submitted twice in quick succession (double tap or Enter); repeated submits while the first is processing do not create a second open bill.
- **Print Bill** prints once while a print is in flight: a second tap on this screen during printing is dropped, and a deliberate reprint after the print settles or fails still works.
- **Mark Cleaned** returns a cleaning table to available once; repeated taps while processing do not write the status again.
- **Release** on an occupied table with an active tab asks for confirmation first, showing the tab total: confirming marks the table available **without closing or settling the unpaid bill**; Cancel leaves the table and its tab untouched. **Release** on an occupied table with no active tab releases immediately, without confirmation.
- Adding a section happens once even if the form is submitted twice in quick succession (double tap or Enter); a repeated tap while the add is saving does not write again or clear the typed name. If adding a section cannot be saved, the section is removed from the screen and the typed name remains available so the operator can retry.
- Renaming a section to a name another section already has is refused before anything is written: Save stays disabled for an existing name (compared exactly, after trimming surrounding spaces) and the edit stays open so a different name can be chosen. Sections are never merged by renaming one onto another.
- If renaming a section cannot be saved, the old name returns and the edit stays open carrying the attempted name so the operator can retry; a section added while the rename was saving is kept, and the refused name is not persisted by that later save. Once the rename is saved, a later refresh failure does not bring the old name back. Tables already moved to the attempted name move back to the old section too, whether a sibling table row or the section-list write was the one refused, and the retry moves them again; if moving a table back also cannot be saved, that table stays under the attempted name until a retry of the rename succeeds.
- If deleting a section cannot be saved, the section reappears in its old position so the operator can retry; once the deletion is saved, a later refresh failure does not bring it back. Tables already moved to Main move back to the section too, whether a sibling table row or the section-list write was the one refused, and the retry moves them again; if moving a table back also cannot be saved, that table stays in Main until a retry of the delete succeeds.
- In arrange mode, if a table move (drag), resize, shape or size change cannot be saved, the floor plan returns to the previous position/shape/size instead of keeping the refused edit — unless a newer arrange edit to the same table was saved while the refused write was still in flight, in which case the newer saved edit stays and is not rolled back.
- In arrange mode, rapid repeated inspector edits each count: two width or height steps tapped before the floor plan redraws apply both steps (for example width 8 → 10 → 12) and save both, instead of the second tap re-sending the first step's size.
- If a table is deleted on another terminal while its edit form is open here, pressing Save Table reports "Could not update this table." inside the form and writes nothing; the typed values stay in the form so they can be copied elsewhere, but the table itself is gone and cannot be saved back.
- When merging tabs, discount, service-charge and tip compatibility is based on the rate each tab actually charges when resumed: stored rates are clamped to 0-100 and rounded to a whole percent, so a legacy negative, fractional or above-100 stored rate does not by itself block the merge. A stored service percentage on a tab with service disabled likewise does not block it. A stored exclusive-tax stamp that is not a positive whole minor-unit amount likewise reads as no stamp, so it cannot enter the merged tab's tax or the printed total. A tab with a blank (or whitespace-only) stored currency merges as the store currency, and case/whitespace spellings of the same code are the same currency; a blank tab still conflicts with a foreign-currency tab, and a whitespace-only code is never stamped on the combined tab.
- A table claims an open bill only when the bill's label starts with that table (for example `Table 2 (Budi)` or a reservation label beginning `Table 1 · Res: …`). A number appearing later in the label — a reservation time, a party size, a bill number, or part of a customer name — never attaches the bill to that table, so seating one table cannot open another party's tab. An unspaced hyphen is part of the table name: a bill for `A-1` or `2-1` is never claimed by table `A` or `2`, while a spaced dash (`Table 2 - Budi`) still belongs to `Table 2`. A bare digit-bearing token after a space is part of a longer table name, not a suffix: a bill for `Table VIP 1` or `Table Booth B1` is never claimed by table `VIP` or `Booth`, while the usual customer/reservation separators (`(Ana)`, ` - Budi`, ` · Res: …`, `[+T5]`) still claim the bill for its table.
- Resuming a tab restores its attached customer from the stored label (for example `Table VIP 1 (Budi)` resumes with customer Budi). A table-only label — including multi-word table names such as `Table VIP 1` or `Meja Patio 5` — attaches no customer; the table name's last fragment is never treated as a customer name.

## Tablet Usage

The tablet interface is optimized for touch:
- **Swipe left** on cart → open payment
- **Swipe right** on payment → back to cart
- **Pull down** on lists to refresh
- All buttons are ≥ 44px for comfortable tapping

## Language

The selected language is remembered on the device when storage is available. If the saved preference cannot be read, the app starts with the organisation or browser language instead of failing to open. If a new selection cannot be saved, it still applies for the current session, but may not be remembered after restart.

## Session Lock

- The screen locks after 5 minutes of inactivity
- Enter your PIN to unlock and resume where you left off
- Lock screen shows your name and workspace

## Terminal status

- A terminal counts as **online** when its last heartbeat is within 5 minutes of the current time, in either direction. The multi-store dashboard counter and the terminal status panel use the same window, so they never disagree.
- Small clock differences between devices are tolerated: a heartbeat dated slightly ahead of this device still counts as online and reads "Just now".
- A heartbeat dated more than 5 minutes in the future does **not** count as online, and the panel shows that future date instead of "Just now". That usually means the sending device's clock is wrong — fix its date/time, then let it report in again rather than deleting and re-registering the terminal.
- A terminal with no heartbeat, or an unreadable one, counts as offline.
- If the signed-in session switches while a terminal register/edit dialog or delete confirmation is open, the dialog closes and its typed values are discarded; reopen it under the new session to make the change.
- While a terminal register/edit save, feature-override save or reset, device bind, or delete is still processing, the dialog cannot be dismissed — Escape, the close button, and clicking outside it are ignored until the write finishes, so a refusal is shown inside the dialog instead of being lost. Once the write settles, the dialog closes or can be dismissed normally.

## LAN terminal approval

- On the desktop app, approving or rejecting a pending terminal happens one decision at a time: repeated taps, or tapping another terminal's **Approve**/**Reject** while a decision is still processing, do not start a second decision. Once the first decision finishes — including after a failure — the next terminal can be decided deliberately.
- If the pending list is re-read after a failed decision and another terminal is settled while that re-read is still in flight, the older list does not bring the settled terminal back, and a failure of that older re-read is not reported over the newer list.

---

> last audited 21-12-26 by docs-auditor

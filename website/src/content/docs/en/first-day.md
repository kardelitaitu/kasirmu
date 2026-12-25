---
title: First Day Live
description: "The go-live checklist for your first day on kasir.mu: verify hardware and payments, open the shift, hand over the counter, and drill offline."
category: gettingStarted
order: 8
updated: "2026-09-30"
---

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 1 minor) · Fifth pass.

MAJOR — step 2 sent the reader to the wrong settings card, and the button is not there. The **Test Print** button lives on the **Store POS** card, under Hardware Actions (`handleTestPrint` at `ui/src/features/settings/workspace-cards/WorkspaceStorePosSettings.tsx:136`, rendered at `:397`). The Restaurant POS card configures kitchen printers (`ui/src/features/settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx:332-338`) but carries no test print at all: the string `workspace-pos-test-print` (`shared-ui/locales/settings.ftl:836`) is referenced by exactly one component, the Store POS one. The same wrong location had already been corrected in `terminals.md` on 2026-12-08; this page repeated it and was missed. The caveat about the test using *last saved* settings is true and was kept.

MINOR — "Cards and e-wallets are still coming" understates what ships about CARDS, and the first draft of this repair over-corrected it in the other direction. What is verified: `card` is a real tender tab with no rail gate — `TENDER_RAILS` lists it with `railCode: null` (`ui/src/features/sales/useLocalPaymentRails.ts:192`), and the card panel is rendered (`CardTenderPanel` (`ui/src/features/sales/PaymentModal.tsx:2863`)). Gift cards are rendered but licensed (the reset at `PaymentModal.tsx:382`), Pay Later is retail-only (`:399`), and the EDC rail gates the handoff to a card terminal rather than the tab. What is NOT verified: e-wallet and bank transfer have localized labels (`payment-method-ewallet` at `shared-ui/locales/sales.ftl:78`) but are absent from `TENDER_RAILS`, so they have no tab of their own; an earlier version of this stamp called them "real tender options" on the strength of the label alone, which is the same substitution this audit keeps finding. The page now names cards, gift cards and Pay Later and says nothing about e-wallet or bank transfer. Nothing is processed by kasir.mu at the till: `POST /api/payment/midtrans/qris` is the only gateway path (`apps/cloud-server/src/config.rs:101`), and the Stripe surface in the cloud server is a webhook receiver for subscription billing, not a merchant card processor.

VERIFIED AND LEFT ALONE: the manager role on the Terminals page (requiredRole: 'manager' at `ui/src/features/terminals/register.tsx:8`, in the Tools section at `:14`); "only that cashier's sales count toward their shift" (get_shift_report filters on user and shift window at `crates/kasirmu-core/src/db/shifts.rs:445`); the Staff Management card path into the workspace picker's Tools grid; the six relative links.

NOT re-measured: a runtime test print, a shift opening, or an offline queue drain — hardware and session behaviour this audit cannot exercise.

STAMP MERGED INTO THIS ONE (2026-12-08) — superseded body kept verbatim as plain text:

Audit stamp: 2026-10-11 · docs-auditor · status: PASS (0 findings) · Re-audit at HEAD; every pointer the 2026-09-30 stamp verified still resolves and still says what this page says. · VERIFIED AND LEFT ALONE: the ShiftManagementScreen Open-Shift opening-balance pointer; the RestaurantReceiptsScreen "Test print uses last saved settings" caveat (which the page states correctly, including the save-your-draft-first consequence); the Staff Management card's name/login/PIN/workspace fields; the disabled-workspace-card behaviour; the six relative links (../terminals/, ../payments/, ../shifts/, ../user-roles/, ../workspaces/, ../offline-mode/) all resolve to real content pages; front matter parity with id/first-day.md is exact (category/order/updated all agree). · The page's "Cards and e-wallets are still coming" line remains accurate — the local payment rails shipped are cash/card/qris, and no e-wallet tender exists. · NOT re-measured: the runtime behaviour of a test print, a shift opening, or an offline queue drain — those are hardware and session behaviours this audit cannot exercise. · Prior evidence retained verbatim below: pointers verified against the UI — Open Shift dialog
     (ShiftManagementScreen.tsx opening balance), test print
     (RestaurantReceiptsScreen.tsx "Test print uses last saved settings"),
     QRIS static/dynamic split (payments.md), staff PIN/assignment via the
     Staff Management card. -->

Everything before this page was rehearsal. These are the last checks before
a real customer stands at your counter. Most take a minute each.

## The checklist

- Hardware bound and responding — printer, drawer, scanner. See below.
- Payment verified — one real QRIS charge (or cash in, cash out).
- Shift opened with the right float.
- Staff created, PIN known, workspaces assigned.
- Offline drill done once, so nobody panics later.

## Verify the hardware

1. Register the device as a terminal from the main navigation's **Tools
   section** — manager role required: [Terminals](../terminals/).
2. **Receipt printer** — the **Test Print** button is on the **Store POS**
   settings card, under Hardware Actions; the Restaurant POS card configures
   kitchen printers but has no test print. It uses the *last saved* settings,
   so save your draft layout first or the test uses the old one. Receipt
   layout is configured per workspace in Settings.
3. **Cash drawer** — opens on cash receipt preview; verify it pops when a
   cash sale is tendered.
4. **Barcode scanner** — scanners report as HID input: scan one of your
   test products into the checkout's SKU field.

## Verify a payment

Take one real charge before opening: cash is simple — tender, print, and
confirm the change calculation matches. QRIS shows the customer a dynamic
QR (or your store's static QR); confirm the charge appears in the app's
history. Debit and credit cards are already an option: you record the payment
and the money moves through your own card terminal — kasir.mu does not process
it. Gift cards and Pay Later are offered too, the latter in retail workspaces
only. QRIS is the one method it charges through a gateway. See
[Payments](../payments/).

## Open the day properly

A cashier opens a shift from the **Shifts** screen before serving. The
**Open Shift** dialog accepts an optional **opening balance** — the float
in the drawer (say `100.000`), so closing can reconcile against it. Only
that cashier's sales count toward their shift. See
[Shifts & Reconciliation](../shifts/).

## Hand the counter over

Create each staff member from the **Staff Management** card in the
workspace picker's Tools grid: name, login, PIN, and the workspaces they
may open — checkout staff typically get Retail POS or Restaurant POS, and
kitchen staff the Kitchen Display. Cards they cannot open simply appear
disabled. See [User Roles](../user-roles/) and
[Workspaces](../workspaces/).

## Do one offline drill

Pull the internet cable (or turn off Wi-Fi) and ring one sale. It should
complete as normal, queue locally, and sync when the connection returns.
Doing this once with you at the keyboard is worth five paragraphs of
documentation later — [Offline Mode](../offline-mode/) explains what the
queue shows.

---

Keep reading · **Previous:** [Workspaces](../workspaces/) · **Next:** [Shifts & Reconciliation](../shifts/) — the daily open/close rhythm.

<!--
> last audited 08-12-26 by docs-auditor
-->

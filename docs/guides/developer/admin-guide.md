<!-- Audited — full stamp history: docs/records/audits/guides-developer-admin-guide-audit-stamps.md -->

# Admin Guide — kasir.mu

<!-- Superseded audit marker (2026-09-08 · DSH, body kept verbatim) · retained · status: ACCURATE after repair (3 findings) · SUPERSEDES the 2026-07-26 stamp; its observation O1 still stands and is carried forward here: this doc lists KDS as a top-level "Workspace" beside Store POS / Inventory / Admin, while the seed registers workspace_key='kds' as a SCREEN under restaurant-pos rather than a standalone workspace type — a deliberate user-facing simplification, not a code error, but a reader who administers the DB will not find a kds workspace_type row. Re-verified accurate this pass: workspace_types seeded store-pos / inventory / restaurant-pos / admin; roles Owner / Manager / Cashier / Kitchen; shift open/close, cash payout, offline queue, and the five reports (sales, eod, menu-engineering, custom, inventory) all map to real features; scripts/db/backup-db.sh and scripts/db/restore-db.sh exist; the upgrade path via PUT /api/v1/tenants/{tenant_id}/plan matches the live handler, which really is free|pro only. Repaired: (1) the setup wizard offers SIX presets (Simple Retail, Restaurant, Full Store, Cafe / Bakery, Franchise, Custom) and the page listed three — and the stamp it sat under had certified the shortened list as "consistent with workspace seeds", which is the failure mode this whole audit keeps finding: a check that confirms a summary rather than comparing it to the source; (2) PIN is 4-8 digits, not 4-6 — min 4 enforced twice (CreatePinScreen.tsx:44 and commands/auth.rs:192), max 8 applied by silent truncation in digitsOnly() (slice(0, 8)), so a long paste is cut rather than rejected; (3) removed a shadow stamp from the footer block — a "status: ACCURATE (0 findings)" line sitting outside the Audit-stamp comment, contradicting the real stamp's 1 observation and unfindable by check-audit-stamps.py. -->

## Installation

1. Download v0.0.43 from GitHub Releases: the macOS arm64 `.dmg` (+`.sha256`) — unsigned and not notarized, Gatekeeper will warn. No Windows, Linux or Android installer is attached to this release.
2. Open the DMG and install the app
3. On first launch, follow the setup wizard to:
   - Set store name, currency, and tax settings
   - Create the owner account (username + PIN)
   - Choose a workspace preset — **the wizard renders two store types: Shop (Simple
     Retail) and Restaurant or cafe**. The `Preset` union defines six slugs (Simple Retail,
     Restaurant, Full Store, Cafe / Bakery, Franchise, Custom), but the wizard's
     `STORE_TYPES` array (`ui/src/features/setup/ProvisioningFlow.tsx:90-105`) exposes only
     the first two; the other four are reachable only via `provisionDevice` directly. The
     `Preset` union lives in `ui/src/api/settings.ts`, the preset→feature bundles in
     `crates/kasirmu-core/src/features.rs`. This line listed three until
     08-09-26, and the 2026-07-26 audit stamp below actively certified it as "user-facing
     guidance consistent with workspace seeds" — certifying a shortened list as correct is
     worse than not checking it, because the check is what a later reader trusts.

## Workspace Management

Navigate to **Admin → Workspaces** to manage workspace types:

| Workspace | Purpose |
|-----------|---------|
| Store POS | Point of sale — customer-facing checkout |
| Inventory | Product management, stock counts, transfers |
| KDS | Kitchen display — order tickets for kitchen staff |
| Admin | Settings, staff management, reporting |

## User Management

1. Go to **Admin → Staff**
2. Click **+ Add Staff** to create a new user. Usernames are trimmed and lowercased on create; a blank or control-character result refuses, an interior plain space is kept, and the 100-character cap applies.
3. Set **role** (owner, admin, manager, staff, auditor — the five preset roles)
4. Assign a **PIN** (**4–8 digits**) for quick login. The minimum is 4, enforced twice:
   `ui/src/features/auth/CreatePinScreen.tsx:55` (`cleanPin.length < PIN_MIN_LENGTH`) and again
   server-side at `crates/kasirmu-core/src/db/provisioning.rs:852`
   (`args.owner_pin.chars().count() < 4`). The maximum is 8, and it is not an
   error — `digitsOnly()` at `CreatePinScreen.tsx:49` does `.slice(0, PIN_MAX_LENGTH)` (8), so a longer
   paste is silently truncated rather than rejected. "4-6" was wrong at the top end and
   described a bound nothing enforces. (Coordinates corrected 2026-10-11: the file had
   cited `:44` and `:36` for the client and `apps/desktop-tauri/src/commands/auth.rs:192` <!-- dead-ref: ok: a prose span in a doc comment, not a symbol -->
   for the server — `auth.rs` is 303 lines and its `:192` is a doc sentence, so the
   server-side check was pointing at nothing. The real owner-PIN floor lives in the core
   provisioning validator, where the error message names the field.)

### Roles

| Role | Permissions |
|------|-------------|
| Owner | Full access — `*`, every feature and setting |
| Admin | Global scope — everything except ownership transfer, billing, and irreversible org actions |
| Manager | Staff management, reporting, inventory |
| Staff | Checkout operations only — sales, payments, discounts, product lookup (read), shifts, assigned workspaces including KDS |
| Auditor | Global read-only — views operational data and the audit log, never manages or sees sensitive profile fields |

## Shift Management

1. At start of day: **Open Shift** → enter opening cash balance
2. During the day: process sales normally
3. At end of day: **Close Shift** → review sales summary → confirm
4. Cash payouts (e.g., for supplies): **Cash Payout** in shift screen

On the POS screen, closing a shift is refused while the cart still has lines or a customer tab is outstanding. The check runs when **Close Shift** is clicked and again when the close is confirmed, so a cart line scanned in, or a tab that becomes outstanding, while the counted-cash dialog is open still blocks the close: the dialog stays open with the cart or open-tab message, and nothing is closed until the cart or tab is cleared and the close is confirmed again. This is a POS-screen guard; the `close_shift_scoped` command itself takes no cart or tab state.

While a shift is opening, repeated Enter presses do not submit another open request. While an open, cash-payout, or close write is in flight, the dialog cannot be dismissed — Escape, the close button, and Cancel are all inert until the write settles, so a failure is shown in the dialog with the typed figures still present. Switching session (user hot-swap or store switch) closes any open shift dialog — open, cash payout, close, shift detail, and the closed-shift summary — and clears its typed figures, so amounts entered under the previous session can never be submitted against the new session's shift; reopen the dialog under the new session to continue. If the shift list cannot be loaded, the screen does not claim there is no active shift and does not offer Open Shift: both cards show the load failure with Retry until a read succeeds.

## Reporting

Navigate to **Admin → Reports** for:

- **Sales Report**: Daily/weekly revenue, top products, category breakdown
- **EOD Report**: End-of-day summary with payments, taxes, discounts
- **Menu Engineering**: Profitability vs popularity analysis
- **Custom Report**: Build your own reports by selecting columns and date ranges. Money columns carry a selectable Currency column beside them — include it whenever the store trades in more than one currency. A start date after the end date is refused with an error rather than showing an empty report. Inventory, staff and tax-rate reports have no date range — supplying one is refused rather than ignored
- **Inventory Report**: Stock levels, low stock alerts, stock value

### General ledger

First-run provisioning seeds the standard 16-account chart of accounts,
all nine non-tender posting mappings, and six active tender mappings (cash,
card, qris, bank_transfer, credit, open_bill) automatically, all active — so a newly provisioned store posts from
its first transaction and the ledger is not opt-in for new installs;
existing installs are not backfilled and stay unposted until an
**active revenue mapping** exists.
**Settings → General Ledger** re-seeds the chart on demand; seeding is
idempotent and never overwrites an existing account, and mappings are
saved or toggled one at a time on the same screen. Provisioning seeds
under the provisioned tenant id (or `default`), while the Settings
screen reads the `default` tenant, so a store provisioned under another
tenant id will not see its seeded mappings there. Once an active revenue mapping exists — seeded at provisioning, or enabled later on an existing install — every completed sale writes a balanced journal (debit each tender account, credit revenue for the gross
total — or total minus recorded tax, with the tax credited to tax payable,
when the tax mapping is active). Cost of goods posts only when **both**
the COGS and inventory mappings are active (debit COGS, credit inventory);
with neither, no cost lines post, but with exactly one active the sale is
refused and rolled back, so enable or disable that pair together. A sale paid by a
method with no active tender mapping is refused and stays pending until the
mapping is added — configure every tender method you accept before the first sale on a
newly provisioned store, or before enabling the revenue mapping on an
existing install. Cash payouts post a balanced journal (debit payout
expense, credit payout cash) only when **both** payout mappings are active;
with only one, payouts proceed unposted. Collecting a receivable or paying
a payable posts (debit tender / credit receivable control; debit payable
control / credit tender) only when that control mapping is active — and
then a payment method with no active tender mapping is refused and rolled
back, so configure every tender method before enabling a control mapping.
Raising or writing off a receivable/payable does not post. Refunds and
voids do not post journals automatically yet. Accounting periods can be
closed and reopened over IPC (`settings:read` to list, `settings:edit` to
close/reopen; no Settings screen yet): closing an inclusive window
refuses new journal postings dated inside it — the posting date is today
(UTC), so closing a window containing today refuses sale, payout,
settlement, and reversal journals and rolls those mutations back, while
closing last month alone changes nothing; reopening an already-open
period returns `false`. The screen also lists
committed journals: inspect one to see its lines, or post a reversal
(optional reason; the original journal stays readable and a reversal
cannot itself be reversed). The screen shows the chart,
mappings, trial balance, and a Financial statements card: an income
statement for a chosen period (defaulting to the current month to date)
and a balance sheet as of a chosen date (defaulting to today), each with
totals and, for the balance sheet, a books-balance check. Dates are
interpreted as UTC days by the backend, and there is no cash-flow
statement screen yet. The trial balance must show debits equal to credits; if it does not,
inspect the journals before relying on the figures.

## Backup & Restore

### Backup
```bash
bash scripts/db/backup-db.sh
```
Creates a timestamped gzipped backup in `./var/backups/` (`BACKUP_DIR`, `scripts/db/backup-db.sh:93`). Prunes backups older than 30 days.

### Restore
```bash
bash scripts/db/restore-db.sh var/backups/kasir-20260720-120000.db.gz
```
Verifies integrity, creates a pre-restore safety backup, replaces the active database.

## Offline Mode

The POS continues operating without internet:
- All sales, shifts, and inventory changes are queued locally
- Data syncs automatically when connection is restored
- Check **Admin → Offline Queue** to see pending sync items
- Status bar indicator: 🟢 online (yellow once latency exceeds 999 ms, red above 2999 ms — `LATENCY_GOOD_MAX_MS`/`LATENCY_WARN_MAX_MS`, `ui/src/hooks/connectionHealth.ts:46-49`)

### Cloud sync plans

Cloud sync is a paid feature (ADR sync-plan-gating). When the server has
`OZ_ENFORCE_PLANS=1`:

- A tenant on the **free** plan runs the POS fully locally but cannot
  push/pull to the cloud server — the server returns `403
  plan_required`, and **Settings → Cloud Sync** shows an upgrade prompt
  instead of a generic sync error.
- Queued items on a free tenant stay `pending` — they are valid, just
  gated, and sync automatically once the tenant is upgraded.
- Upgrade the tenant via `PUT /api/v1/tenants/{tenant_id}/plan` (with the
  `X-Admin-Key` header when `OZ_ADMIN_KEY` is configured) or automatically
  via a paid Stripe subscription.


<!-- The two blockquote lines that used to sit under the footer — "audit: Phase 1 Core
Architecture & API Docs Audit" and "status: ACCURATE (0 findings) · verified accurate:
cargo check passed, no structural orphans, no stale version headers, all file references
valid" — were removed. The second is a shadow stamp: it has the shape and authority of an
audit stamp but sits in footer position, outside the Audit-stamp comment comment, so no
tool looks for it and no rule governs it. It also contradicted the real stamp on this page,
which reported 1 observation, and its "0 findings" claim is contradicted by the preset
error it sat above. If you want to record an audit pass, write a stamp; a status line in
the footer is invisible to the stamp checker and misleading to a reader. -->

> last audited 08-12-26 by docs-auditor

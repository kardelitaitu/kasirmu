# Pilot Merchant Onboarding & Verification Playbook

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: CORRECTED (5 findings) · version lock: 0.0.42
  Repaired in Batch 2 (`d3b84670c`) without gaining a stamp; that repair went unrecorded, so its PB1
  correction is re-verified here and kept.
  FINDING 1 — pairing code length. Step 1 said "6-digit Crockford device pairing code". The pairing
  code is 8 characters: `normalizePairingCode`
  (`apps/license-server/pairing.go:306-308`) rejects any other normalized length, and the alphabet is
  `crockfordAlphabet` (`apps/license-server/pairing.go:36`). The 6-digit code is a different one,
  the emailed sign-in code: `request_email_login_code`
  (`apps/desktop-tauri/src/commands/desktop_link.rs:93`).
  FINDING 2 — a control that does not exist. The doc told the operator to "select **Local
  Standalone Mode**"; the phrase has 0 hits across `ui/src`. The flow is offline-capable by
  construction: the flow's own header, where `provision_device` is discussed
  (`ui/src/features/setup/ProvisioningFlow.tsx:41-48`), records that
  the offline gate covers account linking only, that `provision_device` cannot fail for want of a
  connection, and that the submit button is deliberately not gated.
  FINDING 3 — Android floor read as a requirement. The APK's floor is `minSdk = 26` (Android 8.0)
  in the scaffold's `minSdk` (`apps/mobile-tauri/gen/android/app/build.gradle.kts:35`); "Android 10+" is
  a recommendation, not the build floor.
  FINDING 4 — merge cite off by 18 lines. It pointed at
  `ui/src/features/tables/TableManagementScreen.tsx:2781`, which is inside the destination <!-- dead-ref: ok: historical FINDING — :2781 is the wrong line quoted, an audit record, not a live anchor -->
  `<select>`; the button it names is `tables-merge-confirm-btn` at `:579`
  (re-anchored 2026-12-28 when the merge modal was extracted into its own component).
  FINDING 5 — the seed cite was one line early. The `tax-ppn-11` row is created by `tax_id`
  (`tax_id` at `crates/kasirmu-cli/src/seed_demo.rs:476`), not `:272`; corrected in place, and <!-- dead-ref: ok: historical FINDING — `tax_id = "tax-ppn-11"` is the line quoted (:476); an audit record, not a live anchor -->
  re-anchored to :476 on 2026-12-24 when the foreign-database refusal moved the file.
  VERIFIED AND KEPT, one citation per line so the checker cannot borrow a neighbour's symbol:
  - the three provisionable presets: `tax_preset` (`crates/kasirmu-bridge/src/setup.rs:185-187`)
  - the PB1 rate table: `StatutoryTaxCategory` (`foundation/src/regional.rs:675-677`)
  - recipe depletion feeding auto-86: `in_stock` (`crates/kasirmu-core/src/db/products.rs:83-84`)
  - supervisor override for 86'd items: `isManager` (`ui/src/features/sales/hooks/usePosCartActions.ts:85`)
  - the 60-second tab lease: `TAB_LEASE_DURATION_MS` (`ui/src/features/sales/hooks/useTabLeases.ts:26`)
  - durability: `journal_mode` (`crates/kasirmu-core/src/migrations.rs:806`). -->

> Operational manual for the 10–20 pilot merchant onboarding campaign in Indonesia (Retail & F&B / Restaurant Dining).

---

## 1. Executive Summary & Goals

The Pilot Merchant program prepares kasir.mu for live production deployment across 10–20 selected retail and dining venues in Indonesia. This playbook standardizes the 5-minute first-run onboarding flow, hardware configuration, Indonesian tax presets (PB1 / PPN), multi-terminal dining operations, and resilient offline shift reconciliation.

---

## 2. 5-Minute First-Run Provisioning Checklist

```
[ Step 1: Device Link ] ──→ [ Step 2: Store Profile ] ──→ [ Step 3: Tax Preset ] ──→ [ Step 4: Hardware Check ] ──→ [ Step 5: First Sale ]
```

**Install (ADR-79 D-PLATFORM target shape; v0.0.43 published state):** v0.0.43 publishes only an unsigned, not-notarized macOS arm64 DMG (+checksum) — Gatekeeper will warn; signing/notarization (G7.2) is a future pilot-entry gate, not met by this release. No Windows installer and no Android APK are attached to v0.0.43; do not promise those downloads until signed builds are published. Unsigned desktop installers and the Android debug APK on the rolling `dev-builds` prerelease are internal test builds only (ADR-79 amendment 2026-12-29) — never onboard a merchant from them; they do not satisfy G7.2/G7.3. Android remains sideload/closed-track only (G7.3 — not Play Store, not phone-first). Linux builds exist for developers/operators and are **not** pilot installs — do not onboard a merchant on Linux. No iOS/iPad build exists for the pilot (G7.1); do not promise one. The `kasir` CLI is internal-only (D-CLI) and is never a merchant download.

### Step 1: Device Authentication & Provisioning
- **Desktop (Windows / macOS / Linux):** One-click Google Authentication via browser handshake (`ProvisioningFlow.tsx`).
- **Tablet (Android 10+ recommended; the APK's own floor is `minSdk = 26`, Android 8.0, at `apps/mobile-tauri/gen/android/app/build.gradle.kts:35`):** an **8-character Crockford device pairing code** — the claim handler (`apps/license-server/pairing.go:306-308`) rejects any other normalized length, and the alphabet is `crockfordAlphabet` (`:36`); a non-active account is refused `403 this account is not active` before the code is reserved, so reactivation inside the TTL can still claim it — or a **6-digit sign-in code emailed to the account**, `request_email_login_code` (`apps/desktop-tauri/src/commands/desktop_link.rs:93`). Two different codes, two different lengths.
- **Offline Fallback:** There is no separate "Local Standalone Mode" switch — the flow is offline-capable by construction. With no connection, account linking is blocked and says so, while device provisioning still runs: `ui/src/features/setup/ProvisioningFlow.tsx:41-48` records that the offline gate covers account linking only, that `provision_device` cannot fail for want of a connection, and that the submit button is deliberately not gated. The SQLite ledger is created on the device either way, and cloud sync starts once it reaches the network.

### Step 2: Store Profile & Currency
- **Store Name:** Input legal or trade name (e.g., *Warung Kopi Nusantara*).
- **Store Timezone:** Set store-local IANA timezone (`Asia/Jakarta` WIB, `Asia/Makassar` WITA, or `Asia/Jayapura` WIT) to guarantee correct business date roll-over and tax boundary computations.
- **Currency:** Locked to `IDR` (minor units = 0 exponent, Rupiah formatting).

### Step 3: Indonesian Tax & Service Charge Presets
Preset, tax-preset, and feature slugs are exact-match: padded or control-bearing spellings refuse rather than silently degrading, while unknown exact slugs retain existing behaviour. Select the matching merchant category preset. **The provisionable presets are only three** — `ppn11`, `ppn11_service5` and `tax_free` (`crates/kasirmu-bridge/src/setup.rs:185`):
- **Retail Store / default (PPN):** `ppn11` — **PPN 11%**, seeded as `tax_rates` row `tax-ppn-11` ("PPN 11%", `rate_bps=1100`) (`crates/kasirmu-cli/src/seed_demo/retail.rs:90-93`). Price-inclusive vs exclusive is a per-rate flag.
- **F&B with service charge:** `ppn11_service5` — the same PPN 11% plus the seeded **Service 5%** row (`tax-service-5`, `rate_bps=500`).
- **Tax-free:** `tax_free`.

**PB1 / Pajak Restoran is NOT a provisionable preset.** There is no seeded `tax_rates` row and no preset for it, although the statutory **rate** is encoded: `("ID", StatutoryTaxCategory::Reduced) => Some(1000)` — PB1's 10 % reduced tier — at `foundation/src/regional.rs:677`. What is missing is a provisionable row, not the number. `"PB1"` itself exists only as a *receipt descriptor* string on the `tax_regime` field (`tax_regime: "PB1"` at `foundation/src/regional.rs:591`, `"PB1".to_string()` at `crates/kasirmu-core/src/db/receipt_formats.rs:214`) — there is no PB1 rate row, and nothing seeds a 10%. A restaurant that must charge PB1 sets its own `tax_rates` row; the 10% here was this document's assumption, not a shipped default. (Corrected 11-10-26.)

### Step 4: Hardware Pairing & Thermal Printer Test Chit

#### Bluetooth printer pairing

1. Connect 58mm or 80mm ESC/POS thermal printer via USB, Bluetooth, or LAN.
2. Navigate to **Settings $\to$ Hardware $\to$ Printers**.
3. Tap **Print Test Receipt**.
4. Confirm:
   - Header shop name, address, and timestamp.
   - Clean line-feed and paper-cut command execution.
   - Indonesian Rupiah glyph / formatting (`Rp 25.000`).

### Step 5: Test Sale & Multi-Tender Payment
1. Ring up sample item.
2. Select **Split Bill** or **Multi-Tender**:
   - Split Cash (e.g., Rp 50.000) and QRIS (e.g., Rp 25.000).
3. Verify QRIS 0% MDR validation: gross amount matches net charged minor units.
4. Verify drawer kick on cash payment.

---

## 3. F&B Dining Operations & Multi-Terminal Procedures

### 3.1 2D Floor Plan Setup & Table Merging
1. Open **Table Management** screen (`/tables`).
2. Arrange dining tables according to physical layout (Indoor, Outdoor, Bar zones).
3. If a large party arrives, open the source table's detail panel, tap **Merge Table**, and pick the destination from the occupied-table list (`#/tables` → `tables-merge-table-btn` → `tables-merge-dest-select` → `tables-merge-confirm-btn`). The merge is a confirmed selection, **not a drag gesture**, and there is no `merged_into` column: the source held cart is read, its lines are appended to the destination cart, both carts are rewritten/released, and the source table is set free — so the combined order lives on the **destination** table. The destination cart also carries the **sum of both tabs' exclusive-tax stamps** (`includedTaxMinor`), so the merged bill's tax row reconciles to the combined total; if neither tab carried exclusive tax, no stamp is recorded. (Corrected 11-10-26: the drag + `merged_into` description matched no code; the shipped flow is `ui/src/features/tables/TableManagementScreen.tsx:618` -- the `tables-merge-confirm-btn` testid this sentence names (the destination `<select>` is `tables-merge-dest-select` at `:596`).)

### 3.2 Real-Time Tab Handover & Optimistic Concurrency Leases
- When a server tablet opens Table 4 to add drinks, an optimistic tab lease (`tabs:changed`) is broadcast over LAN P2P.
- If the cashier counter opens Table 4 simultaneously to tender, a prominent yellow conflict banner alerts:
  > *"Floor Tablet is currently editing this tab"* with an emergency **Take Over** button.
- A lease this terminal claims expires after 60 seconds (`TAB_LEASE_DURATION_MS`). A peer's LAN lease runs on its wire TTL instead: a missing, zero, or invalid TTL defaults to 5 minutes and anything longer is clamped to 10 minutes, counted from when this terminal receives the frame — a peer with a wrong clock cannot mint a near-permanent lock. Only the terminal holding a lease can release it: a release frame from any other terminal is ignored, so a stale or foreign release never clears the holder's conflict banner. A release from the holding terminal is also refused as a stale replay when its `released_at` stamp predates the live lease's `acquired_at` by more than 2 seconds; within that tolerance the release clears the lease, absorbing stamp truncation and modest clock jitter. A claim or renewal stamped before the live lease is refused with no tolerance. A lease acquire or release stamped before 2000-01-01 or more than 5 minutes ahead of the receiving terminal's clock (or not parseable at all) is refused whole on either shell, as is such a discovered lease on the tablet, leaving any live lease to expire on its TTL — a terminal whose clock is more than 5 minutes fast cannot claim tables until its clock is fixed.

### 3.3 Recipe Inventory & Automated "86 / Habis" Badging
- Composite dishes (e.g. *Nasi Goreng Spesial*) automatically deplete component raw ingredients (*Beras*, *Telur*) from the kitchen storage ledger.
- When an essential ingredient stock hits 0:
  - The menu grid displays an immediate red **86** badge on the dish tile.
  - Cashiers cannot ring up the item unless a supervisor override is granted.

---

## 4. End-of-Day (EOD) Reconciliation & Crash Recovery

### 4.1 Shift Closure & Cash Drawer Reconciliation
1. At the end of cashier shift, tap **Close Shift**.
2. Count physical cash in till and input amount.
3. System compares physical cash against:
   $$\text{Expected Cash} = \text{Opening Float} + \sum \text{Cash Sales} - \sum \text{Cash Refunds}$$
4. If difference is non-zero, require mandatory shift note explaining discrepancy.
5. Print Z-Report receipt summarizing total revenue, gross profit, PB1 collected, and tender breakdowns.

### 4.2 Power Cut & Dirty Shutdown Recovery Protocol
- SQLite runs under `PRAGMA journal_mode = WAL` and `PRAGMA synchronous = NORMAL`.
- In the event of sudden blackout or battery drain:
  1. Power device back on and launch kasir.mu.
  2. SQLite automatically replays uncheckpointed WAL frames on open.
  3. Verify zero transaction loss: active draft carts restore from local crash cache.
  4. Run `PRAGMA integrity_check` to confirm database health.

> last audited 08-12-26 by docs-auditor

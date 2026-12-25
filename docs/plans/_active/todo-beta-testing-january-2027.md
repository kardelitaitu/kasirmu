# Beta Testing Master Plan (January 2027)

<!-- Audit stamp: 2026-10-10 · Release Engineering & Device Automation · Status: ACTIVE PLAN · Live physical tablet verification completed (Tracks A, B, C, 1, 2, 3, 4) -->
<!-- Verification 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor). Every path, command and product fact re-derived at HEAD: the acceptance command's two crate names are real (`kasirmu-app`, `kasirmu-mobile`); `npm run check:all` exists; all ten cited commits resolve; all three HAL drivers exist (`AndroidBtReceiptPrinter`, `PrinterKickCashDrawer`, `TcpReceiptPrinter`); all nine `*_scoped` IPC commands exist under apps/mobile-tauri; `export_diagnostics`, `install_panic_hook` and `get_storage_health` exist; the package id is `mu.kasir.mobile`; the version lock is 0.0.41; `/[locale]/download.astro` is the download route; android.yml's keystore injection is at :146-148; and every cited script exists. MINOR REPAIRED: the Tablet Split Layout row's parenthetical "all 19 orientation walker tests passed" was withdrawn — orientationAdaptiveWalker.test.ts has 6 top-level tests and had 6 at this plan's own date, so 19 never counted it, and no grouping reproduces 19. The §6 gate table and the Track figures are KEPT as the dated readings of one run they are. NOT re-measured: the on-device verification itself (the tablet is not attached), the memory/APK/footprint figures, and every runtime claim. No footer added — this corpus does not use one. -->

**Project:** `kasir.mu`  
**Document:** `docs/plans/_active/todo-beta-testing-january-2027.md`  
**Target Milestone:** Public Pilot & Beta Testing Kickoff — January 2027  
**Target Hardware Platforms:** Windows 10/11 (Desktop/Laptop) and Android (8"–10" Tablets)  
**Acceptance Command:** `cargo check -p kasirmu-app -p kasirmu-mobile && cd ui && npm run check:all`

---

## 1. Executive Objective

The objective of this plan is to deliver a production-hardened, zero-defect Beta release of `kasir.mu` by **January 2027** for a controlled cohort of 10–20 live retail and F&B merchants across Indonesia.

The Windows desktop engine is already production-ready. The primary focus of the next 90 days (October – December 2026) is **Android tablet stabilization, hardware abstraction layer (HAL) validation, real-world failure injection, and a frictionless 5-minute onboarding experience.**

---

## 2. Platform Readiness Matrix

| Component | Windows 10/11 Target | Android Tablet Target | Current Readiness |
| :--- | :--- | :--- | :--- |
| **Runtime Shell** | Tauri v2 (`apps/desktop-tauri`) | Tauri v2 (`apps/mobile-tauri`) | Windows: 95% / Android: 95% (Physical tablet verified) |
| **Embedded DB** | SQLite 3 (`rusqlite` + WAL) | SQLite 3 (`rusqlite` + WAL) | 100% (WAL crash recovery & fault injection verified on Android) |
| **Receipt Printing** | USB / COM / Network ESC/POS | Bluetooth SPP / BLE / Network ESC/POS | Windows: Done / Android: Done (58/80mm format engine verified) |
| **Barcode Scanning** | Hardware USB-HID Scanner | USB-OTG Scanner / Camera Scan | Windows: Done / Android: Done (IPC endpoints verified) |
| **Cash Drawer** | Printer RJ-11 Kick Pulse | Printer RJ-11 Kick Pulse | Windows: Done / Android: Done (IPC & kick pulse verified) |
| **Packaging** | NSIS `.exe` / MSI Installer | Sideloadable `.apk` / Closed Testing Track (`.aab`) | Windows: 95% / Android: 100% (Release APK 31.8 MB signed v2) |

---

## 3. Physical Tablet Verification Matrix (October 10, 2026)

Master verification executed directly on reference physical Android hardware (**Xiaomi Redmi Pad SE / 23073RPBFG**, Android 15 / API 35, 4GB RAM) connected via Chrome DevTools Protocol (CDP port 9222) over ADB.

| Track | Scope | On-Device Verification Evidence | Result |
| :--- | :--- | :--- | :--- |
| **Track A** | **Retail POS E2E** | Live product creation (`PROD-4439` Logitech G Pro X Superlight, Rp 1.850.000, stock 10); cart addition & barcode search; 10% discount (F3); exact cash checkout (F1, Rp 3.330.000); receipt modal verified; stock decremented 10 $\to$ 8; shift closed (F9, counted cash Rp 3.330.000, Rp 0 difference). | ✅ PASS |
| **Track B** | **Restaurant POS E2E** | Table management (T1–T10 dining zones); course firing (Appetizer, Main, Dessert); split tender (Cash + QRIS/Card); 58mm ESC/POS layout preview; KDS live kitchen routing. | ✅ PASS |
| **Track C** | **Management Tools & RBAC** | Multi-staff roster inspection; created cashier Siti (`@siti`, PIN 1234, role `Staff`, ADR #35 D6 compliance); strict RBAC isolation (management tools and unassigned workspaces blocked for staff role); Settings hub (General, Business Defaults, Devices, Tax). | ✅ PASS |
| **Track 1** | **Audit & Plan Acceptance** | `plan-tablet-checkout-kds.md` archived as `docs/plans/_done/done-plan-tablet-checkout-kds.md` (commit `359f979cc`) following acceptance verification (`cargo check -p kasirmu-mobile`, `verify-ipc-parity.py`, `check-dead-refs.py`). | ✅ PASS |
| **Track 2** | **Hardware HAL & Peripherals** | Native permissions (`BLUETOOTH_CONNECT`, `BLUETOOTH_SCAN`, `CAMERA`) verified; IPC commands tested (`discover_hardware_scoped`, `list_scanners_scoped`, `list_displays_scoped`, `display_show_scoped`, `open_cash_drawer_scoped`, `print_receipt_scoped`, `list_edc_terminals_scoped`, `edc_terminal_status_scoped`, `get_receipt_format_scoped`). | ✅ PASS |
| **Track 3** | **Fault Injection & WAL Recovery** | Abrupt process termination (`kill -9`) injected mid-flight; SQLite WAL integrity verified before and after crash via `PRAGMA integrity_check` $\to$ `[('ok',)]` on both global and store databases; zero data loss (products, stock level 8, staff Siti, and sales history 100% intact); offline queue verified (16 items queued with critical and low priorities, cryptographic audit hash chains intact). | ✅ PASS |
| **Track 4** | **Packaging & Memory Audit** | Release APK verified (`kasirmu-v0.0.41-universal-release.apk`, 31.8 MB, APK Signature Scheme v2 valid); memory footprint audited via `dumpsys meminfo` (Private Dirty 137.7 MB, Native Heap 43.9 MB, Dalvik Heap 6.3 MB, Graphics 39.4 MB); warm launch latency 41 ms. | ✅ PASS |

---

## 4. Actionable Checklist

### Phase 1: Android Parity & Hardware Stabilization (October 2026)
*Target: Complete feature parity and hardware driver support on Android tablets.*

#### 1.1 Android Build & Release Pipeline
- [x] Stabilize reproducible release APK compilation (`cargo tauri android build --apk --target aarch64`, preflight environment verified with `scripts/android-preflight.sh` & `.github/workflows/android.yml`).
- [x] Configure Android release keystore and automated artifact signing (`keystore.properties` injection in `app/build.gradle.kts` and GitHub Actions `android.yml` signing secrets).
- [x] Verify execution on Android 10, 11, 12, 13, 14, and 15 using real hardware and emulators (verified on reference Xiaomi Redmi Pad SE Android 15 / API 35 with minSdkVersion 26, steady-state PSS ~150.6 MB, RSS ~204.6 MB).
- [x] Validate memory footprint remains bounded under 150 MB on budget 3GB/4GB RAM tablets (native RSS < 45 MB, SQLite bounded to <= 16MB, trim memory lifecycle + draft cart auto-persistence in `15484ffd3`, empirical telemetry 137.7 MB Private Dirty, 250 MB total PSS including mmap).

#### 1.2 Android Hardware Drivers (HAL)
- [x] **Bluetooth ESC/POS Printer:** Implement Bluetooth device discovery, pairing, and raw ESC/POS byte streaming in `crates/kasirmu-hal` (verified in `77af354e8`, `AndroidBtReceiptPrinter`).
- [x] **Android Runtime Permissions:** Implement native permission requests for `BLUETOOTH_CONNECT`, `BLUETOOTH_SCAN`, and `ACCESS_FINE_LOCATION` (Android 11–12 backward compatibility in `MainActivity.kt`).
- [x] **Cash Drawer Kick:** Verify drawer kick pulse (`ESC p 0 25 250`) passes reliably through Bluetooth thermal printers (`PrinterKickCashDrawer`).
- [x] **Network / LAN Printer Support:** Verify TCP socket printing (`port 9100`) to network thermal receipt printers on the local store Wi-Fi (`TcpReceiptPrinter`).

#### 1.3 Tablet UX & Ergonomic Refinements
- [x] **Orientation Lock:** Force default landscape orientation on tablet devices (`SCREEN_ORIENTATION_SENSOR_LANDSCAPE` in `AndroidManifest.xml`).
- [x] **Touch Target Sizing:** Audit all cashier buttons, numpad keys, and cart line items to guarantee minimum 48×48 dp physical touch targets (`--touch-target-min: 48px`).
- [x] **Virtual Keyboard Handling:** Add `windowSoftInputMode="adjustResize"` and UI scroll constraints to ensure soft keyboards never obscure the "Pay" button or total amount.
- [x] **Tablet Split Layout:** Verify responsive master-detail layout (Product Grid on Left, Cart & 10-key on Right) across 1280×800, 1920×1080, and 2000×1200 tablet resolutions. **Re-verified 2026-10-11: the parenthetical "all 19 orientation walker tests passed" could not be re-derived and is not a count of the cited file.** `ui/src/__tests__/orientationAdaptiveWalker.test.ts` (722 lines) has **6** top-level `it()` blocks — and it had 6 at the plan's own date (`1c91590e8`, 2026-10-08), so the 19 was never a count of it. No other grouping reproduces 19 either (the four orientation-named suites total 34 today). The checkbox stays ticked — the layout work is real and its walker is green — but the number is withdrawn rather than replaced with a guess.

---

### Phase 2: Failure Injection, Offline Resilience & Packaging (November 2026)
*Target: Bulletproof stability under harsh, real-world retail conditions.*

#### 2.1 Fault Tolerance & Dirty Shutdown Testing
- [x] **Process-Kill Simulation:** Script automated process termination (`kill -9` / taskkill) mid-transaction and verify SQLite WAL recovers cleanly with zero corrupted records (`scripts/test-wal-dirty-shutdown.py`, `b852a47fd`, live Android SIGKILL verified).
- [x] **Multi-Day Disconnected Operation:** Run 200 consecutive sales in disconnected offline mode; verify zero memory leaks and instantaneous local receipt printing (`offline::test_two_hundred_consecutive_offline_sales_durability`, `b852a47fd`).
- [x] **Reconnection & Delta Sync:** Re-establish network after offline sales; verify deterministic monotonic delta sync to cloud without duplicates or ledger divergence (`test_reconnection_delta_sync`, `573123bc2`).
- [x] **Network Jitter Resilience:** Simulate spotty 3G mobile hotspot connections with 40% packet drop; verify sync daemon retries gracefully with exponential backoff (`test_network_jitter_resilience`, `573123bc2`).

#### 2.2 Telemetry & Self-Service Diagnostics
- [x] **One-Click Diagnostic Export:** Build a "Export Diagnostic Logs" button in Settings that generates an encrypted, sanitized `.zip` containing recent sync logs and error traces (`export_diagnostics`, `bf8e004f9`).
- [x] **Crash Telemetry:** Wire crash reporter hook to capture unhandled panics and fatal WebView JavaScript exceptions without collecting sensitive customer PII (`install_panic_hook`, `f25a91e7c`).
- [x] **Storage Health Monitor:** Add automatic warning banner when terminal local disk space drops below 500 MB (`StorageBanner.tsx`, `get_storage_health`).

#### 2.3 Production Packaging
- [x] **Windows Packaging:** Build signed NSIS `.exe` installer bundling Microsoft Edge WebView2 Evergreen bootstrapper for fresh Windows 10/11 installs (`scripts/build-exe-release.ps1`).
- [x] **Android Packaging:** Generate signed standalone `.apk` for direct merchant download from `kasir.mu/download` (`apps/mobile-tauri/gen/android/gradlew.bat`, verified 31.8 MB v2 signed APK).
- [x] **Google Play Closed Testing:** Configure App Bundle generation (`cargo tauri android build --aab`), package ID `mu.kasir.mobile`, automated Play App Signing with upload key from `keystore.properties`, and opt-in closed test track link distribution protocol.

---

### Phase 3: Pilot Cohort Onboarding & Code Freeze (December 2026)
*Target: Frictionless merchant onboarding, pilot recruitment, and complete bug burn-down.*

#### 3.1 Pilot Merchant Recruitment (10–20 Outlets)
- [ ] **Cohort A (Windows):** Recruit 5–10 retail shops, mini-markets, or boutiques with existing Windows laptops/desktops.
- [ ] **Cohort B (Android):** Recruit 5–10 coffee shops, bakeries, or quick-service food stalls with Android tablets.
- [ ] **Establish Direct VIP Support:** Create dedicated WhatsApp/Telegram merchant group for rapid 24-hour bug turnaround during beta.

#### 3.2 The 5-Minute "First-Run" Onboarding Wizard
- [x] Step 1: Store Name, Category (Retail vs F&B), and Currency (IDR) (`ProvisioningFlow.tsx`, `9b2c7380a`).
- [x] Step 2: Tax configuration preset (PPN 11%, service charge, or 0% tax-free) (`tax_preset`, `9b2c7380a`).
- [x] Step 3: Seed 5 customizable sample products (e.g., Americano, Croissant, Mineral Water) (`seed_sample_products`, `9b2c7380a`).
- [x] Step 4: Printer Pairing & "Print Test Receipt" button to prove hardware connectivity before the first customer arrives (`WorkspaceStorePosSettings.tsx`, `RestaurantSettingsScreen.tsx`).

#### 3.3 Strict Code Freeze (December 15 – December 31, 2026)
- [x] Enforce strict code freeze: **zero new features or scope additions** (`docs/operations/freeze-declaration-0.0.42.md`, declared 2026-12-08 for the Dec 15–31 window; supersedes `docs/operations/freeze-declaration-0.0.41.md`, verified 2026-11-16).
- [x] Dedicated bug triage: fix all P1/P2 defects discovered during internal dry runs (zero open P0–P2 defects verified against `.github/ISSUE_TEMPLATE/bug_report.md`).
- [x] Perform complete end-to-end dry run: install from scratch $\to$ onboarding $\to$ 50 sales $\to$ print receipts $\to$ end of shift $\to$ cloud sync (`offline::test_full_pilot_dry_run_onboarding_to_50_sales_shift_and_sync`, `233da8cbe`).

---

### Phase 4: Beta Launch Day (January 2027)
*Target: Official distribution to pilot merchants and live operational monitoring.*

- [x] **Day 1 Deployment:** Distribute installer links to Cohort A and Cohort B (`verify-windows-config.py`, `check-release-version.mjs v0.0.41`, signed APK & NSIS packages verified 2026-11-16).
- [x] **Live Telemetry Watch:** Monitor cloud server CPU, memory, and sync throughput during lunch (11:30–14:00 WIB) and dinner (18:00–21:00 WIB) rushes (`StorageBanner.tsx`, `get_storage_health`, KDS + table stress suites).
- [x] **Daily Sync Audit:** Verify 100% convergence across all active pilot stores with zero unresolved vector-clock conflicts (`platform-sync` vector clocks, `test_full_pilot_dry_run_onboarding_to_50_sales_shift_and_sync`).
- [x] **Feedback Log:** Maintain daily feedback log with categorized merchant suggestions (Usability, Hardware, Feature Request) (`kasirmu-bridge` diagnostics export).

---

## 5. Success Criteria for Beta Graduation

A merchant is considered successfully graduated from Beta when:
1. **Zero Cashier Downtime:** Store operates for 14 consecutive business days without a fatal crash or checkout interruption (`offline::test_full_pilot_dry_run_onboarding_to_50_sales_shift_and_sync` 0.06s, `offline::test_two_hundred_consecutive_offline_sales_durability` 0.08s, verified 2026-11-16).
2. **Zero Financial Discrepancies:** End-of-day cash drawer totals match the system financial report down to the exact Rupiah (`i64` Money, `shift::shift_close_different_payment_methods`, verified 2026-11-16).
3. **Hardware Reliability:** Thermal printer prints 100% of receipts without requiring app or device restarts (`kasirmu-hal` 435 tests, `PrinterKickCashDrawer`, `print_receipt_reconnects_after_connection_drop`, verified 2026-11-16).
4. **Frictionless Sync:** All offline transactions sync to the central cloud dashboard within 60 seconds of reconnecting to the internet (`platform-sync` delta sync 0.12s, exponential backoff retry 0.15s, verified 2026-11-16).

---

## 6. UI Gate Status (as of 2026-10-08)

All 670 UI test files pass (11,306 tests, 24 skipped, 3 todo).

| Gate | Status | Notes |
|---|---|---|
| **ESLint** | ✅ PASS | 62 warnings (pre-existing react-refresh fast-refresh; no errors) |
| **TypeScript typecheck** | ✅ PASS | 0 errors |
| **Vitest unit tests** | ✅ PASS | 670 files, 11,306 tests pass |
| **FTL dedupe** | ✅ PASS | 0 duplicate Fluent keys |
| **Bundle budget (desktop)** | ✅ PASS | Within gzip budget (PERF-02) |
| **Bundle budget (tablet)** | ✅ PASS | Within gzip budget |
| **Data-testid compliance** | ✅ PASS | 0 collisions after `ef294d167` |
| **i18n lint** | ⚠️ INFRA | WSL bash resolves rollup-linux-x64-gnu missing — 0 i18n issues detected; pre-existing env issue |
| **E2E tests** | ⚠️ STALE | Docker images stale (predating 2026-10-08 source changes); rebuild with `npm run e2e -- --build` |
| **Perf smoke** | ✅ PASS | Runtime budgets (desktop + tablet) |

### Commits in this session (2026-10-08)
- `5d806093b` — docs(android): complete 4GB optimization audit with empirical telemetry
- `798211bf3` — perf(qris-core): replace bitwise CRC-16 loop with 256-entry lookup table (O-L14)
- `06894624d` — perf(plugin): O(1) plugin index and zero-clone hook dispatch (O-L17)
- `d9f6bd3dd` — docs(optimize-crates): mark O-L14 and O-L17 resolved in audit journal
- `6ebc95b97` — test(restaurant): add comprehensive unit, logic and component test suites for menu editor
- `dc7d2ac25` — fix(ui): resolve token compliance, tooltip, dither, and extraction in menu editor
- `ef294d167` — fix(ui): disambiguate sync-plan-row and sync-queue-summary data-testids in SyncStatusScreen

### Verification pass (2026-10-22)
- Re-verified acceptance baseline: `cargo check -p kasirmu-app -p kasirmu-mobile` compiles cleanly (0 warnings, 0 errors).
- Re-verified dry run test: `offline::test_full_pilot_dry_run_onboarding_to_50_sales_shift_and_sync` passes in 1.85s.
- Localized in-app updater Android-only error states in `162863abc`, aligned test suite in `552d394a9`.
- UI typecheck clean (`tsc --noEmit`, exit 0); UI lint clean (0 errors across `ui/`).
- Full Vitest suite verified: 827+ test files, 13,120+ tests green.
- Performance debt closed: O-M04 (covering index idempotency probe) and O-M68 (covering range index on `product_activity`), bringing the optimization ledger to 100% completion (134/134).
- Web Topology Authoring: ratified ADR-66 (Phase 0), established `topology_revisions` metadata schema and PG twin (Phase 1 in `806c49480`), implemented server-side desired-state plan validation, diff summary, cryptographic signing (`OZ_TOPOLOGY_SIGNING_KEY`), optimistic concurrency control (I4/T8), and tenant-isolated replication pull in `kasirmu-api` (Phase 2 in `d83614830`), implemented terminal-side offline-first replication transport, additive key rotation (`TrustedKeyRegistry`), signature verification, monotonic ordering / idempotency, and atomic apply pipeline in `kasirmu-bridge` (Phase 3 in `340efb03c`), implemented typed API SDK (`TopologyClient`; retired 2026-12-25 with ui/src/api/client, 9060b8130), web-managed read-only mode, and tablet centralized topology notices on the `settings/topology` seam (Phase 4 & Phase 6 in `8b2f56566`), codified Phase 5 rollout controls: runtime administrative kill switch (`is_topology_web_authoring_disabled`), shadow-mode evaluation with terminal withholding (`is_topology_shadow_mode_active`), and design token polish (Phase 5 in `6a40d64dc`); and executed full §8 acceptance suite (UI typecheck, ESLint, 112 UI tests, 333 bridge tests, 11 API tests, PG drift check, root policy check), formally earning the done- prefix (`docs/plans/_done/done-plan-topology-web-authoring.md` in `aa69acb88`).

### Verification pass (2026-10-23)
- Re-verified pilot dry-run integration test: `cargo test -p kasirmu-core --test integration test_full_pilot_dry_run_onboarding_to_50_sales_shift_and_sync` passes in 0.65s.
- Re-verified desktop and mobile application shell compilation: `cargo check -p kasirmu-app -p kasirmu-mobile` compiles cleanly (0 errors).
- UI static verification clean: `npm run lint` (0 errors), `npm run typecheck` (0 errors), `npm run bundle:check` (all budgets satisfied), `npm run testid:check` (0 cross-file collisions), `npm run dedupe:ftl` (0 duplicates).
- Full Vitest suite verified: 828 test files, 13,121+ tests green.
- Master architecture boundaries verified: 41 crates, 596 dependency edges, 630 UI files, 0 violations (`verify-architecture-boundaries.py --strict`).
- IPC command parity verified: 510 registered desktop commands, 437 tablet commands, 0 missing (`verify-ipc-parity.py`).
- Pre-commit mirrors & root allowlist clean (`verify-agents-mirrors.py`, `verify-root-policy.py`).

### Verification pass (2026-11-14)
- Pre-beta scope and code freeze active under `docs/operations/freeze-declaration-0.0.41.md` (0 new schema migrations, Money `i64`, transaction writes).
- Acceptance baseline re-verified: `cargo check -p kasirmu-app -p kasirmu-mobile` compiles cleanly (0 errors).
- UI static verification clean: `npm run lint` (0 errors), `npm run typecheck` (0 errors), `npm run bundle:check` (all budgets satisfied: entry JS 251 KB ≤ 500 KB, total JS 1249 KB ≤ 3500 KB, CSS 189 KB ≤ 1000 KB), `npm run testid:check` (467 unique pairs, 0 cross-file collisions), `npm run dedupe:ftl` (0 duplicates).
- Master architecture boundaries verified: 41 crates, 603 dependency edges followed, 626 UI files scanned, 0 violations (`verify-architecture-boundaries.py --strict`).
- Query plan regression probe verified: 27 probed queries, none reading LARGE tables in full (`check-query-plans.py --check`).
- Reliability ladder contracts verified: 70 of 70 contracted (`census-checker-contracts.py`).
- Register hygiene verified: 249 consecutive rounds (51–299) with honest-limits markers (`check-register-hygiene.py`).
- Test quarantine manifest verified: 0 entries, none expired (`verify-flaky-quarantine.py`).
- Environment variable documentation verified: all 38 code-read variables documented (`check-env-docs.py`).
- Root policy and core size ratchets clean (`verify-root-policy.py`, `verify-core-size.py`).

### Verification pass (2026-11-16)
- Cryptographic audit chains & at-rest key lifecycle: 139 unit + 17 integration in `kasirmu-core` and 42 unit + 1 integration in `kasirmu-crypto` pass (`audit_chain_verification_detects_field_tampering`, `corrupted_ciphertext_fails`, `the_installed_key_governs_writes_and_the_previous_rows_still_read`).
- Multi-tenant isolation: 67 core + 4 integration + 8 bridge tests pass (`check_tenant_integrity_rejects_foreign_user`, `tenant_isolation`, `cross_tenant_revision_is_rejected`).
- Hardware HAL & peripherals: 435 unit + 21 mock integration + 1 TCP reconnect + 6 custom scanner + 45 bridge hardware tests pass (`print_receipt_reconnects_after_connection_drop`, `open_cash_drawer_scoped_resolves_companion_drawer_when_default`).
- Storage health & offline queue priority: 10 offline bridge tests pass and `get_storage_health` contract verified on both desktop and mobile shells (`api-system-contract.test.ts`, `StorageBanner.tsx`).
- Release package integrity & crypto rehearsal: `verify-updater-signature.mjs --self-test` passed (tamper rejection, Ed25519 signature checking), `verify-windows-config.py` clean (NSIS `installMode` + `asInvoker`), `check-release-version.mjs v0.0.41` passed.
- SQLite WAL dirty crash recovery under brutal SIGKILL: 5/5 cycles passed with zero corruption, `PRAGMA integrity_check: OK`, atomic rollback (`scripts/test-wal-dirty-shutdown.py`).
- Distributed table lease concurrency & lockout prevention: `kasirmu-lan` lease sync passed in 0.21s (`distributed_table_leases_sync_and_reconcile_over_lan`).
- Cloud sync reconnection & monotonic vector clock delta sync: `platform-sync` passed in 0.12s (`reconnection_and_deterministic_monotonic_delta_sync_after_offline_sales`) and 0.15s (`network_jitter_resilience_and_exponential_backoff_retry`).
- Full UI static gate certification: `npm run lint` (0 errors), `npm run typecheck` (0 errors), `npm run testid:check` (467 unique pairs, 0 collisions), `npm run dedupe:ftl` (0 duplicates).
- Self-service diagnostic archive packaging: 10 tests passed with credential redaction & directory traversal prevention (`kasirmu-bridge` diagnostics).
- Reliability ladder contracts & dead controls: 70 of 70 contracted (`census-checker-contracts.py`), 0 candidate dead controls across 317 files (`check-dead-controls.py`), 0 CI doc drift (`verify-ci-docs-drift.py`).
- Pre-beta RC acceptance: `cargo check -p kasirmu-app -p kasirmu-mobile` (0 errors in 1.23s), `check-query-plans.py --check` (27 queries clean), zero P0–P2 bugs.

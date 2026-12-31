//! Re-exports every `#[tauri::command]` module.
//!
//! Adding a new feature module:
//! 1. Create `commands/<feature>.rs` with at least one `#[tauri::command]` async fn.
//! 2. Add `pub mod <feature>;` here.
//! 3. Add the command(s) to the `invoke_handler!` macro in `lib.rs`.

/// Analytics commands (analytics:view — owner/admin/manager only).
pub mod analytics;
/// Audit log commands.
pub mod audit;
/// Authentication commands.
pub mod auth;
/// Authorization commands.
pub mod authz;
/// Own-avatar read command — ADR #49 shim over `kasirmu_bridge::avatars`.
pub mod avatars;
/// Store branding commands.
pub mod branding;
/// External-browser commands (ADR #38).
pub mod browser;
/// Product bundle commands.
pub mod bundles;
/// Category CRUD commands.
pub mod categories;
/// Currency management commands.
pub mod currencies;
/// Customer CRUD commands.
pub mod customers;
/// Export / import commands — ADR #49 shims over `kasirmu_bridge::data`.
pub mod data;
/// Device-link commands (ADR #54 §2.5).
pub mod desktop_link;
/// EDC payment terminal commands.
pub mod edc;
/// Exchange-rate commands.
pub mod exchange_rates;
/// Feature-flag commands.
pub mod features;
/// Fiscal scheme + statutory numbering commands.
pub mod fiscal;
/// Gift-card management commands.
pub mod gift_cards;
/// Hardware / peripheral commands.
pub mod hardware;
/// Health-check commands.
pub mod health;
/// Sales-history commands.
pub mod history;
/// Multi-location inventory, shifts, transactions, thresholds, and pending sale checkout commands.
pub mod inventory;
/// Inventory-count commands.
pub mod inventory_counts;
/// KDS commands.
pub mod kds;
/// KDS device enrollment + device list — ADR #49 shims over `kasirmu_bridge::kds_device`.
pub mod kds_device;
/// KDS routing rules — ADR #49 shims over `kasirmu_bridge::kds_routing`.
pub mod kds_routing;
/// General-ledger commands (chart of accounts, mappings, statements).
pub mod ledger;
/// Organization/Tenant Legal Entity commands.
pub mod legal_entities;
/// Read-only licence commands (the tablet's half of the licence surface).
pub mod license;
/// Local payment method commands (slice 6).
pub mod local_payment;
/// Location commands — the tablet's primary-location read (settings hub).
pub mod locations;
/// Loyalty / rewards commands.
pub mod loyalty;
/// Memo read/consumer commands (list/acknowledge).
pub mod memo;
/// Offline-mode commands.
pub mod offline;
/// Pre-session picker-ticket HMAC (audit-open-findings residual, desktop parity).
pub mod picker_ticket;
/// POS flow commands.
pub mod pos;
/// Product-variant commands.
pub mod product_variants;
/// Product CRUD commands.
pub mod products;
/// Product image write commands — ADR #49 shims over
/// `kasirmu_bridge::products_images`.
pub mod products_images;
/// Promotion commands.
pub mod promotions;
/// Purchasing / supplier / purchase-order commands.
pub mod purchasing;
/// QRIS Auto dynamic charge & settlement-poll IPC (cloud Midtrans).
pub mod qris_auto;
/// Zero-MDR QRIS push notification listener & simulation IPC.
pub mod qris_listener;
/// Receipt format commands (receipt-format axis).
pub mod receipt_format;
/// Accounts Receivable (Piutang / Kasbon) commands.
pub mod receivables;
/// Refund commands.
pub mod refunds;
/// Regional-configuration read commands (settings:read).
pub mod regional;
#[cfg(test)]
#[path = "registration_gate_tests.rs"]
mod registration_gate_tests;
/// Reporting commands.
pub mod reports;
/// Weight-scale commands.
pub mod scale;
/// Settings CRUD commands.
pub mod settings;
/// Initial-setup commands.
pub mod setup;
/// Shift management commands.
pub mod shifts;
/// Staff / employee commands.
pub mod staff;
/// Stock transfer commands.
pub mod stock_transfers;
/// Subscription capability commands (C2.2 tier gates).
pub mod subscription;
/// Sync commands.
pub mod sync;
/// Table management commands.
pub mod tables;
/// Tax-rate / tax-rule commands.
pub mod tax;
/// Payment-terminal commands.
pub mod terminals;
/// Release-profile vocabulary shared by the `*_tests` modules (paid-tier fork
/// predicate + the seeded-row refusal guard). Test-only.
#[cfg(test)]
#[path = "testing_tests.rs"]
pub(crate) mod testing;
/// In-App self-updater commands (todo-android-updater.md).
pub mod updater;
/// Void / cancel commands.
pub mod void;
/// Workspace listing + boot-resolution commands (audit-open-findings residual, desktop parity).
pub mod workspaces;

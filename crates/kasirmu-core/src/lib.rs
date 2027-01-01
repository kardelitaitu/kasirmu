/*
findings: zero unsafe verified (#![deny(unsafe_code)] holds); baseline claims re-verified. Delta files (edc_terminals, loyalty, profile, staff, migrations) reviewed: no new unsafe or production unwrap/expect concerns.
next: none — all open COR findings from the closed campaign resolved | perf: N/A
*/

//! Domain types for kasir.mu.
//!
//! `kasirmu-core` is the foundation crate of the framework. It contains the
//! types every other crate builds on: [`Money`] and [`Currency`] for
//! pricing, [`Cart`] and [`CartLine`] for the sale pipeline, [`Sku`] and
//! [`LineId`] identifiers, the SQL [`migrations`] runner, and the
//! domain-level error type [`CoreError`].
//!
//! Rules enforced here (see `AGENTS.md` for the full policy):
//!
//! - **Money is always `i64` minor units.** Never `f32`/`f64`.
//! - **All public items have `///` docs.** Library consumers depend on them.
//! - **`#![deny(unsafe_code)]`** is on; open a discussion before adding `unsafe`.
//! - **`missing_docs` is warned** via `[lints] workspace = true` in
//!   `Cargo.toml`, inherited from `[workspace.lints]`; new public items must
//!   be documented.

#![deny(unsafe_code)]
// P2-5: `clippy::pedantic` is enabled HERE, at the crate root, rather than in
// `Cargo.toml`. This crate carries `[lints] workspace = true`, and Cargo refuses
// to combine that with a local `[lints.clippy]` table — `cargo metadata` fails
// with "cannot override `workspace.lints` in `lints`, either remove the
// overrides or `lints.workspace = true` and manually specify the lints". A
// crate-root attribute *composes* with the workspace table instead of
// conflicting with it, so `missing_docs` and any future workspace lint are still
// inherited and no crate has to opt out of the shared table. Same approach as
// `foundation` (see its `src/lib.rs`).
//
// Baseline measured 2026-09-29: 1,902 distinct pedantic findings across 47
// lints. (Measure with `--all-targets` and DEDUPE on file:line:col — the crate
// is compiled as both `lib` and `lib test`, so every non-test finding is
// reported twice and a raw tally reads ~1.8x high.) The allows below account
// for 1,621 of them; the remaining 281 were fixed.
#![warn(clippy::pedantic)]
// Documentation lints — 1,427 findings, prose rather than behaviour (`# Errors`
// sections, backticks in doc comments, `#[must_use]` on getters). Named
// explicitly rather than left off, so the debt stays visible instead of silently
// absent. Identical rationale to `foundation`.
#![allow(clippy::missing_errors_doc)] // 778
#![allow(clippy::doc_markdown)] // 462
#![allow(clippy::must_use_candidate)] // 184
#![allow(clippy::missing_panics_doc)]
#![allow(rustdoc::redundant_explicit_links)]
// 3
// 10 findings, all in `db/` query helpers that accept an owned aggregate and
// hand it to a `&T` boundary. Taking `&T` at the signature cascades up every
// caller — the public `Store` surface plus ~90 test call sites — for no
// behavioural gain, so the owned signature stays. Same call as `foundation`.
#![allow(clippy::needless_pass_by_value)]
// Judgement classes — the lint fires on a shape that is deliberate here, and
// "fixing" it is a readability argument rather than a correctness one. The
// counts are the 2026-09-29 baseline: tracked debt, not a clean bill.
#![allow(clippy::too_many_lines)] // 33 — long but linear report/query builders
#![allow(clippy::unreadable_literal)] // 34 — unseparated literals (epoch stamps, minor units)
#![allow(clippy::similar_names)] // 16 — e.g. `conn`/`conn2` in transaction helpers
#![allow(clippy::match_same_arms)] // 15 — arms kept split for domain clarity
#![allow(clippy::used_underscore_binding)] // 13 — `_`-prefixed bindings that are read
#![allow(clippy::items_after_statements)]
// 12 — nested helpers declared next to use
// 16 findings, every one `use super::*;` in a `db/` module. Those modules are
// paired with a `#[path = "..._tests.rs"] mod tests` child that itself does
// `use super::*;` to inherit the parent's imports. Clippy's auto-expansion of
// the glob only sees names used in the lib target, so it silently drops names
// the child test module needs (e.g. `Currency`) — applying it broke the lib-test
// build. The glob is load-bearing here, not lazy.
#![allow(clippy::wildcard_imports)]
// SQLite boundary casts — `i64` <-> `f64` for money and `u64` <-> `i64` for row
// counts. Each site is a deliberate conversion at the storage edge, bounded by
// an invariant the lint cannot see.
#![allow(clippy::cast_possible_truncation)] // 7
#![allow(clippy::cast_sign_loss)] // 6
#![allow(clippy::cast_possible_wrap)]
// 5
// 20 findings, all HTML/CSV report builders in `export/` that do
// `s.push_str(&format!(...))`. Clippy's `write!` form needs `use
// std::fmt::Write` plus an error path for a write that cannot fail on a
// `String`, which is more noise than the append it replaces. Left as-is.
#![allow(clippy::format_push_string)]
// Signature-shaping lints, each on a single public helper:
//  * `implicit_hasher` (2) — `&HashMap<String, String>` on `validate_config_with`
//    and the `.kasirpkg` manifest reader. The default hasher is the intended
//    contract; generalising over `S: BuildHasher` would ripple to callers for
//    no gain in a validator that never hashes adversarially.
//  * `unnecessary_wraps` (1) — `location_resolver` keeps `Result` on a path that
//    is currently infallible so the caller's `?` chain does not change shape
//    when it grows a fallible branch.
#![allow(clippy::implicit_hasher, clippy::unnecessary_wraps)]
// Intent judgements on match arms and file-name checks:
//  * `match_wildcard_for_single_variants` (2) — the `_` arm is deliberate: it is
//    the "any future variant" arm in a test asserting today's behaviour.
//  * `case_sensitive_file_extension_comparisons` (2) — `migrations` compares
//    against `.sql` / `.pg.sql` on purpose; `Path::extension()` returns only the
//    last component and cannot express the `.pg.sql` case.
#![allow(clippy::match_wildcard_for_single_variants)]
// `deprecated_attributes_without_since` (newer clippy than the pinned
// 1.98.1, hence `unknown_lints` in the same attribute): the seven
// `#[deprecated]` items here predate any recorded deprecation version, and
// inventing a `since` would state a release fact nobody verified. The note
// on each item names the replacement, which is the actionable half.
#![allow(unknown_lints, clippy::deprecated_attributes_without_since)]
#![allow(clippy::case_sensitive_file_extension_comparisons)]

/// Immutable audit log — cash management and data-modification events.
pub use kasirmu_license::attestation;
/// Desktop device-link client (ADR #54 §2.5): PKCE plus the two link calls.
/// Lives in kasirmu-license (the licence-server HTTP client crate);
/// re-exported so `kasirmu_core::desktop_link` paths are unchanged.
pub use kasirmu_license::desktop_link;

pub use foundation::audit;
/// Authentication and session management.
pub mod auth;
/// Feature-availability verdicts — *why* a feature is unavailable.
pub mod availability;
/// Deployed-build fingerprint verdict (ADR #57 §2.1/§2.2).
pub use foundation::build_fingerprint;
/// In-memory and Redis-backed caching.
pub mod cache;
/// Open cart and checkout session.
pub mod cart;
/// Cash-in / cash-out drawer transactions.
pub mod cash_payout;
/// Product category tree.
pub mod category;
/// Startup configuration validator — checks env vars before the app boots.
pub use foundation::config_validator;
/// Cryptographic helpers — encrypt sensitive data at rest.
pub mod crypto;
/// Customer profiles and contact data.
pub mod customer;
/// SQLite data access layer — one module per domain aggregate.
pub mod db;
/// Downgrade assessment — which existing resources exceed a lower tier's quotas.
///
/// Lives in `foundation` since 2026-12-31 (core-ceiling extraction);
/// re-exported so `kasirmu_core::downgrade::…` call sites are unchanged.
pub use foundation::downgrade;
/// Domain error types.
pub mod error;
/// Domain event types for cross-crate communication.
pub mod events;
// Note: ExchangeRateRow lives in `modules-currency` and is NOT re-exported here.
// The old `pub mod exchange_rate` shim was removed in R2 Phase 4, and the
// deprecated Store currency shims were retired 2026-09-28 (ADR-61), so this crate
// no longer depends on modules-currency outside its dev-dependencies.
/// Feature-gate registry and runtime guards.
pub mod entitlements;
/// Unified analytics export — JSON bundle of all report types.
pub mod export;
pub mod features;
/// Gift cards — issue, redeem, top-up, freeze, balance checks.
pub mod gift_card;
/// Stock-on-hand queries and reservation.
pub mod inventory;
/// Inventory audit transactions (ADR-18 §9a + §9b; ADR-19 §3.2).
pub use foundation::inventory_transaction;
/// kasir.mu package metadata reader (`.kasirpkg` bundles).
pub mod kasirpkg;
/// Kitchen Display System order pipeline.
pub use foundation::kds;
/// Organization/Tenant legal business identity.
pub mod legal_entity;
/// Licence cache/store lane (SQLite half; pure+HTTP in kasirmu-license).
pub mod license_cache;
/// License server client — verify, activate, renew subscriptions (ADR #9).
///
/// Pure + HTTP licence code lives in `kasirmu-license` since 2026-12-25
/// (core-ceiling policy E extraction); re-exported here with the core
/// cache/store functions so `kasirmu_core::license_verification::…` call
/// sites are unchanged. The `Result` wrappers preserve the historical
/// `CoreError` surface via `From<LicenseError>`.
pub mod license_verification {
    pub use kasirmu_license::*;

    pub use crate::license_cache::{
        apply_crl_to_cache, apply_license_verdict_to_cache, is_revoked_in_cached_crl,
        refresh_subscription_status_from_server, store_subscription,
    };

    use crate::error::CoreError;

    /// Activate a licence key (core-error surface; see kasirmu-license).
    pub async fn activate_license(
        req: &ActivateLicenseRequest,
    ) -> Result<ActivateLicenseResponse, CoreError> {
        Ok(kasirmu_license::activate_license(req).await?)
    }

    /// Renew a licence (core-error surface; see kasirmu-license).
    pub async fn renew_license(
        req: &RenewLicenseRequest,
    ) -> Result<RenewLicenseResponse, CoreError> {
        Ok(kasirmu_license::renew_license(req).await?)
    }

    /// Check licence status (core-error surface; see kasirmu-license).
    pub async fn check_license_status(
        api_key: &str,
        machine_id: &str,
        build_fingerprint: Option<&str>,
        hardware_fingerprint: Option<&str>,
        hardware_token: Option<&str>,
    ) -> Result<LicenseStatusResponse, CoreError> {
        Ok(kasirmu_license::check_license_status(
            api_key,
            machine_id,
            build_fingerprint,
            hardware_fingerprint,
            hardware_token,
        )
        .await?)
    }

    /// Pause a subscription (core-error surface; see kasirmu-license).
    pub async fn pause_subscription(
        api_key: &str,
        pause_months: u8,
    ) -> Result<PauseResumeResponse, CoreError> {
        Ok(kasirmu_license::pause_subscription(api_key, pause_months).await?)
    }

    /// Resume a subscription (core-error surface; see kasirmu-license).
    pub async fn resume_subscription(api_key: &str) -> Result<PauseResumeResponse, CoreError> {
        Ok(kasirmu_license::resume_subscription(api_key).await?)
    }

    /// Verify a licence signature (core-error surface; see kasirmu-license).
    pub fn verify_license_signature(
        payload: &str,
        signature_base64: &str,
    ) -> Result<(), CoreError> {
        Ok(kasirmu_license::verify_license_signature(
            payload,
            signature_base64,
        )?)
    }

    /// Verify a licence signature with an explicit PEM (core-error surface).
    ///
    /// ADR-81: the production trust anchor is the embedded key, reached via
    /// [`verify_license_signature`]. This seam lets a caller that holds its own
    /// public key verify the same way `verify_crl_signature_with_pem` does,
    /// which is how the entitlement tests sign with a throwaway keypair.
    pub fn verify_license_signature_with_pem(
        payload: &str,
        signature_base64: &str,
        pem: &str,
    ) -> Result<(), CoreError> {
        Ok(kasirmu_license::verify_license_signature_with_pem(
            payload,
            signature_base64,
            pem,
        )?)
    }

    /// Verify a CRL signature (core-error surface; see kasirmu-license).
    pub fn verify_crl_signature(
        payload: &str,
        signature_base64: &str,
    ) -> Result<CrlPayload, CoreError> {
        Ok(kasirmu_license::verify_crl_signature(
            payload,
            signature_base64,
        )?)
    }

    /// Verify a CRL signature with an explicit PEM (core-error surface).
    pub fn verify_crl_signature_with_pem(
        payload: &str,
        signature_base64: &str,
        pem: &str,
    ) -> Result<CrlPayload, CoreError> {
        Ok(kasirmu_license::verify_crl_signature_with_pem(
            payload,
            signature_base64,
            pem,
        )?)
    }

    /// Fetch the licence CRL (core-error surface; see kasirmu-license).
    pub async fn fetch_license_crl(base_url: Option<&str>) -> Result<CrlResponse, CoreError> {
        Ok(kasirmu_license::fetch_license_crl(base_url).await?)
    }
}
/// Location profile settings.
pub mod location_profile;
/// Workspace-to-location resolution — which inventory location should a POS deduct from? (ADR-19 §4).
pub mod location_resolver;
/// Loyalty program — points, tiers, and redemption.
pub mod loyalty;
/// General ledger posting contracts and double-entry invariants.
pub use foundation::ledger;
/// Memo lifecycle — status/delivery state machines, duration, and stop rule.
///
/// Lives in `foundation` since 2026-12-25 (core-ceiling policy E extraction);
/// re-exported so `kasirmu_core::memo::…` call sites are unchanged.
pub use foundation::memo;
/// Posted account history and running statements.
pub mod ledger_history;
pub mod ledger_journals;
/// Tenant and currency scoped account mappings for ledger posting.
pub mod ledger_mapping;
pub mod ledger_periods;
/// Financial statements derived from posted journals.
pub mod ledger_reports;
/// Standard chart-of-accounts seeding for a tenant and currency.
pub mod ledger_seed;
/// Configured settlement posting for sales, settlements, and payouts.
pub mod ledger_settlement;
/// Atomic persistence for validated general-ledger journals.
pub mod ledger_store;
/// SQL migration definitions embedded at compile time.
pub mod migrations;
/// Money and currency primitives (re-exported from `foundation`).
pub mod money;
/// Offline queue — queued mutations for sync when connectivity returns.
pub use foundation::offline;
/// Accounts Payable (Hutang) domain model — status machine and row shapes.
pub use foundation::payable;
/// Payment processing and split-tender allocation.
pub mod payment;
/// Product popularity scoring (ADR #37) — pure decayed/smoothed blend,
/// re-exported from `foundation` (core-ceiling extraction: the formula is
/// pure computation over event counts, so it lives below core; the
/// `kasirmu_core::popularity` path is unchanged for callers).
pub use foundation::popularity;
/// Product catalog — SKU, price, type, metadata.
pub mod product;
/// Product bundles — sell multiple SKUs as one item.
pub mod product_bundle;
/// Product variants — sizes, colours, options.
pub mod product_variant;
/// Discount and promotion rules (in `foundation`; re-exported).
pub use foundation::promotion;
/// Promotion discount engine — `CoreError` wrappers over the foundation engine.
pub mod promotion_engine;
/// Purchase orders — order stock from suppliers.
pub use foundation::purchase_order;
/// Sliding-window rate limiter for login PIN attempts.
///
/// Lives in `foundation` since 2026-12-28 (core-ceiling extraction);
/// re-exported so `kasirmu_core::rate_limiter::…` call sites are unchanged.
pub use foundation::rate_limiter;
/// Accounts Receivable (Piutang / Jual Tempo / Kasbon) domain model — status machine and row shapes.
pub use foundation::receivable;
/// Product recipes — bill-of-materials for make-from-scratch items.
pub mod recipe;
/// Refund and return processing.
pub mod refund;
/// Regional configuration — the market facts a location trades under
/// (locale / timezone / currency) and the Location → Legal Entity →
/// Organization → built-in chain that resolves them.
pub mod regional;
/// Completed sale records and sale-line items.
pub mod sale;
/// Sale-deduction result types — CompleteSaleResult vs PartialStockResult (ADR-19 §2).
pub mod sale_deduction;
/// Service health contracts — shared state vocabulary for license, sync,
/// payment and device connectivity, and the license-server classifier.
/// Server origin resolution — the one compiled definition of the unified
/// auth+sync deployment URL (ADR #55).
pub use kasirmu_license::server_origin;

/// Active user session state.
///
/// Lives in `foundation` since 2026-12-31 (core-ceiling extraction);
/// re-exported so `kasirmu_core::session::…` call sites are unchanged.
pub use foundation::session;
pub use kasirmu_license::service_health;
/// Persistent key-value settings store.
pub mod settings;
/// Cashier shift open/close and float management.
///
/// Lives in `foundation` since 2026-12-31 (core-ceiling extraction);
/// re-exported so `kasirmu_core::shift::…` call sites are unchanged.
pub use foundation::shift;
/// Stock-keeping unit identifier.
pub mod sku;
/// Stock-count and inventory adjustment.
pub use foundation::stock_count;
/// Inter-store stock transfers.
pub mod stock_transfer;
/// Read-only `stock_summary` vs `stock_movements` reconciliation report (C12).
///
/// Lives at `src/db/stock_variance.rs` but is declared here rather than in
/// `db/mod.rs` (the `#[path]` is load-bearing, matching `products.rs`'s child
/// modules): the report is a self-contained read surface with no `Store`
/// internals, and keeping the declaration out of the `db` facade leaves that
/// file's module list to the domain aggregates it already owns.
#[path = "db/stock_variance.rs"]
pub mod stock_variance;
/// Tenant subscription and license state.
pub mod subscription;
/// Supplier directory.
pub mod supplier;
/// LAN peer discovery for offline sync.
pub mod sync;
/// Pending-sync push/pull client.
pub mod sync_client;
/// Restaurant table management — floor plan positions and statuses.
pub mod table;
/// Tax-rate catalog.
pub mod tax_rate;
/// Registered terminal device.
pub mod terminal;
/// Per-terminal feature overrides per store.
pub mod terminal_override;
/// Terminal profile configuration.
pub mod terminal_profile;
pub use foundation::timezone;
/// Semantic validation for the topology graph (ADR #34 contract gates).
///
/// Lives in `foundation` since 2026-12-25 (core-ceiling policy E extraction);
/// re-exported so `kasirmu_core::topology::…` call sites are unchanged.
pub use foundation::topology;
/// Staff user accounts and role-based access control.
pub mod user;
/// Per-user display preferences (card size, font size, etc.).
pub mod user_preferences;
/// WebP dimension-header parsing and the 512 px product-image ceiling.
///
/// Lives in `foundation` since 2026-12-26 (core-ceiling extraction);
/// re-exported so `kasirmu_core::webp::…` call sites are unchanged.
pub use foundation::webp;
/// Workspace type keys — the vertical a workspace instance is licensed for.
///
/// Lives in `foundation` since 2026-12-25 (core-ceiling policy E extraction);
/// re-exported so `kasirmu_core::workspace_type::…` call sites are unchanged.
pub use foundation::workspace_type;

/// Generate a new time-ordered UUIDv7 primary key.
///
/// UUIDv7 embeds a millisecond-precision timestamp in the high bits,
/// providing better B-tree index locality in SQLite and preventing
/// ID collisions when multiple offline registers generate IDs
/// independently (ADR #6).
///
/// Use this helper for all new entity IDs. Avoid `Uuid::new_v4()`
/// in production code.
#[must_use]
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// Default optimistic concurrency version (ADR #6).
///
/// Used as the `#[serde(default)]` value for [`Product::version`]
/// and [`Sale::version`] so that deserialization from pre-migration
/// payloads succeeds.
#[doc(hidden)]
pub fn default_version() -> i64 {
    1
}

pub use audit::{AuditEntry, AuditReviewCheckpoint};
#[cfg(feature = "cache-redis")]
pub use cache::redis_cache::RedisCache;
pub use cache::{Cache, NoopCache, create_cache};
pub use cart::{Cart, CartError, CartId, CartLine};
pub use cash_payout::CashPayout;
pub use category::Category;
pub use customer::Customer;
pub use db::audit::{AUDIT_SHIP_ACTION, AuditChainVerificationResult, AuditShipPayload};
pub use db::facade::ReportingFacade;
pub use db::plans::TenantPlan;
pub use db::reports::{
    CategoryBreakdownRow, DailyRevenueRow, HourlyHeatmapRow, LowStockAlert, MonthlyRevenueRow,
    StockAlertEvent, TopProductRow, WeeklyRevenueRow,
};
pub use db::tax::TaxSaleScope;
pub use db::{ProductWithDetails, RemoteSyncFailure, Store};
pub use error::{CoreError, CoreErrorKind};
pub use features::{
    Feature, FeatureGuard, FeatureGuardRegistry, FeatureRegistry, KdsFeatureGuard,
    ShiftFeatureGuard,
};
pub use foundation;
pub use foundation::{InvalidTransition, SaleStatus};
pub use gift_card::{
    GiftCard, GiftCardFilter, GiftCardTransaction, GiftCardWithTransactions, IssueGiftCardInput,
    RedeemGiftCardResult,
};
pub use inventory::{
    CANONICAL_DEFAULT_LOCATION_UUID, Inventory, InventoryLocation, InventoryShift, LocationId,
    StockThreshold, WorkspaceInventoryLocation,
};
pub use inventory_transaction::{
    InventoryTransaction, InventoryTransactionId, InventoryTransactionLine,
    InventoryTransactionType,
};
pub use kds::{
    CreateKdsLineItemInput, CreateKdsOrderInput, KdsLineItem, KdsModifier, KdsOrder, KdsStatus,
    RegisterKdsDeviceInput, UpdateKdsOrderItemsInput,
};
pub use legal_entity::{LegalEntity, UpdateLegalEntity};
pub use location_profile::LocationProfile;

/// Deprecated compatibility alias for the pre-Phase 1 site-unit name.
#[deprecated(note = "use LocationProfile; Store is now Location")]
pub type StoreProfile = LocationProfile;
pub use db::fiscal::{DocumentKind, DocumentNumberSequence, FiscalScheme, ResetPeriod};
pub use location_resolver::{
    get_default_location_id, resolve_all_locations, resolve_location_chain_for_sku,
    resolve_primary_location,
};
pub use loyalty::{LoyaltyAccount, LoyaltyAccountWithDetails, LoyaltyTier, LoyaltyTransaction};
pub use money::{Currency, Money, format_minor};
pub use offline::{OfflineQueueItem, OfflineQueueStatus, SyncPriority};
pub use payment::{Payment, PaymentSplitArg};
pub use platform_core::permission_registry;
pub use platform_core::rbac::{AuthorizationError, has_permission, permissions};
pub use product::{Product, ProductType};
pub use product_bundle::{BundleItem, BundleWithItems, ProductBundle};
pub use product_variant::ProductVariant;
pub use promotion::{Promotion, PromotionApplication, PromotionType};
pub use promotion_engine::{compute_discount, compute_discount_unscoped};
pub use purchase_order::{PurchaseOrder, PurchaseOrderLine, PurchaseOrderWithLines};
pub use rate_limiter::LoginRateLimiter;
pub use recipe::RecipeItem;
pub use refund::{Refund, RefundLine};
pub use regional::{
    ActiveMarketProfile, ConfigScope, RegionalConfig, RegionalLayer, RegionalMarketPreset,
    RegionalValue, StatutoryTaxCategory, load_active_market_profile, regional_preset_for_country,
    regional_tax_regime_for_country, statutory_tax_rate_bps_for_country,
    verify_regional_mutation_allowed,
};
pub use sale::{Sale, SaleLine, validate_sale_charges};
pub use sale_deduction::{
    CompleteSaleResult, LocationAllocation, LocationStock, PartialStockResult, ResolvedShortfall,
    Shortfall, StockDeduction,
};
pub use settings::Settings;
pub use shift::Shift;
pub use sku::{LineId, Sku};
pub use stock_count::{CountType, StockAdjustment, StockCount, StockCountLine, StockCountStatus};
pub use stock_transfer::{StockTransfer, StockTransferLine};
pub use subscription::{InstanceStatus, SubscriptionTier, TenantSubscription};
pub use supplier::Supplier;
pub use sync_client::derive_sync_url_if_unset;
pub use table::{Table, TableStatus};
pub use terminal::Terminal;
pub use terminal_override::TerminalFeatureOverride;
pub use terminal_profile::TerminalProfile;
pub use user::{Role, User, builtin_roles, seed_users};
pub use user_preferences::UserPreferences;

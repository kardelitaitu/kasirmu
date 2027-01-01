/*
findings: zero unsafe, no IO in its own source, minimal deps (tracing + chrono added 2026-09-28 — see Cargo.toml; chrono's clock feature reaches the OS clock transitively, so this is a claim about this crate, not its graph), missing_docs enforced. Money audit COMPLETE: money.rs and percentage.rs arithmetic verified exemplary (overflow-free decomposition, i64::MIN-safe format_minor, checked_* everywhere, currency-mismatch -> None, no floats); MONEY-AUDIT-2/3 fixes verified intact; no float misuse in money paths (popularity.rs floats are non-money analytics).
next: none | perf: Copy types in hot paths
Slice E (dto/contracts/contact/enums) is CLOSED 2026-10-04, not open: the
archived audit records it complete — '### Slice E — contracts.rs (476),
enums.rs (359), contact.rs (393), dto.rs (447) -- foundation COMPLETE'
(docs/records/superseded/2026-09-29-2026-08-31-glm-5.3f-crates-audit.md) — and all four
files plus their _tests.rs siblings ship (foundation/src/{contracts,enums,
contact,dto}.rs). The former 'still open' text was the pre-audit queue, not
live work.
*/

// P2-5: `clippy::pedantic` is enabled HERE, at the crate root, rather than in
// `Cargo.toml`. Both this crate and `kasirmu-core` carry `[lints] workspace = true`,
// and Cargo refuses to combine that with a local `[lints.clippy]` table —
// `cargo metadata` fails with "cannot override `workspace.lints` in `lints`, either
// remove the overrides or `lints.workspace = true` and manually specify the lints".
// A crate-root attribute *composes* with the workspace table instead of conflicting
// with it, so `missing_docs` and any future workspace lint are still inherited and
// no crate has to opt out of the shared table.
#![warn(clippy::pedantic)]
// Documentation lints — 107 findings, prose rather than behaviour (`# Errors`
// sections, backticks, `#[must_use]`). Named explicitly rather than left off, so
// the debt stays visible instead of silently absent.
#![allow(clippy::missing_errors_doc)]
#![allow(clippy::doc_markdown)]
#![allow(clippy::must_use_candidate)]
#![allow(clippy::missing_panics_doc)]
// `dto.rs` uses `Option<Option<T>>` as the PATCH tri-state — key absent vs
// explicitly null vs present. Collapsing it to `Option<T>` would delete a
// distinction the wire contract depends on, so the lint is wrong here.
#![allow(clippy::option_option)]
// `validate_range` is generic over `T: PartialOrd + Display`. Taking `T` by value
// is the right signature for a numeric range check; `&T` would force every caller
// to borrow literals for no benefit.
#![allow(clippy::needless_pass_by_value)]

//! Foundation crate for kasir.mu.
//!
//! Contains the value objects, contracts, enums, and error types that
//! are shared across all other crates. This crate has minimal
//! dependencies so it can be used everywhere without pulling in heavy
//! transitive deps. The one logging dep, `tracing`, arrived with
//! [`ProductType::parse_stored_or_default`] (2026-09-28): that parser is needed
//! below `kasirmu-core` and inside `modules-inventory` alike, so this tier is its
//! only non-duplicating home.
//!
//! # What may live here
//!
//! This crate is the bottom of the dependency graph, so anything it takes on is taken on by every
//! other crate. The rule: **pure computation, value types and thin facades are welcome; a database
//! driver, an async runtime, network IO, or a platform service is not.** One recorded exception:
//! [`data_paths`] and [`pre_pull_backup`] carry `std`-only filesystem helpers (path policy,
//! backup rotation) moved down from kasirmu-bridge — no driver, runtime or platform service
//! rides along, and every caller above the bridge would otherwise duplicate the policy. Two judgement
//! calls are recorded rather than hidden: `tracing` (a facade that does nothing without a subscriber
//! installed) arrived with `ProductType::parse_stored_or_default`'s documented warning, and `chrono`
//! arrived with three sales constructors that stamp `created_at`. Both came in on 2026-09-28 with
//! moved domain types — see `docs/decisions/2026-09-28-adr61-architecture-boundary-rule-tiers.md`,
//! D6 and D7, which also record why the clock was not chased out of this tier.
//!
//! # Contents
//!
//! - [`assignments`] — role-assignment scope types and fail-closed grant rules (ADR #35 D5)
//! - [`audit_dto`] — audit wire DTOs/args, cursor/review/date rules, CSV rows
//! - [`memo`] — memo lifecycle/delivery state machines and duration rules
//! - [`money`] — [`Money`] and [`Currency`] primitives
//! - [`sku`] — [`Sku`] and [`LineId`] identifiers
//! - [`cart`] — [`Cart`], [`CartLine`], [`CartId`], [`CartError`]
//! - [`config_validator`] — startup configuration validation (live environment and supplied-map forms)
//! - [`enums`] — shared enums ([`SaleStatus`], [`PaymentMethod`])
//! - [`contracts`] — [`Module`], [`Service`], [`EventHandler`] traits
//! - [`errors`] — shared error types
//! - [`data_paths`] — data-management path policy (output-path protection, export arms/window)
//! - [`desktop_link`] — device-link callback shapes, browser pages, redirect parsing and link policy
//! - [`identity`] — identity normalisation/classification seam and the CRDT tenant gate
//! - [`pre_pull_backup`] — pre-pull backup naming, retention and disposal
//! - [`rate_limiter`] — sliding-window login PIN rate limiter
//! - [`topology`] — semantic validation for the topology graph
//! - [`topology_envelope`] — topology envelope, settings-key and template-name logic
//! - [`topology_revision`] — topology revision shapes and normalisation rules
//! - [`sync_dto`] — cloud-sync wire types, settings validation and write plans
//! - [`sync_wire`] — offline-queue and sync push/pull/auth/memo wire vocabulary, canonical JSON (ADR-80)
//! - [`offline`] — compatibility re-export of the `sync_wire` queue vocabulary, plus `RemoteSyncFailure`
//! - [`workspace_type`] — workspace vertical keys
//! - [`regional`] — regional scope chain, market presets and axis validation
//! - [`session`] — immutable session scope resolved at login/startup
//! - [`shift`] — cashier shift with cash reconciliation
//! - [`time_verdict`] — deadline/window/freshness verdicts with the boundary named
//! - [`popularity`] — product popularity scoring/forecast formula (ADR #37)
//! - [`promotion`] / [`promotion_engine`] — promotion rules and the pure, fail-closed discount engine
//! - [`updater`] — Android update manifest contract and pure update decision
//! - [`ledger_periods`] — accounting-period row shape and pure window validation
//! - [`provisioning`] — first-run provisioning mode/kind/record value types (ADR #56)
//! - [`supplier`] — supplier/vendor domain type

#![deny(unsafe_code)]

pub mod analytics;
pub mod assignments;
pub mod audit;
pub mod audit_dto;
pub mod audit_security;
pub mod barcode;
pub mod boolean;
pub mod build_fingerprint;
pub mod cart;
pub mod config_validator;
pub mod constants;
pub mod contact;
pub mod contracts;
pub mod customer;
pub mod customers_dto;
pub mod data_dto;
pub mod data_paths;
pub mod desktop_link;
pub mod downgrade;
pub mod dto;
pub mod enums;
pub mod errors;
pub mod events;
pub mod gift_card;
pub mod identity;
pub mod inventory;
pub mod inventory_transaction;
pub mod kds;
pub mod lan_passphrase;
pub mod ledger;
pub mod ledger_periods;
pub mod ledger_stamp;
pub mod loyalty;
pub mod memo;
pub mod memo_dto;
pub mod money;
pub mod offline;
pub mod offline_dto;
pub mod payable;
pub mod percentage;
pub mod popularity;
pub mod pre_pull_backup;
pub mod products_dto;
pub mod profile;
pub mod promotion;
pub mod promotion_engine;
pub mod provisioning;
pub mod purchase_order;
pub mod rate_limiter;
pub mod receipt_code;
pub mod receipt_format;
pub mod receivable;
pub mod regional;
pub mod sales;
pub mod session;
pub mod shift;
pub mod shift_report;
pub mod sku;
pub mod staff_dto;
pub mod stock_count;
pub mod subscription_tier;
pub mod supplier;
pub mod sync_dto;
pub mod sync_wire;
pub mod tax;
pub mod terminal;
pub mod time_verdict;
pub mod timestamp;
pub mod timezone;
pub mod topology;
pub mod topology_envelope;
pub mod topology_model;
pub mod topology_revision;
pub mod updater;
pub mod validation;
pub mod webhook_destination;
pub mod webp;
pub mod workspace_dto;
pub mod workspace_type;

pub use barcode::Barcode;
pub use cart::{Cart, CartError, CartId, CartLine, normalize_course};
pub use constants::{
    BASIS_POINTS_DENOMINATOR, DEFAULT_CURRENCY_CODE, MAX_DISCOUNT_PERCENT, MAX_NAME_LENGTH,
    MAX_SKU_LENGTH, PIN_MIN_LENGTH,
};
pub use contact::{Email, Phone};
pub use contracts::{EventHandler, HandlerType, Module, ModuleContext, Service};
pub use customer::Customer;
pub use enums::{InvalidTransition, PaymentMethod, SaleStatus};
pub use errors::{ConflictError, NotFoundError, ValidationError};
pub use identity::{
    first_noncanonical_reference, validate_identity, validate_identity_exact,
    validate_optional_identity_exact,
};
pub use inventory::{
    CANONICAL_DEFAULT_LOCATION_UUID, Category, Inventory, InventoryLocation, InventoryShift,
    LocationId, Product, ProductType, StockThreshold, WorkspaceInventoryLocation,
};
pub use lan_passphrase::{
    LAN_PASSPHRASE_MIN_CHARS, LAN_PASSPHRASE_MIN_ENTROPY_BITS, LanPassphraseError,
    estimate_lan_passphrase_entropy_bits, validate_lan_passphrase,
};
pub use loyalty::{
    GiftCard, GiftCardFilter, GiftCardTransaction, GiftCardWithTransactions, IssueGiftCardInput,
    LoyaltyAccount, LoyaltyAccountWithDetails, LoyaltyTier, LoyaltyTransaction,
    RedeemGiftCardResult, compute_points, lifetime_spend_reversal_delta, loyalty_reversal_delta,
};
pub use money::{Currency, InvalidCurrencyCode, Money, format_minor};
pub use percentage::Percentage;
pub use rate_limiter::{DEFAULT_MAX_TRACKED_USERNAMES, LoginRateLimiter};
pub use sales::{Refund, RefundLine, Sale, SaleLine, default_version};
pub use sku::{LineId, Sku};
pub use tax::{RoundingMode, TaxRate, TaxRateScope};
pub use terminal::{Terminal, TerminalId};
pub use topology::TopologyValidationError;
pub use validation::{
    validate_alphanumeric, validate_ascii_alphanumeric, validate_date_bound, validate_email,
    validate_max_length, validate_min_length, validate_money_range, validate_non_empty_bounded,
    validate_not_empty, validate_phone, validate_range, validate_regex, validate_sku,
    validate_string_length,
};
pub use webp::{MAX_IMAGE_DIMENSION, is_bounded_webp, is_webp_magic};

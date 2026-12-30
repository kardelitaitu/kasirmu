//! Remote-effect appliers: replay one queued remote item inside a transaction.
//!
//! Split out of `queue.rs` on 2026-09-28, then split by action family on
//! 2026-12-25 when this file alone broke the 1,000-production-line per-file
//! budget (1,272): the typed wire payloads live in `appliers_payloads`, the
//! stock arms in `appliers_stock`, the ingest gates in `appliers_validation`,
//! the refund arms in `appliers_refund`, the sale/payment arms in
//! `appliers_sale`, and envelope/effect-key derivation in
//! `appliers_envelope` — all sibling modules under `queue`, so every item
//! keeps its original `pub(super)` visibility (the `queue` module and its
//! children) and this file re-exports the exact surface the dispatcher in
//! the parent module has always imported. Behaviour-preserving move only.
//!
//! Every applier is called ONLY from `SyncQueue::apply_remote_in_tx` (and its
//! legacy `apply_remote` mirror) in the parent module, so there is no public
//! surface here beyond the two outcome types below.
//!
//! Invariant: each applier assumes it is already inside the caller transaction,
//! so it takes `&Transaction`/`&Connection` and must never commit.

use kasirmu_core::offline::OfflineQueueItem;

pub(super) use super::appliers_envelope::{envelope_deltas, remote_effect_key};
pub(super) use super::appliers_payloads::{
    FinalizeSalePayload, PaymentPayload, RefundPayload, SalePayload, SettingsUpdatePayload,
    StockAdjustmentPayload, StockMovementPayload, VoidSalePayload,
};
pub(super) use super::appliers_refund::{
    apply_refund_with_sale_in_tx, credit_refund_effect_without_sale, record_refund_effect,
    refund_already_applied, refund_effect_already_applied,
};
pub(super) use super::appliers_sale::{
    apply_finalize_sale_in_tx, apply_void_sale_in_tx, insert_payment_in_tx,
    payment_already_applied, refuse_conflicting_complete_sale_lines, refuse_conflicting_redelivery,
    refuse_divergent_location_profile, sale_completed_here_in_tx,
};
pub(super) use super::appliers_stock::{
    apply_sale_line_deduction_in_tx, apply_stock_adjustment_delta_in_tx,
    refuse_empty_stock_movement_identity, refuse_stock_movement_delta_overflow,
    stock_movement_already_applied,
};
pub(super) use super::appliers_validation::{
    refuse_empty_complete_sale_identity, refuse_empty_payment_identity,
    refuse_empty_refund_identity, refuse_empty_sale_id, refuse_empty_settings_key,
    refuse_far_future_created_at, refuse_implausible_created_at,
    refuse_implausible_refund_created_at, refuse_mismatched_complete_sale_currency,
    refuse_unparseable_payment_currency, remote_sync_admits, validated_settings_value,
};

/// Outcome of applying a remote item atomically (SYNC-10).
///
/// [`SyncQueue::apply_remote_atomic`](super::SyncQueue::apply_remote_atomic)
/// returns only `applied` for legacy callers; the reporting variant
/// [`SyncQueue::apply_remote_atomic_full`](super::SyncQueue::apply_remote_atomic_full)
/// additionally surfaces a settings change (changed key + originating
/// terminal) so the sync daemon can publish `SettingsUpdated` after the
/// transaction commits.
#[derive(Debug, Clone, Default)]
pub struct ApplyOutcome {
    /// Whether the mutation was applied (false on idempotent replay skip).
    pub applied: bool,
    /// `Some((key, terminal_id))` when this item applied a settings change.
    pub settings_change: Option<(String, String)>,
}

/// A resolved item after conflict resolution — may be accepted from either
/// the local or remote side, or a merged version.
#[derive(Debug, Clone)]
pub struct ResolvedItem {
    /// The original local item, if applicable.
    pub local: Option<OfflineQueueItem>,
    /// The original remote item, if applicable.
    pub remote: Option<OfflineQueueItem>,
    /// The winning item to persist.
    pub winner: OfflineQueueItem,
}

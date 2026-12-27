//! Wire payloads for the remote-effect appliers: the typed serde shapes each
//! pull arm parses, split out of `appliers.rs` (2026-12-25, per-file size
//! budget). Behaviour-preserving move only; every `#[serde(default)]` in the
//! applier family lives here, which is why the serde-default budget baseline
//! names this file. Fields stay `pub(super)` — visible to `queue` and its
//! children, nothing wider.

use serde::Deserialize;

use super::appliers_validation::refuse_empty_identity;

/// `sale_id` is read by two callers, both of which must name the effect
/// WITHOUT applying it: `remote_effect_key` (which keys the receipt) and the
/// `complete_sale` arm's secondary origin guard (C3, slice S4), which asks
/// whether this terminal already completed that sale. It is `Option` so a
/// payload minted before the field existed still deserializes and is applied
/// exactly as it was.
#[derive(Deserialize)]
pub(super) struct SalePayload {
    #[serde(default)]
    pub(super) sale_id: Option<String>,
    /// The sale's currency, carried by both producers (the settlement
    /// outbox and `SaleSyncEnqueuer`) but absent on payloads minted
    /// before the field existed — hence `Option`, like `sale_id`.
    /// This arm writes no money, but a PRESENT currency is still
    /// checked (see [`refuse_mismatched_complete_sale_currency`]):
    /// a payload denominated unlike the local sale row is the same
    /// not-comparable-money divergence the payment and refund arms
    /// refuse, and receipting it as applied would hide it.
    #[serde(default)]
    pub(super) currency: Option<String>,
    /// REQUIRED, deliberately without `#[serde(default)]` — same reasoning
    /// as `SaleLinePayload::qty` below. Both producers (the settlement
    /// outbox and `SaleSyncEnqueuer`) always send `line_items`; with a
    /// default, a payload that lost the key deserialized to an empty vec,
    /// deducted NOTHING, and was receipted as applied. An explicitly empty
    /// array is still a legitimate zero-line sale.
    pub(super) line_items: Vec<SaleLinePayload>,
}

#[derive(Deserialize)]
pub(super) struct SaleLinePayload {
    pub(super) sku: String,
    /// REQUIRED, deliberately without `#[serde(default)]`.
    ///
    /// With a default, a `complete_sale` payload whose line omits `qty`
    /// deserialized to `qty = 0`, and the arm then called
    /// `adjust_stock_in_tx(tx, sku, -0)` — which passes every check in that
    /// function (`new_qty == previous_qty`, still `>= 0`) and writes a
    /// `stock_movements` row with `delta = 0`. The line deducted NOTHING while
    /// the item was receipted as applied, so the missing deduction never
    /// retried: silent stock inflation on every replicated sale that lost the
    /// key. Verified against `products_stock_query.rs:458-466` (the
    /// non-negative check cannot see a zero delta) rather than inferred.
    ///
    /// Absent `qty` is a malformed payload, not a zero-quantity line, so it must
    /// fail deserialization and dead-letter for an operator — the same
    /// fail-closed direction `price_minor`'s `-1` sentinel takes in the live
    /// `product.created` arm. A genuinely zero-quantity line is not a thing the
    /// producer emits; if it ever becomes one, it needs its own explicit
    /// handling rather than a default that hides a lost key.
    pub(super) qty: i64,
}

#[derive(Deserialize)]
pub(super) struct StockAdjustmentPayload {
    pub(super) sku: String,
    pub(super) delta: i64,
    /// Optional per-location scope (ADR-19). ADR-19-aware senders and CRDT
    /// envelope sides name the location the delta belongs to; OLDER senders
    /// omit it (serde default), and the delta then keeps today's behaviour
    /// of landing at the canonical default location.
    #[serde(default)]
    pub(super) location_id: Option<String>,
}

/// Payload for the `stock.movement` sync action (ADR #6 cross-store routing).
/// Carries a full `StockMovement` row for insertion into the local ledger.
#[derive(Deserialize)]
pub(super) struct StockMovementPayload {
    pub(super) id: String,
    pub(super) item_id: String,
    pub(super) delta: i64,
    pub(super) reason: Option<String>,
    pub(super) source_terminal_id: Option<String>,
    pub(super) source_user_id: Option<String>,
    pub(super) store_id: String,
    pub(super) created_at: String,
}

/// Default originating terminal for remote settings items whose payload
/// omits `terminal_id` (older servers / relay terminals).
pub(super) fn default_sync_terminal() -> String {
    "sync".into()
}

/// Payload for the `settings.update` / `settings.change` sync action
/// (SYNC-10). Carries the key, the new value, and the terminal that made
/// the change so the local delta ledger records the originator and the
/// daemon can re-emit a `SettingsUpdated` event for UI reactivity.
#[derive(Deserialize)]
pub(super) struct SettingsUpdatePayload {
    pub(super) key: String,
    pub(super) value: String,
    #[serde(default = "default_sync_terminal")]
    pub(super) terminal_id: String,
}

/// completes on the terminal.
#[derive(Deserialize)]
pub(super) struct FinalizeSalePayload {
    pub(super) sale_id: String,
}

/// Payload for the `refund_sale` sync action (checklist C4, slice S1).
///
/// Carries the WHOLE refund the originator minted, including its primary key
/// `id`. That id is the refund's own durable row and is the ONLY thing this
/// lane probes for idempotency: `sync_applied_items` records delivery, not
/// effect, so a receipt that advanced is no proof the refund landed (and a
/// receipt that was lost is no proof it did not).
///
/// `deny_unknown_fields` is deliberately absent: a later origin build adds a
/// field and this applier must keep parsing the payload rather than
/// dead-lettering it.
#[derive(Deserialize)]
pub(super) struct RefundPayload {
    /// The refund's own primary key, minted on the originator.
    pub(super) id: String,
    /// FK to the original sale. The sales row is a REAL foreign key
    /// (`refunds.sale_id REFERENCES sales(id)`), so a refund can only be
    /// replicated where the sale already exists.
    pub(super) sale_id: String,
    /// Refund total in minor units. REQUIRED, deliberately without
    /// `#[serde(default)]`: `enqueue_refund_outbox_in_tx` always sends it,
    /// and a defaulted 0 passes the money cap trivially while the lines
    /// still credit stock — a refund row worth nothing that restocks the
    /// goods, receipted as applied. The fields below are required for the
    /// same reason: the producer sends every one of them, so absence is
    /// drift that must dead-letter visibly, not a plausible empty value.
    pub(super) total_minor: i64,
    /// Refund currency (ISO-4217).
    pub(super) currency: String,
    pub(super) reason: String,
    pub(super) note: String,
    /// Staff member who processed the refund on the originator.
    pub(super) processed_by: String,
    pub(super) created_at: String,
    pub(super) lines: Vec<RefundLinePayload>,
}

/// One line of a `refund_sale` payload.
#[derive(Deserialize)]
pub(super) struct RefundLinePayload {
    /// The refund line's own primary key, minted on the originator.
    pub(super) id: String,
    pub(super) sale_line_id: String,
    pub(super) sku: String,
    pub(super) qty: i64,
    pub(super) unit_minor: i64,
    pub(super) line_minor: i64,
    pub(super) currency: String,
    pub(super) created_at: String,
    /// The location the originator deducted these units from. Absent on older
    /// senders and on legacy sales; the credit then lands at the canonical
    /// default location.
    #[serde(default)]
    pub(super) location_id: Option<String>,
}

/// Payload for the `void_sale` sync action.
///
/// A void carries no refund rows — its whole effect is the sale's own status,
/// so idempotency is decided by a compare-and-set on that status rather than
/// by a row of its own.
#[derive(Deserialize)]
pub(super) struct VoidSalePayload {
    /// The sale to void. The originator's `reason`/`user_id` (when sent) are
    /// tolerated and ignored: a void's whole effect is the sale's status, and
    /// the local audit row for it is written by the path that owns the status.
    pub(super) sale_id: String,
}

/// Payload for the `payment.recorded` sync action.
///
/// The payment's own durable row is `payments.id`; a gateway tender also
/// carries an `idempotency_key` with a UNIQUE index behind it, which is the
/// stronger identity when it is present.
#[derive(Deserialize)]
pub(super) struct PaymentPayload {
    /// The payment's own primary key, minted on the originator.
    pub(super) id: String,
    /// FK to the sale. Also a real foreign key, so a payment can only be
    /// replicated where the sale already exists.
    pub(super) sale_id: String,
    /// REQUIRED fields, deliberately without `#[serde(default)]`:
    /// `enqueue_payment_recorded_outbox_in_tx` always sends all four, and a
    /// defaulted `amount_minor` of 0 passes the `>= 0` guard in
    /// `insert_payment_in_tx`, inserting a zero tender the shift close
    /// reads back as money received. The gateway/idempotency options below
    /// keep their defaults — a cash tender legitimately carries none.
    pub(super) method: String,
    pub(super) amount_minor: i64,
    pub(super) currency: String,
    pub(super) created_at: String,
    #[serde(default)]
    pub(super) gateway_reference: Option<String>,
    #[serde(default)]
    pub(super) gateway_status: Option<String>,
    #[serde(default)]
    pub(super) gateway_response: Option<String>,
    /// Unique when present — the idempotency probe prefers it.
    #[serde(default)]
    pub(super) idempotency_key: Option<String>,
}

/// Payload for the `location.created` / `location.updated` sync
/// actions (locations-quota slice 2). Carries the WHOLE
/// `LocationProfile` the originator holds, flat — the producer
/// (`enqueue_location_profile_in_tx` in kasirmu-core) serialises the
/// profile itself, with no tenant stamp and no invented `version`.
///
/// Every field is REQUIRED, deliberately without `#[serde(default)]`:
/// the producer always sends all nine, so a missing field is wire
/// drift that must dead-letter as permanent Validation, not a
/// plausible empty address/currency/timezone receipted as applied.
/// Unknown extra fields are tolerated (no `deny_unknown_fields`), so
/// a later origin build can add one without breaking this applier.
#[derive(Deserialize)]
pub(super) struct LocationPayload {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) address: String,
    pub(super) tax_id: String,
    pub(super) currency: String,
    pub(super) timezone: String,
    pub(super) is_primary: bool,
    pub(super) created_at: String,
    pub(super) updated_at: String,
}

impl LocationPayload {
    /// The profile this payload names. An empty (or whitespace-only)
    /// id names no location: upserting it would mint a row no delete
    /// or quota count could ever address. A whitespace-PADDED id is
    /// the same drift one step on: it lands verbatim as a distinct
    /// location no delete, quota count, or stock row naming the real
    /// id can match, while the real location never arrives and the
    /// delivery receipts as applied. Both refuse as permanent
    /// Validation before any write, through the shared identity gate
    /// the other pull arms use.
    pub(super) fn into_profile(
        self,
    ) -> Result<kasirmu_core::LocationProfile, kasirmu_core::error::CoreError> {
        refuse_empty_identity("id", &self.id)?;
        Ok(kasirmu_core::LocationProfile {
            id: self.id,
            name: self.name,
            address: self.address,
            tax_id: self.tax_id,
            currency: self.currency,
            timezone: self.timezone,
            is_primary: self.is_primary,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Payload for the `location.deleted` sync action: the id alone,
/// exactly what the producer enqueues. A full-profile payload from
/// a later build still parses (extra fields ignored); a missing or
/// empty id is malformed, not "already satisfied" — an absent ROW
/// is the benign case, a payload naming nothing is drift.
#[derive(Deserialize)]
pub(super) struct LocationDeletedPayload {
    pub(super) id: String,
}

impl LocationDeletedPayload {
    pub(super) fn into_id(self) -> Result<String, kasirmu_core::error::CoreError> {
        // Padded refuses too, not just empty: a padded id matches
        // zero rows, and the arm reads that as "already satisfied",
        // receipting a deletion that never happened while the real
        // row (and its quota count) stays.
        refuse_empty_identity("id", &self.id)?;
        Ok(self.id)
    }
}

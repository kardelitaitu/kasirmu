//! Remote-effect appliers: replay one queued remote item inside a transaction.
//!
//! Split out of `queue.rs` on 2026-09-28. These are the free `*_in_tx` functions
//! that each interpret ONE action of a remote payload and write its effect - the
//! product/stock delta arms, the receipt-exists and already-applied idempotency
//! probes, the refund/void/payment appliers, and the loyalty/customer-spend
//! reversals.
//!
//! Every one is called ONLY from `SyncQueue::apply_remote_in_tx` (and its legacy
//! `apply_remote` mirror) in the parent module, so there is no public surface
//! here; `remote_sync_admits` is the one function the parent still calls
//! directly (`settings_change_of`), hence `pub(super)`.
//!
//! Invariant: each applier assumes it is already inside the caller transaction,
//! so it takes `&Transaction`/`&Connection` and must never commit.

use kasirmu_core::AuditEntry;
use kasirmu_core::db::Store;
use kasirmu_core::error::CoreError;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;
// `IngestPolicyKind` is the TRAIT that provides `admits()`; importing only the
// `IngestPolicy` enum gives `E0599: no method named 'adm'`.
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::Value;

/// The ONE remote-ingest gate for the sync lane.
///
/// Delegates to the sealed [`IngestPolicy::RemoteSync`] policy owned by
/// platform-core (re-exported through `kasirmu_core::settings`), which refuses every
/// credential in `SECRET_KEY_DENY_LIST`, every device-bound identity in
/// `NON_EXPORTABLE_DEVICE_KEYS` (`machine_id`, `sync_terminal_id`) and every
/// lifecycle-manager prefix (`local_api.*`, `lan_server.*`). This lane owns no
/// key list of its own.
///
/// Both dispatchers now WRITE through the funnel accessor
/// `Settings::set_with_policy(..., IngestPolicy::RemoteSync)`, which decides and
/// warns in one place (delegated to platform-core through the `kasirmu_core::Settings`
/// facade, so this crate needs no `platform-core` dependency edge). This
/// boundary remains for the one place that must ask the question WITHOUT
/// writing: [`crate::queue::settings_change_of`], which must not report a refused key as a
/// change. It is the same predicate the accessor applies, so the two cannot
/// disagree.
///
/// A refusal is warn-and-continue, never an error: the precedent is the
/// unsupported-action arm at the foot of `apply_remote` and the non-fatal delta
/// write in both settings arms. Aborting a pull over one disallowed key would
/// let the server deny service to the whole tenant.
pub(super) fn remote_sync_admits(key: &str) -> bool {
    IngestPolicy::RemoteSync.admits(key)
}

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
/// Apply one stock.adjusted delta inside the caller's transaction.
///
/// A delta that names a location_id routes through the canonical
/// per-location writer adjust_stock_at_location_with_reason, which upserts
/// stock_summary at the composite (item_id, location_id) key and recomputes
/// the legacy inventory aggregate as the SUM over per-location rows - never
/// an aggregate stamp (ADR-19 s3.1, the writer the store-level contract
/// test proves correct).
///
/// A delta WITHOUT a location keeps the pre-ADR-19 target (the canonical
/// default location) and picks the writer by install shape:
///
/// - no stock_summary rows for the product (legacy single-location
///   install): adjust_stock_in_tx - its aggregate stamp is consistent
///   there because the default row is the only row;
/// - rows exist (multi-location install): the canonical writer AT the
///   canonical default location - the legacy stamp would overwrite the
///   default row with the cross-location aggregate and re-create the
///   reader-vs-SUM disagreement this dispatch exists to prevent.
#[allow(deprecated)]
pub(super) fn apply_stock_adjustment_delta_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sub: &StockAdjustmentPayload,
) -> Result<(), CoreError> {
    refuse_empty_identity("sku", &sub.sku)?;
    if let Some(location_id) = &sub.location_id {
        refuse_empty_identity("location_id", location_id)?;
    }
    apply_stock_delta_in_tx(tx, &sub.sku, sub.delta, sub.location_id.as_deref(), None)
}

/// Deduct the stock for one line of a replicated complete_sale.
///
/// A sale payload carries a sku and a quantity per line and NO location: the
/// producer builds it from SaleCompletedLine (foundation/src/events.rs), which
/// has no location field, so the peer cannot know which of ITS locations the
/// origin deducted from - and the origin location ids need not exist here at
/// all. The deduction therefore follows the same rule as a location-less
/// stock.adjusted delta (see apply_stock_delta_in_tx): on an install that keeps
/// per-location rows it lands at the canonical default location, written
/// through the canonical per-location writer, so the legacy inventory aggregate
/// is recomputed as SUM(stock_summary) instead of being stamped over the default
/// row.
///
/// The sign is validated here rather than left to the arithmetic. The caller
/// negates the quantity, so a payload line of qty -5 would call the writer with
/// +5 and CREDIT five units while the item is receipted as applied. No producer
/// emits that (the field is a required, checked-out quantity), which is why
/// refusing it is the fail-closed direction: a malformed payload dead-letters
/// for an operator instead of inventing stock.
pub(super) fn apply_sale_line_deduction_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
    qty: i64,
) -> Result<(), CoreError> {
    refuse_empty_identity("sku", sku)?;
    if qty <= 0 {
        return Err(CoreError::Validation {
            field: "qty",
            message: format!(
                "a replicated sale line must carry a positive quantity, got {qty} for sku '{sku}'"
            ),
        });
    }
    apply_stock_delta_in_tx(tx, sku, -qty, None, Some("remote-sync"))
}

/// Apply one stock delta inside the caller transaction, choosing the writer by
/// the install shape (ADR-19 §3.1). Shared by the stock.adjusted delta arm and
/// complete_sale line deduction so the two cannot drift apart.
///
/// `reason` labels the ledger row inserted by the canonical per-location writer.
/// The legacy writer hardcodes remote-sync, so it is ignored on that path.
#[allow(deprecated)]
fn apply_stock_delta_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
    delta: i64,
    location_id: Option<&str>,
    reason: Option<&str>,
) -> Result<(), CoreError> {
    let has_location_rows = product_has_location_rows(tx, sku)?;
    let canonical_at = |location: &str| -> Result<(), CoreError> {
        Store::new(tx).adjust_stock_at_location_with_reason(
            tx,
            sku,
            delta,
            &kasirmu_core::inventory::LocationId::from(location),
            reason,
            None,
            None,
            None,
        )?;
        Ok(())
    };
    let result = match location_id {
        Some(location) => canonical_at(location),
        None if has_location_rows => {
            canonical_at(kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID)
        }
        None => Store::new(tx)
            .adjust_stock_in_tx(tx, sku, delta)
            .map(|_| ()),
    };
    // Out-of-order delivery: a delta whose `product.created` has not
    // landed yet is a causal-ordering fact, not poison bytes — the
    // identical item succeeds once the create arrives. `NotFound` is
    // permanent, so it quarantined on the FIRST attempt and the delta
    // was silently lost even when the create landed one item later
    // (measured 2026-12-25). Defer instead: a transient error keeps
    // the three-attempt budget, and a product that never arrives
    // still dead-letters visibly after it.
    match result {
        Err(CoreError::NotFound {
            entity: "product",
            id,
        }) => Err(CoreError::Internal(format!(
            "stock delta for product '{id}' arrived before its product.created; deferring"
        ))),
        other => other,
    }
}

/// Whether the product behind sku already has any per-location
/// stock_summary row (i.e. the install tracks per-location stock for it).
///
/// Delegates to `Store::product_has_location_rows` in kasirmu-core — the ONE
/// item_id-scoped existence predicate, shared with the Layer-1 pre-check, the
/// batch Phase-1 pre-read and the legacy bridge gate. This lane keeps only the
/// sku-to-id resolution, because the sync payload carries a sku and the
/// predicate takes an id; the SQL itself exists in exactly one place now.
/// An unknown sku resolves to `false`, which is what the in-line EXISTS over a
/// subselect returned before, so a delta for a product that does not exist
/// here still takes the same path.
pub(super) fn product_has_location_rows(
    tx: &rusqlite::Transaction<'_>,
    sku: &str,
) -> Result<bool, CoreError> {
    let product_id = Store::new(tx).product_id_by_sku(sku)?;
    match product_id {
        Some(id) => Store::product_has_location_rows(tx, &id),
        None => Ok(false),
    }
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

/// Refuse a stock movement whose identity fields are empty.
///
/// The producer always mints `id`/`item_id`/`store_id`, so an empty one
/// is payload drift. An empty `id` is worse than malformed:
/// `remote_effect_key` keys the receipt on it, so every empty-id
/// movement shares the effect key `stock_movement:` and the SECOND
/// distinct movement is suppressed as an already-applied redelivery —
/// its delta silently lost (measured 2026-12-25: the first empty-id
/// movement applied `Ok(true)`). Permanent Validation, before any
/// ledger row or receipt is written.
pub(super) fn refuse_empty_stock_movement_identity(
    payload: &StockMovementPayload,
) -> Result<(), CoreError> {
    for (field, value) in [
        ("id", payload.id.as_str()),
        ("item_id", payload.item_id.as_str()),
        ("store_id", payload.store_id.as_str()),
    ] {
        if value.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "payload",
                message: format!(
                    "invalid pull payload: stock.movement requires a non-empty {field}"
                ),
            });
        }
    }
    Ok(())
}

/// Refuse a stock movement whose delta cannot be represented in the
/// ledger it lands in.
///
/// The insert itself is unchecked (`insert_stock_movement_in_tx` writes
/// the delta verbatim, and the schema has no CHECK on it), so an extreme
/// delta used to land as a poison row the daemon's rebuild then wedged
/// on: `SUM(delta)` overflows SQLite's i64 for a sufficiently positive
/// ledger, and the rebuild heal step's `inventory.qty - SUM(delta)`
/// overflows for a sufficiently negative one (`i64::MIN` always) —
/// every later tick re-ran the same failing rebuild (measured
/// 2026-12-25: `i64::MAX`, `i64::MIN` and `-i64::MAX` all applied).
/// The originator mints a movement only through checked
/// `current_qty + delta`, so no legitimate delta makes a resulting
/// quantity unrepresentable. Ingest therefore refuses, as a permanent
/// Validation before any row lands, when the delta would push any of
/// these out of i64 range: the item's total ledger sum, the
/// canonical-location sum the rebuild groups by (the payload carries no
/// location, so the row lands there), the effective quantity (the
/// greater of the ledger sum and the legacy `inventory.qty` the heal
/// step would backfill from), or the heal subtraction itself. Sums are
/// accumulated in i128 from the rows so a pre-existing poison ledger
/// refuses here instead of overflowing a SQL SUM. A movement id that
/// is already in the ledger is exempt: re-inserting it is a no-op on
/// the legacy arm (and the atomic arm's UNIQUE refusal is unchanged),
/// so a replay must not be re-judged against a sum that already
/// includes itself. Envelope rows are checked one by one against the
/// ledger the earlier rows just wrote, so cumulative overflow inside
/// one envelope refuses and rolls the whole item back.
pub(super) fn refuse_stock_movement_delta_overflow(
    conn: &rusqlite::Connection,
    payload: &StockMovementPayload,
) -> Result<(), CoreError> {
    let already_present: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM stock_movements WHERE id = ?1)",
        rusqlite::params![payload.id],
        |row| row.get(0),
    )?;
    if already_present {
        return Ok(());
    }
    let mut stmt =
        conn.prepare("SELECT delta, location_id FROM stock_movements WHERE item_id = ?1")?;
    let rows = stmt
        .query_map(rusqlite::params![payload.item_id], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    let ledger_total: i128 = rows.iter().map(|(delta, _)| i128::from(*delta)).sum();
    let canonical_total: i128 = rows
        .iter()
        .filter(|(_, location)| {
            location == kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID
        })
        .map(|(delta, _)| i128::from(*delta))
        .sum();
    let inventory_qty: i128 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = ?1",
            rusqlite::params![payload.item_id],
            |row| row.get::<_, i64>(0),
        )
        .optional()?
        .map_or(0, i128::from);
    let delta = i128::from(payload.delta);
    let resulting_total = ledger_total + delta;
    let representable = [
        resulting_total,
        canonical_total + delta,
        ledger_total.max(inventory_qty) + delta,
        inventory_qty - resulting_total,
    ]
    .iter()
    .all(|value| (i128::from(i64::MIN)..=i128::from(i64::MAX)).contains(value));
    if !representable {
        return Err(CoreError::Validation {
            field: "delta",
            message: format!(
                "stock.movement delta {} for item {} would overflow the 64-bit stock quantity",
                payload.delta, payload.item_id
            ),
        });
    }
    Ok(())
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

/// Payload for the `finalize_sale` sync action — the cloud webhook path
/// enqueues `{"sale_id": …}` after payment capture so the pending sale
/// An empty/whitespace sale_id names no sale: both sale arms would match
/// zero rows and read that as "already satisfied", receipting a malformed
/// payload as applied. Refuse permanently instead (same class as the
/// empty-SKU product.deleted fix).
pub(super) fn refuse_empty_sale_id(sale_id: &str) -> Result<(), CoreError> {
    refuse_empty_identity("sale_id", sale_id)
}

/// An empty/whitespace identity field names nothing: refund/payment arms
/// read the resulting zero-row probe as "absent sale / already applied"
/// and receipt a malformed payload as applied (the refund arm even
/// credits stock). Refuse permanently, naming the field.
pub(super) fn refuse_empty_identity(field: &'static str, value: &str) -> Result<(), CoreError> {
    if value.trim().is_empty() {
        return Err(CoreError::Validation {
            field,
            message: format!("{field} must not be empty"),
        });
    }
    Ok(())
}

/// Identity gate for `refund_sale`: its own id and the sale it names.
pub(super) fn refuse_empty_refund_identity(payload: &RefundPayload) -> Result<(), CoreError> {
    refuse_empty_identity("id", &payload.id)?;
    refuse_empty_sale_id(&payload.sale_id)
}

/// Identity gate for `payment.recorded`: its own id, the sale it names,
/// and the idempotency key when present (an empty key would probe and
/// dedupe against every other empty-key tender).
pub(super) fn refuse_empty_payment_identity(payload: &PaymentPayload) -> Result<(), CoreError> {
    refuse_empty_identity("id", &payload.id)?;
    refuse_empty_sale_id(&payload.sale_id)?;
    if let Some(key) = &payload.idempotency_key {
        refuse_empty_identity("idempotency_key", key)?;
    }
    Ok(())
}

/// Refuse a `created_at` no legitimate producer emits.
///
/// Producer evidence (2026-12-25): originators mint RFC3339 —
/// `Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)` in core,
/// SQLite `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` column defaults, JS
/// `Date.toISOString()` — and the payload carries that string verbatim
/// into ledger/payment/refund rows ordered by `(created_at, id)`.
/// Garbage inserted verbatim is an unorderable row receipted as applied.
/// Conservative by design, because refusing a real producer format
/// would quarantine real sync: RFC3339 with any offset/fractional
/// precision parses, and the legacy SQLite space-separated naive form
/// (`YYYY-MM-DD HH:MM:SS[.fff]`) is accepted; anything else is drift
/// and refuses permanently, naming the field.
pub(super) fn refuse_unparseable_created_at(created_at: &str) -> Result<(), CoreError> {
    let trimmed = created_at.trim();
    let rfc3339 = chrono::DateTime::parse_from_rfc3339(trimmed).is_ok();
    let sqlite_naive = ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"]
        .iter()
        .any(|fmt| chrono::NaiveDateTime::parse_from_str(trimmed, fmt).is_ok());
    if rfc3339 || sqlite_naive {
        return Ok(());
    }
    Err(CoreError::Validation {
        field: "created_at",
        message: format!("created_at is not a producer timestamp: {created_at:?}"),
    })
}

/// Timestamp gate for `refund_sale`: header and every line, checked
/// before any stock credit moves.
pub(super) fn refuse_unparseable_refund_created_at(
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    refuse_unparseable_created_at(&payload.created_at)?;
    for line in &payload.lines {
        refuse_unparseable_created_at(&line.created_at)?;
    }
    Ok(())
}

/// Identity gate for `settings.update`/`settings.change`: an empty key
/// writes a settings row naming nothing and reports a change for it.
pub(super) fn refuse_empty_settings_key(payload: &SettingsUpdatePayload) -> Result<(), CoreError> {
    refuse_empty_identity("key", &payload.key)
}

/// Value gate for an ADMITTED `settings.update`/`settings.change`,
/// returning the value to store (canonicalised where the typed reader
/// re-parses it). Callers run this only when the ingest policy admits
/// the key, so a refused hazard/credential key keeps its established
/// warn-and-consume semantics instead of quarantining.
///
/// The rule itself lives in platform-core
/// (`Settings::validated_value`, asked here through the `kasirmu_core`
/// facade — this crate has no platform-core edge) and is the SAME
/// gate the local tracked funnel enforces, so the writing door and
/// the receiving door cannot drift: since 2026-12-25 a generic local
/// batch can no longer write garbage typed values that peers would
/// refuse while local readers saw them. Producer evidence and the
/// open-namespace / no-size-cap reasoning live with the rule.
pub(super) fn validated_settings_value(
    payload: &SettingsUpdatePayload,
) -> Result<String, CoreError> {
    Settings::validated_value(&payload.key, &payload.value, &payload.terminal_id)
}

/// Identity gate for `complete_sale`: a present-but-empty sale_id keys
/// the receipt on `sale::deduct` (every such sale dedupes against the
/// others) and an empty line sku deducts against no product. Absent
/// sale_id stays legitimate (pre-field payloads). All lines checked
/// before any deduction moves.
pub(super) fn refuse_empty_complete_sale_identity(payload: &SalePayload) -> Result<(), CoreError> {
    if let Some(sale_id) = &payload.sale_id {
        refuse_empty_sale_id(sale_id)?;
    }
    for line in &payload.line_items {
        refuse_empty_identity("sku", &line.sku)?;
    }
    Ok(())
}

/// Parse a pull payload's currency into the typed [`foundation::Currency`],
/// whose `FromStr` accepts any three ASCII letters and normalizes to
/// uppercase — the same acceptance every producer door applies
/// (`args.currency.parse()` in the bridge, typed `Money` everywhere
/// else), so no legitimate payload is refused for its spelling, and
/// no non-ISO-list code a producer minted (`XXX` and friends, which
/// foundation deliberately admits) is quarantined here either.
/// Trimming mirrors the payment arm's existing leniency: a local row
/// spelled with padding must not dead-letter money denominated in
/// the same currency. The PARSED value is what callers store, so
/// the canonical code — never the payload bytes — reaches rows that
/// exact-match SQL reads back.
fn parse_pull_currency(field: &'static str, raw: &str) -> Result<foundation::Currency, CoreError> {
    raw.trim()
        .parse::<foundation::Currency>()
        .map_err(|_| CoreError::Validation {
            field,
            message: format!("{field} {raw:?} is not an ISO-4217 code"),
        })
}

/// Currency gate for `complete_sale`: a present currency must parse
/// and, where the sale row exists here, be the sale's own currency
/// (spelling variants accepted). Absent currency or absent sale
/// applies exactly as before — the deduction is units, and only a
/// proven divergence refuses.
pub(super) fn refuse_mismatched_complete_sale_currency(
    conn: &rusqlite::Connection,
    payload: &SalePayload,
) -> Result<(), CoreError> {
    let Some(raw) = &payload.currency else {
        return Ok(());
    };
    let parsed = parse_pull_currency("currency", raw)?;
    let Some(sale_id) = &payload.sale_id else {
        return Ok(());
    };
    let sale_currency: Option<String> = conn
        .query_row(
            "SELECT currency FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(sale_currency) = sale_currency
        && sale_currency.trim().parse::<foundation::Currency>().ok() != Some(parsed)
    {
        return Err(CoreError::CurrencyMismatch(sale_currency, raw.clone()));
    }
    Ok(())
}

/// Currency gate for `payment.recorded`, run by both dispatchers
/// BEFORE the sale-present branch: a tender whose sale is absent
/// here is consumed without a row, but a garbage currency is not a
/// topology fact — it is a payload no producer mints (the outbox
/// carries the sale's typed `Currency` bytes), and receipting it as
/// applied is the silent acceptance the garbage-`created_at` gate
/// already refuses for this arm.
pub(super) fn refuse_unparseable_payment_currency(
    payload: &PaymentPayload,
) -> Result<(), CoreError> {
    parse_pull_currency("currency", &payload.currency)?;
    Ok(())
}

/// Validate a refund's header AND line currencies, returning the
/// header's canonical code for storage.
///
/// The header alone was checked against the sale; a line's currency
/// was never read, so a USD refund whose line claimed EUR inserted
/// that line verbatim and measured its `line_minor` against the USD
/// per-line ceiling as if the units were comparable. The producer
/// cannot mint the divergence: the bridge folds every line's parsed
/// currency into the sale-currency total (`checked_add` refuses a
/// mismatch) and the outbox carries those same bytes for header and
/// lines. Runs on BOTH apply paths — absent-sale there is no row to
/// constrain, only stock to credit, and a corrupt payload must not
/// credit it.
fn validated_refund_currency(payload: &RefundPayload) -> Result<foundation::Currency, CoreError> {
    let header = parse_pull_currency("currency", &payload.currency)?;
    for line in &payload.lines {
        parse_pull_currency("refund_line.currency", &line.currency)?;
    }
    Ok(header)
}

/// The line-vs-header half of [`validated_refund_currency`], split
/// out so the sale-present path can report a foreign HEADER against
/// the sale first (the established `CurrencyMismatch(sale, got)`
/// direction) and only then a line denominated unlike its header.
fn refuse_refund_line_currency_mismatch(
    payload: &RefundPayload,
    header: foundation::Currency,
) -> Result<(), CoreError> {
    for line in &payload.lines {
        if parse_pull_currency("refund_line.currency", &line.currency)? != header {
            return Err(CoreError::CurrencyMismatch(
                header.to_string(),
                line.currency.clone(),
            ));
        }
    }
    Ok(())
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

/// Currency spelling variants (` usd ` vs stored canonical `USD`) are
/// the same money; compare normalised, as the payment/refund arms
/// already accept both spellings at ingest.
fn normalised_currency(currency: &str) -> String {
    currency.trim().to_ascii_uppercase()
}

/// Whether this database already contains the refund the payload describes,
/// decided by the refund's OWN durable row (checklist C4).
///
/// A refund's downstream effects — stock credits, the loyalty reversal, the
/// customer spend reversal, the audit row — are all functions of
/// `refunds.id` and share its transaction, so this ONE probe suppresses them
/// together. `sync_applied_items` is deliberately NOT consulted: it records
/// that an item was delivered, not that its effect landed.
///
/// Existence is not identity: the originator mints a refund id once, so
/// a row under that id carrying a different sale, total or currency is
/// divergence, not a replay. That returns Conflict (permanent) instead
/// of silently keeping the first refund; only a content-identical row
/// is a benign already-applied.
pub(super) fn refund_already_applied(
    conn: &rusqlite::Connection,
    payload: &RefundPayload,
) -> Result<bool, CoreError> {
    let row: Option<(String, i64, String)> = conn
        .query_row(
            "SELECT sale_id, total_minor, currency FROM refunds WHERE id = ?1",
            rusqlite::params![payload.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    match row {
        None => Ok(false),
        Some((sale_id, total_minor, currency))
            if sale_id == payload.sale_id
                && total_minor == payload.total_minor
                && normalised_currency(&currency) == normalised_currency(&payload.currency) =>
        {
            Ok(true)
        }
        Some(_) => Err(CoreError::Conflict {
            entity: "refund",
            field: "total_minor",
        }),
    }
}

/// Whether this database already contains the payment the payload describes,
/// decided by the payment's OWN durable row (checklist C4).
///
/// The idempotency key is the stronger identity when the originator sent one —
/// `idx_payments_idempotency_key` is UNIQUE, so a re-sent tender is the same
/// tender whatever id it arrives under. A payment with no key (legacy cash
/// rows) falls back to its primary key.
///
/// As with refunds, existence is not identity: the same id or key
/// carrying a different sale, amount, currency or method — or a
/// different idempotency key under the same id — is divergence and
/// returns Conflict instead of silently keeping the first tender.
pub(super) fn payment_already_applied(
    conn: &rusqlite::Connection,
    payload: &PaymentPayload,
) -> Result<bool, CoreError> {
    type PaymentRow = (String, String, i64, String, Option<String>);
    let select = "SELECT sale_id, method, amount_minor, currency, idempotency_key \
                  FROM payments WHERE ";
    let by_key: Option<PaymentRow> = match payload.idempotency_key.as_deref() {
        Some(key) => conn
            .query_row(
                &format!("{select}idempotency_key = ?1"),
                rusqlite::params![key],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?,
        None => None,
    };
    let row = match by_key {
        Some(row) => Some(row),
        None => conn
            .query_row(
                &format!("{select}id = ?1"),
                rusqlite::params![payload.id],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                    ))
                },
            )
            .optional()?,
    };
    match row {
        None => Ok(false),
        Some((sale_id, method, amount_minor, currency, idempotency_key))
            if sale_id == payload.sale_id
                && amount_minor == payload.amount_minor
                && normalised_currency(&currency) == normalised_currency(&payload.currency)
                && method.trim().eq_ignore_ascii_case(payload.method.trim())
                && match (&idempotency_key, &payload.idempotency_key) {
                    (Some(stored), Some(sent)) => stored == sent,
                    _ => true,
                } =>
        {
            Ok(true)
        }
        Some(_) => Err(CoreError::Conflict {
            entity: "payment",
            field: "amount_minor",
        }),
    }
}

/// Whether the ledger already contains the stock movement the payload
/// describes, decided by its OWN row — with the same
/// existence-is-not-identity rule as refund/payment: the same movement
/// id carrying a different item, delta or store is divergence and
/// returns Conflict instead of the insert's silent keep-first
/// (`ON CONFLICT DO NOTHING` legacy, transient UNIQUE atomic).
pub(super) fn stock_movement_already_applied(
    conn: &rusqlite::Connection,
    payload: &StockMovementPayload,
) -> Result<bool, CoreError> {
    let row: Option<(String, i64, String)> = conn
        .query_row(
            "SELECT item_id, delta, store_id FROM stock_movements WHERE id = ?1",
            rusqlite::params![payload.id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    match row {
        None => Ok(false),
        Some((item_id, delta, store_id))
            if item_id == payload.item_id
                && delta == payload.delta
                && store_id == payload.store_id =>
        {
            Ok(true)
        }
        Some(_) => Err(CoreError::Conflict {
            entity: "stock_movement",
            field: "delta",
        }),
    }
}

/// Refuse a `complete_sale` whose lines diverge from the sale lines
/// this terminal already holds.
///
/// The producer mints `line_items` from the sale's own lines
/// (`enqueue_sale_outbox_in_tx` maps `sale.lines`), so where local
/// `sale_lines` exist, a payload aggregating to a different
/// sku -> qty map is divergence, not a replay — the effect key alone
/// suppressed it silently. Aggregation, not row equality: a payload
/// may split one sku across lines the stored sale carries as one.
///
/// No local lines (absent sale, header-only row) means nothing to
/// compare: the payload applies as today, and a differing redelivery
/// stays receipt-suppressed — the payload-hash hazard, pinned in
/// tests. An absent/empty sale_id is left to the arm's identity gate.
pub(super) fn refuse_conflicting_complete_sale_lines(
    conn: &rusqlite::Connection,
    payload: &SalePayload,
) -> Result<(), CoreError> {
    let Some(sale_id) = payload
        .sale_id
        .as_deref()
        .filter(|id| !id.trim().is_empty())
    else {
        return Ok(());
    };
    let mut stmt = conn.prepare("SELECT sku, qty FROM sale_lines WHERE sale_id = ?1")?;
    let stored_rows = stmt
        .query_map(rusqlite::params![sale_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    if stored_rows.is_empty() {
        return Ok(());
    }
    let mut stored: std::collections::BTreeMap<&str, i128> = std::collections::BTreeMap::new();
    for (sku, qty) in &stored_rows {
        *stored.entry(sku.as_str()).or_default() += i128::from(*qty);
    }
    let mut sent: std::collections::BTreeMap<&str, i128> = std::collections::BTreeMap::new();
    for line in &payload.line_items {
        *sent.entry(line.sku.as_str()).or_default() += i128::from(line.qty);
    }
    if stored == sent {
        Ok(())
    } else {
        Err(CoreError::Conflict {
            entity: "sale",
            field: "line_items",
        })
    }
}

/// Refuse a redelivery whose content diverges from the domain row its
/// identity already landed, BEFORE the effect-receipt skip can
/// suppress it silently (conflict-matrix same-identity cells).
///
/// The receipt proves an effect landed; it says nothing about whether
/// THIS delivery describes the same effect. For arms with a durable
/// domain row (stock.movement, refund_sale, payment.recorded) the row
/// is compared here, so a same-identity-different-content redelivery
/// Conflicts even though its receipt exists. Arms whose row may be
/// absent (absent-sale refund/payment) have nothing to compare — that
/// hazard stays pinned for the payload-hash follow-up.
///
/// finalize/void have no content to compare, only status: when a
/// receipt already exists (consumed while the sale was absent) and
/// the sale has since landed in a status the effect does not
/// describe, the redelivery Conflicts instead of being suppressed.
/// If it landed in the status the effect applies FROM (pending for
/// finalize, active for void), the effect is still owed — status is
/// self-describing, unlike absent-sale money — so this returns
/// `true` and the caller applies the arm despite the receipt.
/// Without a receipt the arms themselves decide, so an active sale
/// still voids and a pending sale still finalizes.
///
/// A payload that does not parse, or names no identity, is left to
/// the arm, which is the authority on malformed payloads.
pub(super) fn refuse_conflicting_redelivery(
    conn: &rusqlite::Connection,
    item: &OfflineQueueItem,
    already_receipted: bool,
) -> Result<bool, CoreError> {
    match item.action.as_str() {
        "stock.movement" => {
            let Ok(payload) = serde_json::from_str::<Value>(&item.payload) else {
                return Ok(false);
            };
            let Ok(deltas) = envelope_deltas(&payload) else {
                return Ok(false);
            };
            for delta in &deltas {
                if let Ok(movement) = serde_json::from_value::<StockMovementPayload>(delta.clone())
                    && !movement.id.trim().is_empty()
                {
                    stock_movement_already_applied(conn, &movement)?;
                }
            }
            Ok(false)
        }
        "refund_sale" => {
            if let Ok(payload) = serde_json::from_str::<RefundPayload>(&item.payload)
                && !payload.id.trim().is_empty()
            {
                refund_already_applied(conn, &payload)?;
            }
            Ok(false)
        }
        "payment.recorded" => {
            if let Ok(payload) = serde_json::from_str::<PaymentPayload>(&item.payload)
                && !payload.id.trim().is_empty()
            {
                payment_already_applied(conn, &payload)?;
            }
            Ok(false)
        }
        "complete_sale" => {
            if let Ok(payload) = serde_json::from_str::<SalePayload>(&item.payload) {
                refuse_conflicting_complete_sale_lines(conn, &payload)?;
            }
            Ok(false)
        }
        "finalize_sale" | "void_sale" if already_receipted => {
            let sale_id = if item.action == "finalize_sale" {
                serde_json::from_str::<FinalizeSalePayload>(&item.payload)
                    .map(|payload| payload.sale_id)
            } else {
                serde_json::from_str::<VoidSalePayload>(&item.payload)
                    .map(|payload| payload.sale_id)
            };
            let Ok(sale_id) = sale_id else {
                return Ok(false);
            };
            if sale_id.trim().is_empty() {
                return Ok(false);
            }
            let status: Option<String> = conn
                .query_row(
                    "SELECT status FROM sales WHERE id = ?1",
                    rusqlite::params![sale_id],
                    |row| row.get(0),
                )
                .optional()?;
            let (settled, applicable) = if item.action == "finalize_sale" {
                ("completed", "pending")
            } else {
                ("voided", "active")
            };
            match status.as_deref() {
                None => Ok(false),
                Some(status) if status == settled => Ok(false),
                Some(status) if status == applicable => Ok(true),
                Some(_) => Err(CoreError::Conflict {
                    entity: "sale",
                    field: "status",
                }),
            }
        }
        _ => Ok(false),
    }
}

/// Whether the `complete_sale` this payload names was already completed BY
/// THIS TERMINAL (C3, slice S4) — the arm's SECONDARY origin guard.
///
/// The primary gate reads `offline_queue.origin_terminal_id`, which is NULL on
/// every row written before the schema slice and on any producer that does not
/// stamp it, so those rows are invisible to it. `sales.terminal_id` is written
/// by the settlement itself (`mint_receipt_code` → the INSERT in
/// sales_checkout.rs / sales_lifecycle.rs) and is therefore available for
/// exactly the rows the origin column cannot name.
///
/// Conservative by construction, like the primary gate: an absent `sale_id`, a
/// NULL `sales.terminal_id`, an unknown sale and an unpaired install all
/// answer `false`, so the deduction is applied exactly as it is today. Only a
/// sale row that exists HERE and names THIS terminal proves the deduction
/// already happened on this inventory.
///
/// The `complete_sale` arm never creates a `sales` row, so there is no way
/// for this probe to suppress a deduction this terminal has not made.
pub(super) fn sale_completed_here_in_tx(
    tx: &rusqlite::Transaction<'_>,
    sale_id: &str,
) -> Result<bool, CoreError> {
    let Some(this_terminal) = Settings::get_sync_terminal_id(tx)? else {
        return Ok(false);
    };
    let row: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT terminal_id, tenant_id FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((Some(sale_terminal), tenant)) = row else {
        return Ok(false);
    };
    if sale_terminal == this_terminal {
        return Ok(true);
    }
    // Two homes for the same terminal: the pairing id this install syncs
    // under (a `terminals.id`) and the identity a session stamped onto the sale
    // (the device id a login carried). `resolve_terminal_row_id` is the tree's
    // one translation between them, so it is the one used here; an identity
    // that resolves to no row is NOT proof and the deduction is applied.
    let store = Store::new(tx);
    let tenant = tenant.unwrap_or_else(|| "default".into());
    let here = store.resolve_terminal_row_id(&tenant, &this_terminal)?;
    let there = store.resolve_terminal_row_id(&tenant, &sale_terminal)?;
    Ok(matches!((here, there), (Some(a), Some(b)) if a == b))
}

/// The EFFECT a remote item will have, derived from its action and payload (C3).
///
/// `sync_applied_items` records DELIVERY: `item_id` proves this item arrived
/// once, and nothing about the mutation it caused. A redelivery of the same
/// mutation under a DIFFERENT item id is therefore invisible to an item-keyed
/// receipt, and the mutation is applied a second time — a second stock
/// deduction. The effect key is the identity of the mutation itself, and it is
/// this function — not the arms — that names it, because the receipt is
/// pre-checked BEFORE the item is applied, so the key must be derivable
/// without applying it.
///
/// One key per arm, and the identity is always the one the originator minted:
///
/// - `complete_sale`   → `sale:<sale_id>:deduct`
/// - `finalize_sale`   → `sale:<sale_id>:finalize`
/// - `void_sale`       → `sale:<sale_id>:void`
/// - `refund_sale`     → `refund:<refund_id>`
/// - `payment.recorded`→ `payment:<payment_id>`
/// - `stock.movement`  → `stock_movement:<movement_id>`
/// - `product.created` → `product:<sku>:create`
/// - `settings.update` / `settings.change` → `setting:<key>`
///
/// TWO ARMS CANNOT CARRY A SINGLE KEY, and they return `None` rather than a
/// fabricated one:
///
/// - `stock.adjusted` — `StockAdjustmentPayload` is `{sku, delta, location_id}`
///   with no id, and two genuinely distinct identical deltas ARE two effects
///   (`adjust_stock` is not idempotent by design). Any key invented from the
///   sku and delta would silently swallow the second, legitimate one.
/// - a stock action under the `crdt_delta` envelope — one item carrying the
///   sub-effects of a merge, so no single originator id describes it. ADR-78
///   keys that receipt on the merged payload itself instead (see
///   `merged_stock_effect_key`): the winner id is minted fresh per merge, so
///   only the payload can recognise a redelivered union.
///
/// A `None` key stays SQL NULL: the partial unique index ignores NULL, so
/// these rows behave exactly as they did before C3 — recorded per delivery —
/// and can never collide with each other.
///
/// A payload whose identity field is absent or unreadable yields `None` rather
/// than an error: the arm itself is the authority on malformed payloads and
/// reports them with its own message, so this function must not shadow that.
/// The ordered, DEDUPLICATED leaf deltas a stock envelope carries.
///
/// The four stock arms in `crate::queue` (stock.adjusted and stock.movement,
/// in both the atomic and legacy dispatchers) must apply the SAME set of
/// facts, so the walk lives here once rather than four times.
///
/// A plain (non-envelope) payload yields itself. A `crdt_delta` envelope
/// yields `local`, `remote`, then each entry of its `extra` array (the
/// surplus a flattened re-merge carries). Exact duplicates are collapsed,
/// keeping first occurrence: a re-merge of a row with itself repeats every
/// delta, and the appliers are not all idempotent — `adjust_stock` appends a
/// fresh mutation, so applying the repeats would double-count. Two
/// independent adjustments arrive on the distinct local/remote sides and stay
/// distinct (a `stock.adjusted` delta carries no id, so content is its only
/// identity).
///
/// A `Value::Null` SIDE (in a `crdt_delta` envelope) is skipped: a null side
/// is "this replica had no fact to offer" (both inputs unparseable, or one
/// side unparseable), which is normal in a merge and must not abort the
/// apply. A non-envelope payload is emitted verbatim, so a top-level null
/// still reaches the arm's deserialiser and is reported as the malformed
/// item it is.
///
/// A present but non-array `extra` REFUSES the whole envelope: the only
/// producer (`resolve_stock_crdt`) writes `extra` as an array of surplus
/// deltas, so any other shape is payload drift. Reading it as "no surplus"
/// silently dropped whatever fact it carried and receipted the delivery
/// as applied (measured 2026-12-25, `Ok(true)` with the extra delta
/// lost). Permanent Validation, before any side lands, so the item
/// quarantines visibly instead of losing a stock movement.
pub(super) fn envelope_deltas(payload: &Value) -> Result<Vec<Value>, CoreError> {
    let is_envelope = payload.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta");
    let mut out: Vec<Value> = Vec::new();
    if !is_envelope {
        out.push(payload.clone());
        return Ok(out);
    }
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut push = |side: &Value, out: &mut Vec<Value>| {
        // A null side carries nothing to apply; skipping it keeps a null from
        // aborting the whole envelope (the arm's deserialiser would reject it).
        if side.is_null() {
            return;
        }
        if seen.insert(side.to_string()) {
            out.push(side.clone());
        }
    };
    for key in ["local", "remote"] {
        if let Some(side) = payload.get(key) {
            push(side, &mut out);
        }
    }
    if let Some(extra) = payload.get("extra") {
        let Some(extras) = extra.as_array() else {
            return Err(CoreError::Validation {
                field: "payload",
                message: "invalid pull payload: crdt_delta extra must be an array of deltas"
                    .to_string(),
            });
        };
        for extra in extras {
            push(extra, &mut out);
        }
    }
    Ok(out)
}

/// Canonical JSON for hashing: object keys sorted recursively, so key
/// order and whitespace — serialisation, not meaning — cannot mint a
/// second identity for the same merged payload.
fn write_canonical_json(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String((*key).clone()).to_string());
                out.push(':');
                write_canonical_json(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// ADR-78 / G3.4: the receipt key for a MERGED stock payload.
///
/// `resolve_stock_crdt` mints a fresh winner id for every merge — a
/// deliberate pin (`crdt_merge_mints_a_fresh_winner_id_each_call`), because
/// callers deduping on the winner id would silently drop a delta if the id
/// were deterministic. The gap that leaves is receiving-side: the same
/// union redelivered under a new id (the originator receiving its own
/// deltas back) was applied again. So the effect is named by the payload:
/// `stock-merge:<sku>:<sha256 of the canonical merged deltas>`, where the
/// deltas are the deduplicated set `envelope_deltas` would apply, sorted
/// so slot order (local/remote/extra) is not identity either. A genuine
/// re-merge — both sides moved again, a different union — hashes
/// differently and applies; a semantically identical later merge dedupes,
/// which is correct: the effect is the same. Flat (non-envelope) deltas
/// keep no key: two distinct identical adjustments are two effects.
fn merged_stock_effect_key(action: &str, payload: &Value) -> Option<String> {
    if action != "stock.adjusted" && action != "stock.movement" {
        return None;
    }
    let deltas = envelope_deltas(payload).ok()?;
    if deltas.is_empty() {
        return None;
    }
    let mut canonical: Vec<String> = deltas
        .iter()
        .map(|delta| {
            let mut text = String::new();
            write_canonical_json(delta, &mut text);
            text
        })
        .collect();
    canonical.sort();
    canonical.dedup();
    use sha2::Digest;
    let digest = sha2::Sha256::digest(canonical.join("\n").as_bytes());
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let sku = deltas
        .iter()
        .find_map(|delta| {
            delta
                .get("sku")
                .or_else(|| delta.get("item_id"))
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
        })
        .unwrap_or("-");
    Some(format!("stock-merge:{sku}:{hash}"))
}

pub(super) fn remote_effect_key(action: &str, payload: &str) -> Option<String> {
    let value: Value = serde_json::from_str(payload).ok()?;
    // The CRDT merge envelope carries the sub-effects of one union in one
    // item; ADR-78 names that effect by its payload hash, not by the fresh
    // winner id it arrived under.
    let is_crdt_envelope = value.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta");
    if is_crdt_envelope && let Some(key) = merged_stock_effect_key(action, &value) {
        return Some(key);
    }
    // An EMPTY identity field names no effect: keying the receipt on it
    // would make every such item share one effect key (`stock_movement:`,
    // `refund:`), suppressing later distinct effects as redeliveries.
    // The arms refuse empty identities themselves; this keeps the receipt
    // honest even for an arm that does not.
    let field = |name: &str| -> Option<&str> {
        value
            .get(name)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty())
    };
    match action {
        "complete_sale" => Some(format!("sale:{}:deduct", field("sale_id")?)),
        "finalize_sale" => Some(format!("sale:{}:finalize", field("sale_id")?)),
        "void_sale" => Some(format!("sale:{}:void", field("sale_id")?)),
        "refund_sale" => Some(format!("refund:{}", field("id")?)),
        "payment.recorded" => Some(format!("payment:{}", field("id")?)),
        "stock.movement" if !is_crdt_envelope => Some(format!("stock_movement:{}", field("id")?)),
        "product.created" => Some(format!("product:{}:create", field("sku")?)),
        "product.deleted" => Some(format!("product:{}:delete", field("sku")?)),
        // NOT keyed by the setting's NAME. The arm writes the VALUE
        // (`set_with_policy` overwrites the row), so each update is a distinct
        // effect on that value, not a repeat of the first write: two terminals
        // setting the same key to different values are two effects, and a
        // third change back to an earlier value is a THIRD effect, not a repeat
        // of the first. A `setting:<key>` key made the pull apply only the
        // first of them and silently drop the rest (SETTINGS-SYNC-LAST-WRITE-
        // LOST-01, measured) — the newer value never landed on any terminal.
        // Delivery-level dedup by item id is the honest receipt here; the
        // arm's own ingest policy decides staleness.
        "settings.update" | "settings.change" => None,
        // A flat stock.adjusted, an envelope with no deltas to name, and
        // any unknown action: no single effect to name (see the doc
        // comment). A merged stock envelope returned its payload-hash key
        // above.
        _ => None,
    }
}

/// Refuse a refund whose total is negative, on either apply path.
///
/// Neither bound downstream catches it. The cumulative money cap only
/// asks whether SUM(total_minor) stays under the sale total, and a
/// negative total lowers that sum. On the sale-present path the schema
/// CHECK (`refunds.total_minor >= 0`) eventually stops the row, but as a
/// Db error — transient under `CoreError::is_permanent`, so the poison
/// item burns its retry budget instead of quarantining on first failure
/// like every other malformed payload. On the absent-sale path there is
/// no row to check at all: the lines credited stock and the delivery was
/// receipted as applied, for a refund worth less than nothing
/// (measured 2026-12-25, `applied: true` for total_minor = -500). No
/// producer mints a negative refund total; the originator's own spend
/// reversal already treats one as corrupt
/// (`reverse_customer_spend_on_refund` clamps it rather than crediting
/// the customer). Permanent Validation, before any row or stock moves.
/// Refuse a refund carrying negative LINE money, on either apply path.
///
/// The line-level twin of [refuse_negative_refund_total]. Sale-present,
/// the schema CHECKs (`refund_lines.unit_minor >= 0`,
/// `line_minor >= 0`) stop the row only as a Db error — transient under
/// `CoreError::is_permanent`, so the poison item burns its retry budget
/// instead of quarantining on first failure. Absent-sale there is no
/// row to check: the line credited stock and the delivery was receipted
/// for a refund line worth less than nothing (measured 2026-12-25,
/// `applied: true`). No producer mints negative line money — the
/// originator derives both fields from the sale line it refunds — while
/// zero is legitimate (a free or fully price-overridden line), so only
/// negatives refuse. Permanent Validation, before any row or stock
/// moves; every line is checked, so a refusal is never partial.
fn refuse_negative_refund_line_money(payload: &RefundPayload) -> Result<(), CoreError> {
    for line in &payload.lines {
        for (field, value) in [
            ("refund_line.unit_minor", line.unit_minor),
            ("refund_line.line_minor", line.line_minor),
        ] {
            if value < 0 {
                return Err(CoreError::Validation {
                    field,
                    message: format!(
                        "refund line {} carries a negative {field} ({value}); refusing to apply it",
                        line.id
                    ),
                });
            }
        }
    }
    Ok(())
}

fn refuse_negative_refund_total(payload: &RefundPayload) -> Result<(), CoreError> {
    if payload.total_minor < 0 {
        return Err(CoreError::Validation {
            field: "total",
            message: format!(
                "refund {} carries a negative total ({}); refusing to apply it",
                payload.id, payload.total_minor
            ),
        });
    }
    Ok(())
}

/// Replicate a refund - its rows and its effects - where the sale EXISTS.
///
/// Called only after the refunds.id probe said this refund is absent here,
/// so every write below is a first write. Store::create_refund cannot be
/// used: it opens its own transaction and SQLite has no nested BEGIN, so the
/// row shapes it writes are mirrored here and committed by the caller's
/// transaction together with the queue receipt.
///
/// Mirrored: the refunds header, its refund_lines, the stock credit (see
/// [credit_refund_effect_without_sale] for the location rule), the loyalty
/// reversal, the CRM-06 customer lifetime-spend reversal and the sale.refund
/// audit row. NOT mirrored: the over-refund
/// money and quantity bounds, which are the originator's decision to make
/// (this lane replays a refund that was already accepted there, and
/// re-deriving the bounds from a partially-replicated history would reject
/// legitimate items); and the KDS ticket cancellation, which is a local board
/// concern the daemon's own KDS path owns.
pub(super) fn apply_refund_with_sale_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    refuse_negative_refund_total(payload)?;
    refuse_negative_refund_line_money(payload)?;
    let refund_currency = validated_refund_currency(payload)?;
    let refund_currency_code = refund_currency.to_string();
    // TENANT: read from the LOCAL SALE row this arm already required to exist
    // (the caller probes `sales` before dispatching here, and `refunds.sale_id`
    // is a real FK to it) — the same source the originator's create_refund
    // stamps from, so both terminals file the refund under one tenant. NOT from
    // the payload and NOT a literal: the payload's tenant would be the
    // originator's claim rather than this database's own scoping, and
    // `refunds.tenant_id` is RLS-covered in PostgreSQL
    // (scripts/db/generate-pg-migration.py RLS_TABLES). The value is bound as
    // read, never substituted: a NULL local tenant binds NULL and the column's
    // own NOT NULL constraint refuses the row rather than the refund silently
    // becoming 'default'.
    let (tenant_id, sale_total, sale_currency): (Option<String>, i64, String) = tx.query_row(
        "SELECT tenant_id, total_minor, currency FROM sales WHERE id = ?1",
        rusqlite::params![payload.sale_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    // ORIGINATOR PARITY (COR-26): `Store::create_refund` refuses a refund
    // denominated in a currency other than the sale's, because the cumulative
    // SUM below is per currency — a foreign-currency refund would compare
    // minor units against the wrong total and, once recorded, escapes the
    // cap that the next same-currency refund is measured against (so the
    // originator would happily allow a second full refund in the sale's
    // currency). The wire is not a validator: a corrupt or buggy peer can
    // ship this payload. Measured 2026-12-22: a 5,000 refund applied against
    // a 1,000 sale because this arm inserted the payload unchecked.
    // Spelling variants of the sale's currency are the same money
    // (the payment arm's trim/case-insensitive comparison): a local
    // sale row spelled `usd` must not quarantine a refund the
    // originator minted as `USD`. What is stored and summed below
    // is the canonical code, never the payload bytes.
    if sale_currency.trim().parse::<foundation::Currency>().ok() != Some(refund_currency) {
        return Err(CoreError::CurrencyMismatch(
            sale_currency,
            payload.currency.clone(),
        ));
    }
    refuse_refund_line_currency_mismatch(payload, refund_currency)?;
    // ORIGINATOR PARITY (COR-25): the cumulative money cap, read FAIL-CLOSED
    // (a failed SUM must abort, never read as "no refunds yet").
    let already_refunded: i64 = tx.query_row(
        // UPPER(TRIM(...)): a prior refund stored under a spelling
        // variant (before canonical storage, or by a divergent
        // writer) is still money already refunded in this currency
        // and must count against the cap.
        "SELECT COALESCE(SUM(total_minor), 0) FROM refunds
         WHERE sale_id = ?1 AND UPPER(TRIM(currency)) = ?2",
        rusqlite::params![payload.sale_id, refund_currency_code],
        |row| row.get(0),
    )?;
    let after = already_refunded
        .checked_add(payload.total_minor)
        .ok_or_else(|| CoreError::Validation {
            field: "total",
            message: "refund total overflow".into(),
        })?;
    if after > sale_total {
        return Err(CoreError::Validation {
            field: "total",
            message: format!(
                "refund total {} exceeds refundable balance {} for sale {} (already refunded {})",
                payload.total_minor,
                sale_total - already_refunded,
                payload.sale_id,
                already_refunded
            ),
        });
    }
    // ORIGINATOR PARITY (create_refund step 0b): the per-line QUANTITY cap.
    // The money cap above bounds VALUE, never UNITS: a sale line that sold N
    // units can be refunded over and over in units while each refund stays
    // priced low enough to keep the running money total under the sale total,
    // and every one of those credits stock again. Measured 2026-12-22 before
    // this guard: two remote refunds of one unit each on a ONE-unit sale line
    // left stock at 51 (sold 1 of 50) with two refunds rows totalling 800 of
    // the 1,000 sale — the money cap never fired. The units are aggregated per
    // `sale_line_id` first, exactly like the originator: one refund carrying
    // two lines for the same sale line counts as their sum.
    let mut requested_qty: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    let mut claimed_value: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    for line in &payload.lines {
        if line.qty <= 0 {
            return Err(CoreError::Validation {
                field: "refund_line.qty",
                message: format!(
                    "refund line {} carries a non-positive qty ({})",
                    line.id, line.qty
                ),
            });
        }
        // Checked aggregation: two lines of qty i64::MAX for one sale line
        // wrapped the unchecked sum in dev (overflow-checks off) and then
        // failed as a transient Db "integer overflow" in a later SUM, and
        // panics outright under the release profile's overflow-checks
        // (measured 2026-12-25). A poison payload must quarantine as a
        // permanent Validation on first failure, like every other bound.
        let requested = requested_qty.entry(line.sale_line_id.as_str()).or_insert(0);
        *requested = requested
            .checked_add(line.qty)
            .ok_or_else(|| CoreError::Validation {
                field: "refund_line.qty",
                message: "refund quantity overflow".into(),
            })?;
        let claimed = claimed_value.entry(line.sale_line_id.as_str()).or_insert(0);
        *claimed = claimed
            .checked_add(line.line_minor)
            .ok_or_else(|| CoreError::Validation {
                field: "refund_line.line_minor",
                message: "refund line total overflow".into(),
            })?;
    }
    // SYNC-REFUND-SKU-MISMATCH-01: the sale line's SKU is the recorded one. The
    // credit below used to move whatever SKU the PAYLOAD named, so a message could
    // refund COFFEE's line while crediting GOLD — the local door refuses exactly
    // this (`crates/kasirmu-core/src/db/refunds.rs:230-248`, "refund TEA's line
    // claiming GOLD and the quantity ceiling becomes units of any product").
    for (sale_line_id, requested) in &requested_qty {
        let sold: Option<(i64, String, i64)> = tx
            .query_row(
                "SELECT qty, sku, line_minor FROM sale_lines WHERE id = ?1 AND sale_id = ?2",
                rusqlite::params![sale_line_id, payload.sale_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        // Sale lines never travel through sync: a peer's sale arrives as a row
        // only, so an absent line means "not verifiable here", not "invalid".
        // The money cap above still bounds every unverifiable refund.
        let Some((sold_qty, recorded_sku, sold_line_minor)) = sold else {
            continue;
        };
        for line in payload
            .lines
            .iter()
            .filter(|l| l.sale_line_id == *sale_line_id)
        {
            if line.sku.trim() != recorded_sku.trim() {
                return Err(CoreError::Validation {
                    field: "refund_line.sku",
                    message: format!(
                        "refund line {} claims SKU {:?}, but sale line {sale_line_id} sold {:?}",
                        line.id, line.sku, recorded_sku
                    ),
                });
            }
        }
        let already: i64 = tx.query_row(
            "SELECT COALESCE(SUM(rl.qty), 0) FROM refund_lines rl
             JOIN refunds r ON r.id = rl.refund_id
             WHERE r.sale_id = ?1 AND rl.sale_line_id = ?2",
            rusqlite::params![payload.sale_id, sale_line_id],
            |row| row.get(0),
        )?;
        let after = already
            .checked_add(*requested)
            .ok_or_else(|| CoreError::Validation {
                field: "refund_line.qty",
                message: "refund quantity overflow".into(),
            })?;
        if after > sold_qty {
            return Err(CoreError::Validation {
                field: "refund_line.qty",
                message: format!(
                    "refund of {requested} unit(s) on sale line {sale_line_id} exceeds the {sold_qty} sold (already refunded {already})"
                ),
            });
        }
        // ORIGINATOR PARITY (create_refund per-line money ceiling): the
        // sale-level cap bounds the refund TOTAL, never the booked line
        // money — a 350 refund whose line claimed line_minor = i64::MAX
        // was inserted verbatim (measured 2026-12-25). Mirror the
        // originator's pro-rata ceiling (+1 minor unit for the UI's
        // rounding) in i128 so the multiplication cannot overflow.
        let claimed = claimed_value.get(sale_line_id).copied().unwrap_or(0);
        let ceiling = (i128::from(sold_line_minor) * i128::from(*requested)
            / i128::from(sold_qty).max(1))
        .max(0)
            + 1;
        if i128::from(claimed) > ceiling {
            return Err(CoreError::Validation {
                field: "refund_line.line_minor",
                message: format!(
                    "refund line total {claimed} exceeds the {ceiling} minor units refundable for sale line {sale_line_id} (line booked {sold_line_minor}, {sold_qty} units sold, {requested} refunded)"
                ),
            });
        }
    }
    tx.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at, tenant_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            payload.id,
            payload.sale_id,
            payload.total_minor,
            refund_currency_code,
            payload.reason,
            payload.note,
            payload.processed_by,
            payload.created_at,
            tenant_id,
        ],
    )?;

    if !payload.lines.is_empty() {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for line in &payload.lines {
            stmt.execute(rusqlite::params![
                line.id,
                payload.id,
                line.sale_line_id,
                line.sku,
                line.qty,
                line.unit_minor,
                line.line_minor,
                // Validated equal to the header above; store the
                // canonical code, not the line's payload bytes.
                refund_currency_code,
                line.created_at,
            ])?;
        }
    }

    // REFUND-DOES-NOT-REDUCE-KASBON-01, sync half: the originator shrinks the
    // receivable a credit sale was bought on. Every other originator effect on
    // this path has a parity arm here (currency, money cap, quantity cap,
    // loyalty, customer spend) — without this one, the terminal that received
    // the refund kept charging the customer for goods that had come back.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let adjusted = tx.execute(
        "UPDATE receivables
            SET amount_minor = MAX(paid_minor, amount_minor - ?2),
                status = CASE
                           WHEN MAX(paid_minor, amount_minor - ?2) <= paid_minor THEN 'paid'
                           WHEN paid_minor > 0 THEN 'partial'
                           ELSE 'open'
                         END,
                updated_at = ?3
          WHERE sale_id = ?1
            AND UPPER(TRIM(currency)) = ?4
            AND status IN ('open','partial')",
        rusqlite::params![
            payload.sale_id,
            payload.total_minor,
            &now,
            refund_currency_code
        ],
    )?;
    if adjusted > 0 {
        let still_open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM receivables
              WHERE sale_id = ?1 AND status IN ('open','partial')",
            rusqlite::params![payload.sale_id],
            |row| row.get(0),
        )?;
        if still_open == 0 {
            tx.execute(
                "UPDATE payments SET settled_at = ?1, settled_by = ?2
                  WHERE sale_id = ?3 AND method = 'credit' AND settled_at IS NULL",
                rusqlite::params![&now, payload.processed_by, payload.sale_id],
            )?;
        }
    }

    // KDS-SYNC-NEVER-CANCELLED-01: the originator cancels the kitchen's tickets
    // when EVERY line has come back (a quantity test, not a money one — the money
    // cap admits only what the customer paid). This arm replayed no such effect,
    // so a peer kept cooking a fully returned order. Same predicate, same rule.
    let lines_still_out: i64 = tx.query_row(
        "SELECT COUNT(*) FROM sale_lines sl
          WHERE sl.sale_id = ?1
            AND sl.qty > (SELECT COALESCE(SUM(rl.qty), 0)
                            FROM refund_lines rl
                            JOIN refunds r ON r.id = rl.refund_id
                           WHERE rl.sale_line_id = sl.id AND r.sale_id = ?1)",
        rusqlite::params![payload.sale_id],
        |row| row.get(0),
    )?;
    let sale_has_lines: i64 = tx.query_row(
        "SELECT COUNT(*) FROM sale_lines WHERE sale_id = ?1",
        rusqlite::params![payload.sale_id],
        |row| row.get(0),
    )?;
    if sale_has_lines > 0 && lines_still_out == 0 {
        kasirmu_core::db::kds::kds_orders::cancel_kds_orders_for_sale_tx(tx, &payload.sale_id)?;
    }

    credit_refund_effect_without_sale(tx, payload)?;
    if let Err(e) = reverse_loyalty_for_refund_in_tx(tx, payload) {
        // Non-fatal, matching create_refund: a loyalty failure must not roll
        // back a refund whose money and stock rows are already correct.
        tracing::warn!(
            refund_id = %payload.id,
            sale_id = %payload.sale_id,
            error = %e,
            "sync loyalty refund reversal failed (non-fatal)"
        );
    }
    // CRM-06, same non-fatal policy as the originator's step 2c: a customer
    // row that cannot be updated must not roll back money already credited.
    if let Err(e) = reverse_customer_spend_for_refund_in_tx(tx, payload) {
        tracing::warn!(
            refund_id = %payload.id,
            sale_id = %payload.sale_id,
            error = %e,
            "sync customer spend reversal failed (non-fatal)"
        );
    }

    // REFUND-AUDIT-UNCHAINED-01, sync half: through the chain writer, not a
    // hand-rolled eight-column INSERT. That shape left `hash = ''`, and
    // `VERIFY_AUDIT_CHAIN_SQL` walks `WHERE hash != ''` — so on every terminal
    // that receives this refund, the audit record of a money event was SKIPPED
    // by the verifier rather than failed by it. The originator's half was
    // repaired in `e3de27e8a`; `platform/sync/tests/refund_audit_chain.rs`
    // drives this dispatch and fails without the chain.
    //
    // CHAIN ORDERING INVARIANT: the chain links in `(created_at, id)` order,
    // and this transaction has already written rows stamped `now` (the stock
    // adjustments above). `payload.created_at` was minted on the originator,
    // microseconds or minutes earlier, so carrying it here would sort this
    // entry BEHIND those rows and report tampering on an honest refund. `new()`
    // stamps the entry at the moment it is written — the order the chain
    // understands, and the idiom the originator uses.
    Store::log_audit_in_tx(
        tx,
        &AuditEntry::new(
            payload.processed_by.clone(),
            "sale.refund",
            Some("sale"),
            Some(payload.sale_id.clone()),
            Some(
                serde_json::json!({
                    "refund_id": payload.id,
                    "reason": payload.reason,
                    "total_minor": payload.total_minor,
                    "currency": refund_currency_code,
                    "line_count": payload.lines.len(),
                    "origin": "sync",
                })
                .to_string(),
            ),
            "success",
        ),
    )?;
    Ok(())
}

/// True when this terminal already applied the ABSENT-SALE half of a refund.
///
/// REFUND-ABSENT-SALE-REPLAY-01. The dispatch's `refund_already_applied` probe
/// keys on the `refunds` ROW, and the absent-sale branch writes none — the FK
/// (`refunds.sale_id REFERENCES sales(id)`) refuses it. So the branch's
/// idempotency must live somewhere else, and the C3 effect ledger is that
/// somewhere: `sync_applied_items.effect_key` is UNIQUE (partial, NULL-tolerant)
/// and is written in the SAME transaction as the stock credit, which is what
/// makes it a receipt for the effect rather than for the delivery.
///
/// The key names the REFUND, not the queue item: a different item carrying the
/// same refund is the same effect and must be refused too.
pub(super) fn refund_effect_already_applied(
    tx: &rusqlite::Transaction<'_>,
    refund_id: &str,
) -> Result<bool, CoreError> {
    let found: i64 = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM sync_applied_items WHERE effect_key = ?1)",
        rusqlite::params![absent_sale_refund_effect_key(refund_id)],
        |row| row.get(0),
    )?;
    Ok(found == 1)
}

/// Record the absent-sale refund's stock credit as applied (see
/// [`refund_effect_already_applied`]).
///
/// `item_id` is the DELIVERY receipt the ledger also keeps; it is `INSERT OR
/// IGNORE`, so re-recording the same item is harmless. The effect key is what
/// enforces once-ness.
pub(super) fn record_refund_effect(
    tx: &rusqlite::Transaction<'_>,
    item_id: &str,
    refund_id: &str,
) -> Result<(), CoreError> {
    Store::new(tx).mark_remote_item_applied_with_effect(
        item_id,
        "refund_sale",
        Some(&absent_sale_refund_effect_key(refund_id)),
    )
}

/// The effect key the absent-sale refund branch records and probes.
///
/// It MUST be the same string `remote_effect_key` derives for a `refund_sale`
/// item (`refund:<id>`, see its `refund_sale` arm): the ledger's primary key is
/// `item_id`, so the first row written for an item is the only one that lands.
/// A private local spelling here claimed the item's row with a key the atomic
/// receipt layer then could not add, leaving the refund's effect unrecorded —
/// and a duplicate of the same refund under a second item id was applied again
/// (measured: stock 2 → 4 through `apply_remote_atomic`).
fn absent_sale_refund_effect_key(refund_id: &str) -> String {
    format!("refund:{refund_id}")
}

/// Reverse the sale's loyalty award proportionally, on the caller's transaction.
///
/// DELEGATES to the one writer of this effect,
/// [`kasirmu_core::db::loyalty::reverse_loyalty_on_refund`] — the very
/// function `Store::create_refund` calls on the originator. This crate used
/// to mirror that function's body because it was `pub(crate)` to
/// kasirmu-core and therefore unreachable from here; that mirror was a second
/// writer of the same effect, free to drift from the original.
///
/// Idempotence is the helper's own: the ledger row's primary key is
/// deterministic (`loyalty-reversal-<refund_id>`), so a replay of the same
/// refund returns `Ok(None)` without touching a balance.
///
/// The `sales.total_minor` read is this lane's only addition: the helper
/// takes the sale total as an argument rather than reading it, so the
/// denominator of the proportional reversal is supplied here.
pub(super) fn reverse_loyalty_for_refund_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    let sale_total_minor: i64 = tx.query_row(
        "SELECT total_minor FROM sales WHERE id = ?1",
        rusqlite::params![payload.sale_id],
        |row| row.get(0),
    )?;
    kasirmu_core::db::loyalty::reverse_loyalty_on_refund(
        tx,
        &payload.sale_id,
        &payload.id,
        payload.total_minor,
        sale_total_minor,
    )?;
    Ok(())
}

/// CRM-06: reverse the customer's lifetime spend for a replicated refund.
///
/// DELEGATES to the one writer of this effect,
/// [`kasirmu_core::db::refunds::reverse_customer_spend_on_refund`] — the very
/// function `Store::create_refund` calls on the originator. This crate used
/// to mirror that function's body because it was inlined in `create_refund`
/// and therefore unreachable from here; that mirror was a second writer of
/// the same money rule, free to drift from the original.
///
/// The `sales` read is this lane's only addition: the helper takes the sale
/// total and base total as arguments rather than reading them, so the
/// conversion the refund is measured at is supplied here from the same row
/// the originator reads.
///
/// Idempotence is the caller's: this runs only on the sale-present path,
/// which has already inserted the refunds row that `refund_already_applied`
/// probes, so a replayed refund never reaches here a second time.
pub(super) fn reverse_customer_spend_for_refund_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    let (sale_customer_id, sale_total, sale_base_total): (Option<String>, i64, Option<i64>) = tx
        .query_row(
            "SELECT customer_id, total_minor, base_total_minor FROM sales WHERE id = ?1",
            rusqlite::params![payload.sale_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
    let Some(customer_id) = sale_customer_id.as_deref() else {
        return Ok(());
    };
    kasirmu_core::db::refunds::reverse_customer_spend_on_refund(
        tx,
        customer_id,
        payload.total_minor,
        sale_total,
        sale_base_total,
        &payload.created_at,
    )
}

/// Apply a finalize by compare-and-set on the sale's own status.
///
/// The mirror of [`apply_void_sale_in_tx`]. `finalize_sale_in_tx` only
/// transitions pending -> completed and reports zero rows for every
/// other state, so without disambiguation a finalize naming a VOIDED,
/// still-ACTIVE or REFUNDED sale returned Ok and was receipted as
/// applied — a captured payment finalizing a sale this terminal
/// voided vanished silently. The zero-row branch is probed:
///
/// - pending: transitioned by the CAS above, now completed;
/// - completed: the effect is already present, a benign replay;
/// - absent: nothing to finalize here, the topology case (a sale row
///   never arrives through this arm), consumed like a void of an
///   absent sale;
/// - active/voided/refunded: a genuine conflict, returned as
///   Conflict so the item dead-letters VISIBLY.
pub(super) fn apply_finalize_sale_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &FinalizeSalePayload,
) -> Result<(), CoreError> {
    Store::finalize_sale_in_tx(tx, &payload.sale_id)?;
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![payload.sale_id],
            |row| row.get(0),
        )
        .optional()?;
    match status.as_deref() {
        None | Some("completed") => Ok(()),
        _ => Err(CoreError::Conflict {
            entity: "sale",
            field: "status",
        }),
    }
}

/// Apply a void by compare-and-set on the sale's own status.
///
/// The CAS is the idempotency decision. Its zero-row branch is then
/// DISAMBIGUATED by probing the status, because three very different
/// situations all produce rows == 0:
///
/// - the sale is absent here - nothing to void, a benign replay;
/// - it is already voided - the first void stands, a benign replay;
/// - it is completed or pending - a genuine conflict (a paid or in-flight
///   sale must not be overwritten to voided), returned as Conflict so the
///   item dead-letters VISIBLY instead of vanishing into a silent Ok.
///
/// Only active reaches the CAS, which is the transition the sale's own status
/// graph allows (Active to Voided).
pub(super) fn apply_void_sale_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &VoidSalePayload,
) -> Result<(), CoreError> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let rows = tx.execute(
        "UPDATE sales SET status = 'voided', updated_at = ?1, version = version + 1
         WHERE id = ?2 AND status = 'active'",
        rusqlite::params![now, payload.sale_id],
    )?;
    if rows == 1 {
        return Ok(());
    }

    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![payload.sale_id],
            |row| row.get(0),
        )
        .optional()?;
    match status.as_deref() {
        // Absent here, or already voided: the effect this item describes is
        // either impossible on this terminal or already present. Consume it.
        None | Some("voided") => Ok(()),
        // A completed or pending sale is NOT a void - surface it.
        _ => Err(CoreError::Conflict {
            entity: "sale",
            field: "status",
        }),
    }
}

/// Insert a remote payment's own row where the sale EXISTS.
///
/// Called only after the idempotency probe said this payment is absent here,
/// so this is a first write. Store::create_payments cannot be used: it mints
/// its own id, opens its own transaction, and takes a different
/// (split-argument) shape, none of which fits a replay of an already-minted
/// row.
pub(super) fn insert_payment_in_tx(
    tx: &rusqlite::Transaction<'_>,
    payload: &PaymentPayload,
) -> Result<(), CoreError> {
    // SYNC-PAYMENT-UNVALIDATED-01: mirror the local tender door. A `payments` row is
    // money the shift close reads back (`shifts.rs:476`), the schema has no CHECK on
    // `amount_minor` or `currency` (`20260813_init.sql:364-371`), and the local path
    // validates both (`sales.rs:329` `validate_payment_splits_cover_total` refuses a
    // negative split; `create_payments` takes a parsed `Currency`). Refuse here rather
    // than replicating a negative tender or an unreadable currency onto the terminal.
    if payload.amount_minor < 0 {
        return Err(CoreError::Validation {
            field: "amount_minor",
            message: format!("payment amount must be >= 0, got {}", payload.amount_minor),
        });
    }
    // The parsed value is stored, not the payload bytes: this arm
    // accepts spelling variants (` usd ` against a `USD` sale), and
    // a verbatim row would escape the exact-match SQL that reads
    // payments back (the originator's uncollected-tender SUM,
    // shift-close grouping).
    let payment_currency = parse_pull_currency("currency", &payload.currency)?;
    let payment_currency_code = payment_currency.to_string();
    // ORIGINATOR PARITY (validate_payment_splits_cover_total): only cash
    // change may exceed the bill; a non-cash tender above the sale total
    // is money taken twice, and the shift close reads it back as takings.
    // The originator validates the WHOLE split set at once — excess over
    // the bill may not exceed the cash leg, which is exactly "cumulative
    // non-cash <= total" — but tenders replicate one item at a time, so
    // ingest must apply the same bound cumulatively: two individually
    // legal card splits (600 + 500 against a 1000 sale) otherwise take
    // money twice (measured 2026-12-25; the single-tender form of this
    // check admitted both). The tender that would push cumulative
    // non-cash past the total refuses; a cash tender never does, because
    // its overage is the change handed back, and cash arriving first
    // does not raise the non-cash ceiling. Any subset of a legitimate
    // split set satisfies the bound, so arrival order cannot refuse a
    // tender the originator minted. The comparison needs the sale's own
    // currency: a tender denominated unlike the sale (which the
    // originator never mints — splits carry the sale currency) is not
    // comparable money, and existing rows in another currency are not
    // summed into it either.
    let sale: Option<(i64, String)> = tx
        .query_row(
            "SELECT total_minor, currency FROM sales WHERE id = ?1",
            rusqlite::params![payload.sale_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    if let Some((sale_total, sale_currency)) = sale {
        if sale_currency.trim().parse::<foundation::Currency>().ok() != Some(payment_currency) {
            return Err(CoreError::CurrencyMismatch(
                sale_currency,
                payload.currency.clone(),
            ));
        }
        if !payload.method.trim().eq_ignore_ascii_case("cash") {
            // Sum in i128 from the rows themselves: a SQL SUM over
            // pre-bound poison rows could overflow i64 and surface as a
            // transient Db error instead of this permanent refusal.
            let mut stmt = tx.prepare(
                "SELECT method, amount_minor, currency FROM payments WHERE sale_id = ?1",
            )?;
            let existing = stmt
                .query_map(rusqlite::params![payload.sale_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            let already_taken: i128 = existing
                .iter()
                .filter(|(method, _, currency)| {
                    !method.trim().eq_ignore_ascii_case("cash")
                        && currency.trim().eq_ignore_ascii_case(sale_currency.trim())
                })
                .map(|(_, amount, _)| i128::from(*amount))
                .sum();
            let cumulative = already_taken + i128::from(payload.amount_minor);
            if cumulative > i128::from(sale_total) {
                return Err(CoreError::Validation {
                    field: "amount_minor",
                    message: format!(
                        "non-cash payments for sale {} would total {cumulative} minor units, exceeding the sale total {sale_total}; only cash change may exceed the bill",
                        payload.sale_id
                    ),
                });
            }
        }
    }
    let method = payload.method.to_ascii_lowercase();
    let gateway_status = payload
        .gateway_status
        .as_deref()
        .map(str::to_ascii_lowercase);
    tx.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at,
                               gateway_reference, gateway_status, gateway_response, idempotency_key)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        rusqlite::params![
            payload.id,
            payload.sale_id,
            method,
            payload.amount_minor,
            payment_currency_code,
            payload.created_at,
            payload.gateway_reference,
            gateway_status,
            payload.gateway_response,
            payload.idempotency_key,
        ],
    )?;
    Ok(())
}

/// Credit stock for a refund whose sale row is ABSENT on this terminal
/// (checklist C4, the non-origin case).
///
/// `refunds.sale_id` is a real foreign key to `sales(id)` with
/// `foreign_keys ON`, so the refund row — and every row that hangs off it —
/// cannot be written here at all. The EFFECT still can and must: a refund
/// recorded on the terminal that sold the goods has to put those units back
/// into the stock this terminal shares. Only the stock effect is reproducible
/// from the payload; loyalty and customer spend are keyed off the sale and
/// have nothing to attach to, and this arm never fabricates a sale row.
///
/// The location comes from the payload line's recorded deduction location when
/// the originator named one, and from the canonical default location otherwise
/// — the same fallback `credit_refund_to_default_location` takes for a legacy
/// sale with no `deduction_locations`.
///
/// A negative or zero quantity REFUSES the whole refund, exactly as the
/// sale-present path refuses it: the `refund_lines.qty CHECK (qty > 0)`
/// bound is unavailable on this path because there is no row to
/// constrain, and skipping the line instead credited the remaining
/// lines, receipted the delivery as applied, and recorded the effect —
/// so the lost line could never be re-delivered (the effect ledger
/// suppresses the same refund id). Measured 2026-12-25: a two-line
/// absent-sale refund with one qty-0 line returned `applied: true`.
/// Validation runs over EVERY line before any credit, so a refusal
/// leaves stock untouched rather than half-applied.
pub(super) fn credit_refund_effect_without_sale(
    tx: &rusqlite::Transaction<'_>,
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    refuse_negative_refund_total(payload)?;
    refuse_negative_refund_line_money(payload)?;
    // Header and line currencies, for the same reason as the
    // negative-money gates above: no row is written here to
    // constrain them, so without this check a refund denominated in
    // garbage — or in two currencies at once — credited stock and
    // was receipted as applied.
    let refund_currency = validated_refund_currency(payload)?;
    refuse_refund_line_currency_mismatch(payload, refund_currency)?;
    for line in &payload.lines {
        if line.qty <= 0 {
            return Err(CoreError::Validation {
                field: "refund_line.qty",
                message: format!(
                    "refund line {} carries a non-positive qty ({})",
                    line.id, line.qty
                ),
            });
        }
    }
    let store = Store::new(tx);
    for line in &payload.lines {
        let location = line
            .location_id
            .as_deref()
            .unwrap_or(kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID);
        store.adjust_stock_at_location_with_reason(
            tx,
            &line.sku,
            line.qty,
            &kasirmu_core::inventory::LocationId::from(location),
            Some("refund"),
            None,
            None,
            None,
        )?;
    }
    Ok(())
}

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

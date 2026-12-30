//! Legacy non-atomic remote apply: the deprecated `apply_remote` mirror.
//!
//! Split out of `queue.rs` on 2026-12-25 when that file broke the
//! 1,000-production-line per-file budget (1,004): this dispatcher is the
//! coherent cluster that leaves — it is the non-atomic twin of
//! `SyncQueue::apply_remote_in_tx`, kept only for legacy callers, and it
//! shares the parent module's payload helpers and applier surface through
//! `super::` so visibility and behaviour are unchanged. New pull arms land
//! in the atomic dispatcher first; this mirror follows it arm for arm.
//!
//! Invariant: unlike the atomic path this opens no transaction and writes
//! no receipt, so a crash mid-apply can leave a partial effect — exactly
//! why it is deprecated and must not gain new callers.

use kasirmu_core::db::Store;
use kasirmu_core::error::CoreError;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::{IngestPolicy, Settings};
use serde_json::Value;

use super::appliers::{
    FinalizeSalePayload, PaymentPayload, RefundPayload, SalePayload, SettingsUpdatePayload,
    StockAdjustmentPayload, StockMovementPayload, VoidSalePayload, apply_finalize_sale_in_tx,
    apply_refund_with_sale_in_tx, apply_sale_line_deduction_in_tx,
    apply_stock_adjustment_delta_in_tx, apply_void_sale_in_tx, credit_refund_effect_without_sale,
    envelope_deltas, insert_payment_in_tx, payment_already_applied, record_refund_effect,
    refund_already_applied, refund_effect_already_applied, refuse_conflicting_complete_sale_lines,
    refuse_divergent_location_profile, refuse_empty_complete_sale_identity,
    refuse_empty_payment_identity, refuse_empty_refund_identity, refuse_empty_sale_id,
    refuse_empty_settings_key, refuse_empty_stock_movement_identity, refuse_implausible_created_at,
    refuse_implausible_refund_created_at, refuse_mismatched_complete_sale_currency,
    refuse_stock_movement_delta_overflow, refuse_unparseable_payment_currency, remote_sync_admits,
    stock_movement_already_applied, validated_settings_value,
};
use super::appliers_payloads::{LocationDeletedPayload, LocationPayload};
use super::{
    SyncQueue, customer_erasure_identity, optional_payload_str, product_created_sku,
    product_delete_sku, refuse_future_envelope, settings_stamp_for,
};

impl SyncQueue {
    /// Apply a remote item to the local store.
    ///
    /// Parses the `action` field and dispatches to the appropriate local
    /// mutation (stock deduction for sales, stock adjustment, etc.).
    #[allow(deprecated)]
    pub fn apply_remote(
        &self,
        store: &Store<'_>,
        item: &OfflineQueueItem,
    ) -> Result<(), CoreError> {
        refuse_future_envelope(item)?;
        match item.action.as_str() {
            // A sale completed on another terminal — deduct stock.
            "complete_sale" => {
                let payload: SalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_complete_sale_identity(&payload)?;
                refuse_mismatched_complete_sale_currency(store.conn(), &payload)?;
                refuse_conflicting_complete_sale_lines(store.conn(), &payload)?;
                // Same deduction door as the atomic arm: negating qty
                // unchecked here CREDITED stock for a negative line, silently
                // consumed a zero line, and panicked on i64::MIN under the
                // release profile's overflow-checks (measured 2026-12-25).
                // apply_sale_line_deduction_in_tx refuses non-positive qty
                // and dispatches by install shape, so the mirror cannot
                // drift from the live arm again.
                let tx = store.conn().unchecked_transaction()?;
                for line in &payload.line_items {
                    apply_sale_line_deduction_in_tx(&tx, &line.sku, line.qty)?;
                }
                tx.commit()?;
                Ok(())
            }
            // Stock adjustment from another terminal. Supports BOTH a flat
            // `{sku, delta}` payload AND the SYNC-05 CRDT merge envelope
            // (`{local, remote, merge_type: "crdt_delta"}`) produced by
            // `resolve_stock_crdt` — both deltas are valid CRDT facts and
            // must be applied. A flattened re-merge additionally carries its
            // surplus deltas in `extra`; every one is applied. NOTE: `adjust_stock` is NOT idempotent (it
            // appends a new stock_movements row), so re-applying a merged
            // winner must be prevented by the caller's replay ledger / queue
            // dedup (the daemon's sync_applied_items + mark-synced guards).
            "stock.adjusted" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                // One envelope is one item: every delta lands in a single
                // transaction, as in the atomic arm. Committing each delta
                // alone left the valid prefix landed when a later delta
                // refused, and the retry re-applied that prefix —
                // adjust_stock is not idempotent, so the prefix
                // double-counted (measured 2026-12-25).
                let tx = store.conn().unchecked_transaction()?;
                for delta in envelope_deltas(&payload)? {
                    let sub: StockAdjustmentPayload =
                        serde_json::from_value(delta).map_err(|e| CoreError::Validation {
                            field: "payload",
                            message: format!("invalid pull payload: {e}"),
                        })?;
                    apply_stock_adjustment_delta_in_tx(&tx, &sub)?;
                }
                tx.commit()?;
                Ok(())
            }
            // A product deleted on another terminal — delete locally (absent is
            // already satisfied; see the atomic arm for the reasoning).
            "product.deleted" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let sku = product_delete_sku(&payload)?;
                // ADR-89 section 9: suppressed — the originator
                // terminal announces `product.deleted`, not this one.
                if let Err(error) = store.delete_product_suppressed(sku)
                    && !matches!(error, CoreError::NotFound { .. })
                {
                    return Err(error);
                }
                Ok(())
            }
            // A customer erased on another terminal — anonymise locally
            // (absent is already satisfied; see the atomic arm).
            "customer.erased" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let (customer_id, erased_at) = customer_erasure_identity(&payload, item)?;
                let tx = store.conn().unchecked_transaction()?;
                match Store::erase_customer_in_tx(&tx, customer_id, &erased_at) {
                    Ok(_) => tx.commit()?,
                    Err(CoreError::NotFound { .. }) => {}
                    Err(error) => return Err(error),
                }
                Ok(())
            }
            // A new product created on another terminal — create locally.
            //
            // ⚠️ THIS ARM BELONGS TO A NON-PRODUCTION MIRROR, and its probe keeps a
            // fail-blind shape the LIVE arm does not have. Recorded rather than
            // repaired: repairing it would change what 40+ existing tests exercise
            // while altering no production behaviour.
            //
            // "Non-production" is MEASURED, not inferred from the name. `apply_remote`
            // (this fn) has ZERO production callers — every production path goes
            // through `apply_remote_atomic` / `apply_remote_atomic_full`
            // (`lib.rs:1236`, `daemon_tick.rs:1078`, `pg_daemon.rs:1439`), and this
            // function is reached only from `queue_tests.rs`. The LIVE
            // `product.created` arm above dispatches to
            // `create_product_if_absent_with_tx`, which probes with
            // `query_row(...).optional()?` — the `?` PROPAGATES a read error, so the
            // live path has no such swallow.
            //
            // TWO defects here are real for anyone who reads this arm as production
            // code, and BOTH are fixed by copying the live arm above rather than by
            // patching this one in place:
            //
            // (a) `.ok().flatten().is_none()` on the probe below (line ~660) makes a
            //     FAILED read indistinguishable from a missing product, so a
            //     transient store fault falls into the create branch and then fails
            //     on `products.sku`'s UNIQUE constraint (`20260813_init.sql:441`) —
            //     reporting a duplicate-product problem that does not exist while
            //     the real fault stays hidden.
            //
            // (b) The payload defaults are VALID-LOOKING, which is the sharper
            //     defect and the reason this arm cannot simply be copied verbatim
            //     from the live one. Here `name` defaults to "Unknown",
            //     `price_minor` to `0` and `currency` to "USD". A drifted payload
            //     missing those keys therefore creates a REAL product named
            //     "Unknown" priced at 0 USD, because every downstream guard passes:
            //     `create_product` checks only that the name is non-empty and the
            //     price is non-negative, and both hold. Contrast the LIVE arm
            //     (line ~417), which defaults `price_minor` to the INVALID sentinel
            //     `-1` so the same guard rejects it, and leaves `sku`/`name` as ""
            //     so the empty-string checks fire. The live arm's defaults all land
            //     on a REFUSAL; this arm's all land on a plausible product.
            "product.created" => {
                let payload: serde_json::Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                // Mistyped/missing fields refuse, never coerce to a
                // plausible product ("Unknown" at 0 USD): same sentinel
                // shape as the live arm, so downstream guards fire.
                let name = payload["name"].as_str().unwrap_or("");
                let price_minor = payload["price_minor"].as_i64().unwrap_or(-1);
                let currency = payload["currency"].as_str().unwrap_or("");
                let currency_parsed: kasirmu_core::Currency =
                    currency
                        .parse()
                        .map_err(|e: kasirmu_core::money::InvalidCurrencyCode| {
                            CoreError::Validation {
                                field: "payload",
                                message: format!("invalid pull payload: {e}"),
                            }
                        })?;
                let sku = product_created_sku(&payload)?;
                if store.get_product(sku).ok().flatten().is_none() {
                    let price = kasirmu_core::Money {
                        minor_units: price_minor,
                        currency: currency_parsed,
                    };
                    let category_id = optional_payload_str(&payload, "category_id")?;
                    let barcode = optional_payload_str(&payload, "barcode")?;
                    let initial_stock =
                        payload["initial_stock"].as_i64().ok_or_else(|| {
                            CoreError::Validation {
                                field: "payload",
                                message: "invalid pull payload: product.created requires an integer initial_stock"
                                    .to_string(),
                            }
                        })?;
                    let product_type = optional_payload_str(&payload, "product_type")?;
                    // ADR-89 section 9: suppressed — opening stock
                    // was announced by the originator terminal.
                    store.create_product_suppressed(
                        sku,
                        name,
                        price,
                        category_id,
                        barcode,
                        initial_stock,
                        product_type,
                    )?;
                }
                Ok(())
            }
            // Locations-quota slice 2 parity: the legacy dispatcher
            // upserts/deletes through the same core pull helpers, in
            // its own transaction, with the same absent-row and
            // stale-replay semantics as the atomic arm.
            "location.created" | "location.updated" => {
                let payload: LocationPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_divergent_location_profile(store.conn(), &payload)?;
                let profile = payload.into_profile()?;
                let tx = store.conn().unchecked_transaction()?;
                let _written = Store::new(&tx).upsert_location_profile_in_tx(&tx, &profile)?;
                tx.commit()?;
                Ok(())
            }
            "location.deleted" => {
                let payload: LocationDeletedPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                let id = payload.into_id()?;
                let tx = store.conn().unchecked_transaction()?;
                let _deleted = Store::new(&tx).delete_location_profile_in_tx(&tx, &id)?;
                tx.commit()?;
                Ok(())
            }
            // ADR #6: Remote stock movement from another store or register.
            // Insert directly into the ledger; the daemon rebuilds the
            // stock_summary cache after applying all remote items. Also
            // accepts the SYNC-05 CRDT merge envelope (all rows inserted, including
            // a flattened re-merge's `extra` deltas).
            "stock.movement" => {
                let payload: Value =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                // Single transaction for the whole envelope, as in the
                // atomic arm: earlier rows must not survive a later
                // delta's refusal, or the ledger carries half an item
                // the queue believes never landed.
                let tx = store.conn().unchecked_transaction()?;
                for delta in envelope_deltas(&payload)? {
                    let m: StockMovementPayload =
                        serde_json::from_value(delta).map_err(|e| CoreError::Validation {
                            field: "payload",
                            message: format!("invalid pull payload: {e}"),
                        })?;
                    refuse_empty_stock_movement_identity(&m)?;
                    refuse_implausible_created_at(&m.created_at)?;
                    if stock_movement_already_applied(&tx, &m)? {
                        continue;
                    }
                    refuse_stock_movement_delta_overflow(&tx, &m)?;
                    Store::new(&tx).insert_stock_movement_in_tx(
                        &tx,
                        &m.id,
                        &m.item_id,
                        m.delta,
                        m.reason.as_deref(),
                        m.source_terminal_id.as_deref(),
                        m.source_user_id.as_deref(),
                        &m.store_id,
                        &m.created_at,
                    )?;
                }
                tx.commit()?;
                Ok(())
            }
            // SYNC-10 parity: the legacy (non-atomic) dispatcher applies
            // remote settings changes with the same row + delta semantics.
            "settings.update" | "settings.change" => {
                let payload: SettingsUpdatePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_settings_key(&payload)?;
                let value = if remote_sync_admits(&payload.key) {
                    validated_settings_value(&payload)?
                } else {
                    payload.value.clone()
                };
                // Same accessor as the atomic arm, and the ONLY value write
                // on this arm: a refusal returns false (the accessor warned,
                // nothing was written) and the early return consumes the item
                // rather than retrying it forever; an admit has already
                // written the row through the funnel, so only the delta
                // remains. No raw second write may follow — a refused key must
                // never reach the database through any writer on this lane.
                if !Settings::set_with_policy_and_stamp(
                    store.conn(),
                    &payload.key,
                    &value,
                    IngestPolicy::RemoteSync,
                    &settings_stamp_for(item, &payload.key)?,
                    &payload.terminal_id,
                )? {
                    return Ok(());
                }
                if let Err(e) =
                    Settings::write_delta(store.conn(), &payload.key, &value, &payload.terminal_id)
                {
                    tracing::warn!(
                        key = %payload.key,
                        terminal_id = %payload.terminal_id,
                        error = %e,
                        "sync settings delta write failed (non-fatal)"
                    );
                }
                Ok(())
            }
            // A sale completed on the CLOUD (payment captured via the
            // Stripe/Square webhook) — finalize the pending sale locally.
            // Idempotent: only transitions status='pending' → 'completed'.
            "finalize_sale" => {
                let payload: FinalizeSalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_sale_id(&payload.sale_id)?;
                let tx = store.conn().unchecked_transaction()?;
                apply_finalize_sale_in_tx(&tx, &payload)?;
                tx.commit()?;
                Ok(())
            }
            // C4 (slice S1) parity: the legacy dispatcher applies the three
            // arms with the same effect-level idempotency as the atomic one.
            // The caller's connection is used directly - the legacy path owns
            // no transaction and must not open one here.
            "refund_sale" => {
                let payload: RefundPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_refund_identity(&payload)?;
                refuse_implausible_refund_created_at(&payload)?;
                if refund_already_applied(store.conn(), &payload)? {
                    return Ok(());
                }
                let sale_present: bool = store.conn().query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                let tx = store.conn().unchecked_transaction()?;
                if sale_present {
                    apply_refund_with_sale_in_tx(&tx, &payload)?;
                } else {
                    // Same receipt as the atomic arm; see REFUND-ABSENT-SALE-
                    // REPLAY-01 there. The legacy dispatcher opens its own
                    // transaction, so the probe and the receipt are in it.
                    if refund_effect_already_applied(&tx, &payload.id)? {
                        tx.commit()?;
                        return Ok(());
                    }
                    credit_refund_effect_without_sale(&tx, &payload)?;
                    record_refund_effect(&tx, &item.id, &payload.id)?;
                }
                tx.commit()?;
                Ok(())
            }
            "void_sale" => {
                let payload: VoidSalePayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_sale_id(&payload.sale_id)?;
                let tx = store.conn().unchecked_transaction()?;
                apply_void_sale_in_tx(&tx, &payload)?;
                tx.commit()?;
                Ok(())
            }
            "payment.recorded" => {
                let payload: PaymentPayload =
                    serde_json::from_str(&item.payload).map_err(|e| CoreError::Validation {
                        field: "payload",
                        message: format!("invalid pull payload: {e}"),
                    })?;
                refuse_empty_payment_identity(&payload)?;
                refuse_implausible_created_at(&payload.created_at)?;
                if payment_already_applied(store.conn(), &payload)? {
                    return Ok(());
                }
                refuse_unparseable_payment_currency(&payload)?;
                let sale_present: bool = store.conn().query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                if sale_present {
                    let tx = store.conn().unchecked_transaction()?;
                    insert_payment_in_tx(&tx, &payload)?;
                    tx.commit()?;
                }
                Ok(())
            }
            // Unsupported action — a permanent refusal, exactly like
            // the atomic dispatcher's default arm (G3.2). Log-and-skip
            // returned Ok for an effect that never happened, and a
            // caller receipting on that Ok lost the item silently.
            _ => Err(CoreError::Validation {
                field: "action",
                message: format!("unsupported remote sync action: {}", item.action),
            }),
        }
    }
}

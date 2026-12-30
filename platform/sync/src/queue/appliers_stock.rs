//! Stock appliers: the `stock.adjusted` / `stock.movement` delta arms, the
//! complete-sale line deduction, and the stock-movement idempotency probe,
//! split out of `appliers.rs` (2026-12-25, per-file size budget).
//! Behaviour-preserving move only. Each applier assumes it is already inside
//! the caller transaction and must never commit.

use foundation::identity::classify_identity;
use kasirmu_core::db::Store;
use kasirmu_core::error::CoreError;
use rusqlite::OptionalExtension;

use super::appliers_payloads::{StockAdjustmentPayload, StockMovementPayload};
use super::appliers_validation::refuse_empty_identity;

/// Apply one stock.adjusted delta inside the caller's transaction.
///
/// A delta that names a location_id routes through the canonical
/// per-location writer adjust_stock_at_location_with_reason_suppressed
/// (ADR-89 section 9 origin gating: sync-applied stock never captures a
/// webhook event), which upserts
/// stock_summary at the composite (item_id, location_id) key and recomputes
/// the legacy inventory aggregate as the SUM over per-location rows - never
/// an aggregate stamp (ADR-19 s3.1, the writer the store-level contract
/// test proves correct).
///
/// A delta WITHOUT a location keeps the pre-ADR-19 target (the canonical
/// default location) and picks the writer by install shape:
///
/// - no stock_summary rows for the product (legacy single-location
///   install): adjust_stock_in_tx_suppressed - its aggregate stamp is consistent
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
        // Suppressed (ADR-89 section 9): a replicated delta must
        // never re-announce the originator's stock change.
        Store::new(tx).adjust_stock_at_location_with_reason_suppressed(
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
            .adjust_stock_in_tx_suppressed(tx, sku, delta)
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

/// Refuse a stock movement whose identity fields are not clean
/// producer-minted identities.
///
/// The producer always mints `id`/`item_id`/`store_id`, so an empty one
/// is payload drift. An empty `id` is worse than malformed:
/// `remote_effect_key` keys the receipt on it, so every empty-id
/// movement shares the effect key `stock_movement:` and the SECOND
/// distinct movement is suppressed as an already-applied redelivery —
/// its delta silently lost (measured 2026-12-25: the first empty-id
/// movement applied `Ok(true)`). Permanent Validation, before any
/// ledger row or receipt is written.
///
/// The classification is the strict foundation identity seam
/// (`classify_identity`): these are minted row identities, never
/// spaced values, so interior whitespace or a control character is
/// the same drift as the blank and padded spellings -- it names a
/// movement, product, or store no producer minted. The field and
/// message are unchanged for every fault.
pub(super) fn refuse_empty_stock_movement_identity(
    payload: &StockMovementPayload,
) -> Result<(), CoreError> {
    for (field, value) in [
        ("id", payload.id.as_str()),
        ("item_id", payload.item_id.as_str()),
        ("store_id", payload.store_id.as_str()),
    ] {
        // Padded is the same drift as empty: ` mov-1 ` probes as a
        // movement this terminal never applied, so the delta lands
        // under an identity no redelivery of the real movement will
        // ever match -- applied twice, receipted both times.
        if classify_identity(value).is_err() {
            return Err(CoreError::Validation {
                field: "payload",
                message: format!(
                    "invalid pull payload: stock.movement requires a non-empty, \
                     unpadded {field}"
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

//! Sale/payment appliers: finalize/void, payment insertion, the
//! already-applied and completed-here probes, and the conflicting-redelivery
//! gates, split out of `appliers.rs` (2026-12-25, per-file size budget).
//! Behaviour-preserving move only. Each applier assumes it is already inside
//! the caller transaction and must never commit.

use kasirmu_core::db::Store;
use kasirmu_core::error::CoreError;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;
use rusqlite::OptionalExtension;
use serde_json::Value;

use super::appliers_envelope::envelope_deltas;
use super::appliers_payloads::{
    FinalizeSalePayload, LocationPayload, PaymentPayload, RefundPayload, SalePayload,
    StockMovementPayload, VoidSalePayload,
};
use super::appliers_refund::refund_already_applied;
use super::appliers_stock::stock_movement_already_applied;
use super::appliers_validation::{normalised_currency, parse_pull_currency};
use super::{optional_payload_str, product_created_sku};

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
/// The gateway reference/status compare the same way when BOTH
/// sides carry them: a redelivery claiming the tender failed (or
/// naming another gateway transaction) under the minted id must not
/// be receipt-suppressed while the first row reads as settled
/// money. Absent on either side is not divergence — the producer
/// sends the split's raw status, possibly absent, while a locally
/// minted row stores the derived effective status, and legacy
/// payloads omit the gateway fields entirely.
pub(super) fn payment_already_applied(
    conn: &rusqlite::Connection,
    payload: &PaymentPayload,
) -> Result<bool, CoreError> {
    type PaymentRow = (
        String,
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let select = "SELECT sale_id, method, amount_minor, currency, idempotency_key, \
                         gateway_reference, gateway_status \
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
                        row.get(5)?,
                        row.get(6)?,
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
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .optional()?,
    };
    match row {
        None => Ok(false),
        Some((
            sale_id,
            method,
            amount_minor,
            currency,
            idempotency_key,
            gateway_reference,
            gateway_status,
        )) if sale_id == payload.sale_id
            && amount_minor == payload.amount_minor
            && normalised_currency(&currency) == normalised_currency(&payload.currency)
            && method.trim().eq_ignore_ascii_case(payload.method.trim())
            && match (&idempotency_key, &payload.idempotency_key) {
                (Some(stored), Some(sent)) => stored == sent,
                _ => true,
            }
            && match (&gateway_reference, &payload.gateway_reference) {
                (Some(stored), Some(sent)) => stored == sent,
                _ => true,
            }
            && match (&gateway_status, &payload.gateway_status) {
                (Some(stored), Some(sent)) => stored.trim().eq_ignore_ascii_case(sent.trim()),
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

/// Compare two producer stamps as instants when both parse (RFC 3339
/// or the SQLite naive shape, read as UTC — the shapes
/// `stamp_is_newer` in kasirmu-core accepts), else as strings.
fn location_stamp_cmp(sent: &str, stored: &str) -> std::cmp::Ordering {
    fn parse(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
        chrono::DateTime::parse_from_rfc3339(raw)
            .map(|d| d.with_timezone(&chrono::Utc))
            .ok()
            .or_else(|| {
                ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"]
                    .iter()
                    .find_map(|fmt| chrono::NaiveDateTime::parse_from_str(raw, fmt).ok())
                    .map(|d| d.and_utc())
            })
    }
    match (parse(sent), parse(stored)) {
        (Some(sent), Some(stored)) => sent.cmp(&stored),
        _ => sent.cmp(stored),
    }
}

/// Refuse a `location.created` / `location.updated` whose profile
/// diverges from the row its id already landed — the catalog cell
/// one family over from `product.created`. The receipt
/// (`location:<id>:create`) proves a create landed, not that THIS
/// delivery describes the same location: two terminals that
/// created the id independently each keep their own currency/tax
/// identity while the second create is receipt-suppressed (or, on
/// the legacy mirror / a first delivery against a locally created
/// row, silently keep-first in the upsert's monotonic guard). The
/// update verb shares the arm and the hazard: a same-version
/// differing update keep-firsts in that same guard, and a
/// differing-incarnation update stamped newer overwrites the
/// landed profile wholesale, so both verbs compare on these terms
/// before the upsert decides.
///
/// Divergence is content (name/address/tax_id/currency/timezone;
/// never `is_primary`, which describes the origin terminal) under
/// either a different `created_at` incarnation or the SAME
/// `updated_at` version stamp as the stored row. A same-incarnation
/// delivery stamped older than the row is a stale replay from
/// before a `location.updated` and stays benign, as does a newer
/// one (the update channel owns it; the primary re-enqueue shape
/// re-sends the stored profile under the create action). An absent
/// row is the arm's upsert, and a blank/padded id is the arm's
/// identity refusal — both left alone here.
pub(super) fn refuse_divergent_location_profile(
    conn: &rusqlite::Connection,
    payload: &LocationPayload,
) -> Result<(), CoreError> {
    if payload.id.trim().is_empty() || payload.id.trim() != payload.id {
        return Ok(());
    }
    type LocationRow = (String, String, String, String, String, String, String);
    let existing: Option<LocationRow> = conn
        .query_row(
            "SELECT name, address, tax_id, currency, timezone, created_at, updated_at \
             FROM locations WHERE id = ?1",
            rusqlite::params![payload.id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            },
        )
        .optional()?;
    let Some((name, address, tax_id, currency, timezone, created_at, updated_at)) = existing else {
        return Ok(());
    };
    let same_content = name == payload.name
        && address == payload.address
        && tax_id == payload.tax_id
        && normalised_currency(&currency) == normalised_currency(&payload.currency)
        && timezone == payload.timezone;
    if same_content {
        return Ok(());
    }
    let different_incarnation =
        location_stamp_cmp(&payload.created_at, &created_at) != std::cmp::Ordering::Equal;
    let same_version =
        location_stamp_cmp(&payload.updated_at, &updated_at) == std::cmp::Ordering::Equal;
    if different_incarnation || same_version {
        Err(CoreError::Conflict {
            entity: "location",
            field: "id",
        })
    } else {
        Ok(())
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
/// payment.recorded consumed while its sale was absent is the
/// money twin: receipted, no payments row. Once the sale lands, a
/// redelivery is still owed (absent row + present sale) and this
/// returns true; while the sale is absent the receipt suppresses.
///
/// refund_sale consumed while its sale was absent is the split
/// twin: the stock credit landed and was receipted, but the
/// refunds row and its loyalty/spend/audit half could not (the FK
/// forbids the row). Once the sale lands, a redelivery is still
/// owed that half (absent row + present sale) and this returns
/// true; the sale-present arm reads the same receipt to skip the
/// stock credit it would otherwise repeat. While the sale is
/// absent the receipt suppresses as before.
///
/// `product.created` is the catalog cell: the receipt
/// (`product:<sku>:create`) proves a create landed, so a same-SKU
/// redelivery describing a DIFFERENT product (two terminals created
/// the SKU independently) compares against the stored row with the
/// same predicate `create_product_if_absent_with_tx` uses, and
/// Conflicts instead of being receipt-suppressed while each terminal
/// keeps selling at its own price. An absent row (deleted since)
/// stays suppressed -- the recreate hazard pinned in the queue
/// tests -- and an identical redelivery stays a benign skip. Only
/// receipted deliveries compare: a first delivery runs the arm,
/// which owns validation and the same comparison.
///
/// `location.created` is the same catalog cell as
/// `product.created` (see `refuse_divergent_location_profile`): a
/// receipted create describing a different incarnation, or the
/// stored version with different content, Conflicts instead of
/// being suppressed while each terminal keeps its own profile.
/// `location.updated` names no effect key, so its only receipt is
/// the delivery's own item id; a divergent redelivery under that
/// id compares on the same terms instead of hiding behind it.
///
/// `customer.erased` is the owed cell, twin of the absent-sale
/// payment/refund cells: a tombstone consumed while this terminal
/// had no such customer row receipted as already satisfied, but
/// the scrub never landed here. If the row has since arrived
/// carrying the person's identity, the receipt would suppress the
/// redelivery and the identity would stay despite the erasure, so
/// this returns `true` and the arm scrubs despite the receipt.
/// The row proves whether the effect is present: no `erased_at`,
/// or identity fields back on a tombstone (the scrub set
/// `erase_customer_in_tx` clears), means still owed; a scrubbed
/// tombstone and a still-absent row stay benign skips, and a
/// differently-stamped redelivery keeps the original stamp.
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
                && !refund_already_applied(conn, &payload)?
                && already_receipted
            {
                // The owed twin of payment.recorded below, split in
                // two: a refund consumed while its sale was absent
                // credited stock and wrote the effect receipt, but
                // no refunds row (the FK forbids it) and none of the
                // loyalty/spend/audit half that hangs off the row.
                // If the sale has since landed, the absent row plus
                // the present sale prove that half is still owed, so
                // the arm runs despite the receipt instead of the
                // money row being suppressed forever (reports kept
                // the sale whole and the over-refund cap never
                // counted the refund). The arm itself skips the
                // stock credit the receipt already paid for. While
                // the sale is still absent there is nothing more to
                // land and the receipt suppresses as before.
                let sale_present: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                return Ok(sale_present);
            }
            Ok(false)
        }
        "payment.recorded" => {
            if let Ok(payload) = serde_json::from_str::<PaymentPayload>(&item.payload)
                && !payload.id.trim().is_empty()
                && !payment_already_applied(conn, &payload)?
                && already_receipted
            {
                // The owed twin of finalize/void below: a tender
                // consumed while its sale was absent wrote the
                // effect receipt but no payments row (the FK forbids
                // it). If the sale has since landed, the absent row
                // plus the present sale prove the tender is still
                // owed, so the arm runs despite the receipt instead
                // of the money being suppressed forever. While the
                // sale is still absent there is nothing to land and
                // the receipt suppresses as before.
                let sale_present: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM sales WHERE id = ?1)",
                    rusqlite::params![payload.sale_id],
                    |row| row.get(0),
                )?;
                return Ok(sale_present);
            }
            Ok(false)
        }
        "product.created" if already_receipted => {
            let Ok(payload) = serde_json::from_str::<Value>(&item.payload) else {
                return Ok(false);
            };
            let Ok(sku) = product_created_sku(&payload) else {
                return Ok(false);
            };
            // Field extraction mirrors the arm exactly, sentinels
            // included: a redelivery missing name/price/currency
            // describes a different product than any landed row and
            // Conflicts below. A present-but-malformed optional field
            // is payload drift the arm would refuse; with a receipt
            // standing the arm never runs, so the refusal surfaces
            // here instead of being suppressed with the delivery.
            let name = payload["name"].as_str().unwrap_or("");
            let price_minor = payload["price_minor"].as_i64().unwrap_or(-1);
            let currency = normalised_currency(payload["currency"].as_str().unwrap_or(""));
            let category_id = optional_payload_str(&payload, "category_id")?;
            let barcode = optional_payload_str(&payload, "barcode")?;
            let product_type = optional_payload_str(&payload, "product_type")?;
            type ProductRow = (String, i64, String, Option<String>, Option<String>, String);
            let existing: Option<ProductRow> = conn
                .query_row(
                    "SELECT name, price_minor, currency, category_id, barcode, product_type                      FROM products WHERE sku = ?1",
                    rusqlite::params![sku],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get(1)?,
                            row.get(2)?,
                            row.get(3)?,
                            row.get(4)?,
                            row.get(5)?,
                        ))
                    },
                )
                .optional()?;
            match existing {
                None => Ok(false),
                Some((
                    existing_name,
                    existing_price,
                    existing_currency,
                    existing_category,
                    existing_barcode,
                    existing_type,
                )) if existing_name == name.trim()
                    && existing_price == price_minor
                    && normalised_currency(&existing_currency) == currency
                    && existing_category.as_deref() == category_id
                    && existing_barcode.as_deref() == barcode
                    && product_type.is_none_or(|sent| existing_type == sent) =>
                {
                    Ok(false)
                }
                Some(_) => Err(CoreError::Conflict {
                    entity: "product",
                    field: "sku",
                }),
            }
        }
        "customer.erased" if already_receipted => {
            let Ok(payload) = serde_json::from_str::<Value>(&item.payload) else {
                return Ok(false);
            };
            let Some(customer_id) = payload["customer_id"]
                .as_str()
                .filter(|id| !id.trim().is_empty() && id.trim() == *id)
            else {
                return Ok(false);
            };
            let scrub_owed: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM customers WHERE id = ?1 \
                 AND (erased_at IS NULL OR name <> 'Erased customer' \
                      OR email IS NOT NULL OR phone IS NOT NULL OR notes <> '' \
                      OR credit_limit_minor IS NOT NULL OR loyalty_points <> 0))",
                rusqlite::params![customer_id],
                |row| row.get(0),
            )?;
            Ok(scrub_owed)
        }
        "location.created" | "location.updated" if already_receipted => {
            if let Ok(payload) = serde_json::from_str::<LocationPayload>(&item.payload) {
                refuse_divergent_location_profile(conn, &payload)?;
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

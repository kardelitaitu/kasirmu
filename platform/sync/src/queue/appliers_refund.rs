//! Refund appliers: `refund_sale` with and without its sale, the refund
//! effect ledger, the loyalty/customer-spend reversals and the
//! already-applied probe, split out of `appliers.rs` (2026-12-25, per-file
//! size budget). Behaviour-preserving move only. Each applier assumes it is
//! already inside the caller transaction and must never commit.

use kasirmu_core::AuditEntry;
use kasirmu_core::db::Store;
use kasirmu_core::db::refunds::{CustomerSpendReversal, reverse_customer_spend_on_refund};
use kasirmu_core::error::CoreError;
use rusqlite::OptionalExtension;

use super::appliers_payloads::RefundPayload;
use super::appliers_validation::{
    normalised_currency, refuse_refund_line_currency_mismatch, validated_refund_currency,
};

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
/// is a benign already-applied. The LINES are content too: the stored
/// `refund_lines` rows exist to compare against (no payload hash
/// needed for this cell), so a same-header redelivery whose lines
/// credit a different SKU or claim different line money Conflicts
/// instead of being suppressed with the first credit standing.
/// Aggregation, not row equality (the complete_sale precedent):
/// reordered or re-split lines aggregating to the same
/// (sale_line_id, sku, currency) quantity and line money are the same
/// refund — `unit_minor` is derived from those two and is not
/// compared, and `location_id` is not stored on the row, so it cannot
/// be. An absent row (absent-sale consumption) compares nothing and
/// stays the payload-hash hazard pinned in the queue tests.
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
            // Header identical; the lines decide replay vs divergence.
            type LineKey = (String, String, String);
            let mut stored: std::collections::BTreeMap<LineKey, (i128, i128)> =
                std::collections::BTreeMap::new();
            let mut stmt = conn.prepare(
                "SELECT sale_line_id, sku, qty, line_minor, currency \
                 FROM refund_lines WHERE refund_id = ?1",
            )?;
            let stored_rows = stmt
                .query_map(rusqlite::params![payload.id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, i64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(stmt);
            for (sale_line_id, sku, qty, line_minor, currency) in stored_rows {
                let entry = stored
                    .entry((sale_line_id, sku, normalised_currency(&currency)))
                    .or_default();
                entry.0 += i128::from(qty);
                entry.1 += i128::from(line_minor);
            }
            let mut sent: std::collections::BTreeMap<LineKey, (i128, i128)> =
                std::collections::BTreeMap::new();
            for line in &payload.lines {
                let entry = sent
                    .entry((
                        line.sale_line_id.clone(),
                        line.sku.clone(),
                        normalised_currency(&line.currency),
                    ))
                    .or_default();
                entry.0 += i128::from(line.qty);
                entry.1 += i128::from(line.line_minor);
            }
            if stored == sent {
                Ok(true)
            } else {
                Err(CoreError::Conflict {
                    entity: "refund",
                    field: "lines",
                })
            }
        }
        Some(_) => Err(CoreError::Conflict {
            entity: "refund",
            field: "total_minor",
        }),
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
        // Prior claimed line value rides the same read: the ceiling
        // below is cumulative, so it needs what earlier refunds of
        // this line already claimed in this currency (spelling
        // variants are the same money, as in the header SUM above).
        // Both reads fail CLOSED like the money cap.
        let (already, prior_claimed): (i64, i64) = tx.query_row(
            "SELECT COALESCE(SUM(rl.qty), 0),
                    COALESCE(SUM(CASE WHEN rl.qty > 0 AND UPPER(TRIM(rl.currency)) = ?3
                                      THEN rl.line_minor ELSE 0 END), 0)
             FROM refund_lines rl
             JOIN refunds r ON r.id = rl.refund_id
             WHERE r.sale_id = ?1 AND rl.sale_line_id = ?2",
            rusqlite::params![payload.sale_id, sale_line_id, refund_currency_code],
            |row| Ok((row.get(0)?, row.get(1)?)),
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
        // was inserted verbatim (measured 2026-12-25). The ceiling is
        // the originator's shared helper, cumulative arm included: the
        // +1 minor unit of rounding tolerance belongs to the whole
        // refund sequence, so split refunds cannot harvest it once per
        // split while their header totals stay under the sale cap
        // (measured 2026-12-29: ten one-unit splits of a 1000/10 line
        // claiming 101 each booked 1010 of line value).
        let claimed = claimed_value.get(sale_line_id).copied().unwrap_or(0);
        let ceiling = foundation::money::refund_line_claim_ceiling(
            sold_line_minor,
            sold_qty,
            *requested,
            prior_claimed,
        );
        if i128::from(claimed) > ceiling.max(0) {
            return Err(CoreError::Validation {
                field: "refund_line.line_minor",
                message: format!(
                    "refund line total {claimed} exceeds the {ceiling} minor units refundable for sale line {sale_line_id} (line booked {sold_line_minor}, {sold_qty} units sold, {requested} refunded, {prior_claimed} already claimed)"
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

    // The owed landing: a refund first consumed while its sale was
    // absent already credited stock and recorded that effect under
    // `refund:<id>`; this sale-present run exists to land the row
    // half, so it must not credit the same units again (the legacy
    // dispatcher reached this arm on redelivery and measured stock
    // one unit high). A first sale-present delivery has no such
    // receipt — the atomic layer writes it after the arm, in the
    // same transaction — so it credits exactly as before. Every
    // validation the credit helper repeats (negative money,
    // currency, line qty) already ran above on this path, so
    // skipping the credit skips no refusal.
    if !refund_effect_already_applied(tx, &payload.id)? {
        credit_refund_effect_without_sale(tx, payload)?;
    }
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
    reverse_customer_spend_on_refund(
        tx,
        CustomerSpendReversal {
            customer_id,
            sale_id: &payload.sale_id,
            refund_id: &payload.id,
            refund_total_minor: payload.total_minor,
            sale_total_minor: sale_total,
            sale_base_total_minor: sale_base_total,
            at: &payload.created_at,
        },
    )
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
        // Suppressed (ADR-89 section 9): a replicated refund must
        // never re-announce the originator's stock change.
        store.adjust_stock_at_location_with_reason_suppressed(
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

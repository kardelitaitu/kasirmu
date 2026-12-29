//! Sale serving layer for the cloud Postgres replica.
//!
//! Owns the sale header + line insert (one transaction), the idempotency
//! claim/release pair, the unguarded-record path, and the read/status-update
//! functions the REST surface dispatches to when a PG pool is configured.
//!
//! Main functions: [`create_sale`], [`materialize_sale_tx`],
//! [`materialize_refund_tx`], [`claim_sale_idempotency`],
//! [`release_sale_idempotency`], [`record_unguarded_sale`], [`get_sale`],
//! [`update_sale_status`].
//!
//! ARCH-01 slice 2 (ADR-69 D4, ADR-79): the sale insert body lives in
//! [`materialize_sale_tx`], which takes the CALLER's transaction, so the
//! REST door ([`create_sale`], own transaction) and the future cloud
//! drain (slice 3, inside the push transaction) share one money/line
//! implementation. [`materialize_refund_tx`] is the same shape for the
//! refund insert. Neither is wired into the sync push yet — dispatch is
//! slice 3, post-freeze; this slice is a behaviour-preserving extraction
//! plus the unwired refund materializer.
//!
//! Invariant: every statement runs inside one transaction that has already
//! set `oz.tenant_id` LOCAL, exactly like the rest of the `pg` module.

use std::collections::HashMap;

use deadpool_postgres::Pool;

use kasirmu_core::{Currency, Money, Refund, Sale, SaleLine, SaleStatus};

use super::PgError;
use super::helpers::{currency_str, now_rfc3339};

/// The four product columns a sale line freezes at write time:
/// `(cost_minor, product_id, product_name, category_id)`.
///
/// All four are `Option` because a line whose sku has no product row is still
/// written, with all four NULL — the pre-existing behaviour of the per-line
/// lookup, which the batched lookup keeps byte-for-byte.
type FrozenProduct = (Option<i64>, Option<String>, Option<String>, Option<String>);

/// Persist a sale header + lines in one transaction, mirroring the SQLite
/// `Store::create_sale` (including the same negative-value rejections and
/// the frozen `cost_minor` snapshot on each line). The per-line cost freeze
/// looks the product up within `tenant_id` (SKUs are unique per tenant) —
/// ALL of a sale's skus in a single `sku = ANY($2)` query, never one query
/// per line (debt O-H11).
pub async fn create_sale(pool: &Pool, tenant_id: &str, sale: &Sale) -> Result<(), PgError> {
    // Validation runs BEFORE the pool is touched (pinned by
    // `sales_tests.rs`: a refused payload never reaches a connection).
    // `materialize_sale_tx` re-runs the same checks for callers that
    // arrive with a transaction already open.
    validate_sale_materialization(sale)?;

    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    materialize_sale_tx(&tx, tenant_id, sale).await?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(())
}

/// The pre-write refusals every sale materialization shares, whichever
/// door it arrives through: REST ([`create_sale`]) or the ARCH-01 drain.
fn validate_sale_materialization(sale: &Sale) -> Result<(), PgError> {
    for line in &sale.lines {
        if line.qty <= 0 {
            return Err(PgError::Validation(format!(
                "sale line quantity must be positive, got {}",
                line.qty
            )));
        }
        // The unit price needs its own sign check: line_total/tax below
        // can both be non-negative while unit_minor is stored negative
        // (sale_lines has no CHECK on it in either engine), and a
        // negative per-unit price is a price no till could charge.
        // The refund materializer refuses the same shape on its lines.
        if line.unit_price.minor_units < 0 {
            return Err(PgError::Validation(
                "sale line unit price must be non-negative".into(),
            ));
        }
        if line.line_total.minor_units < 0 {
            return Err(PgError::Validation(
                "sale line total must be non-negative".into(),
            ));
        }
        if line.tax_amount.minor_units < 0 {
            return Err(PgError::Validation(
                "sale line tax must be non-negative".into(),
            ));
        }
    }
    if sale.total.minor_units < 0 || sale.subtotal.minor_units < 0 || sale.tax_total.minor_units < 0
    {
        return Err(PgError::Validation(
            "sale totals must be non-negative".into(),
        ));
    }
    if let Some(tendered) = sale.tendered_minor
        && tendered < 0
    {
        return Err(PgError::Validation(
            "tendered amount must be non-negative".into(),
        ));
    }

    // NEGATIVE-CHARGE-UNDERCHARGE-01, cloud half (round 67). `sale.total` is
    // computed as `lines + tip + service` on the way in, so a negative tip or
    // service charge is a discount no cashier granted — the customer is asked
    // for less and the stored total agrees with the discount. The local ledger
    // refuses this at EVERY settlement door via `validate_sale_charges`
    // (crates/kasirmu-core/src/db/sales_checkout.rs:323,
    // sales_lifecycle.rs:246); this writer used to accept it, so a direct cloud
    // client could book a sale no till could produce and reconciliation would
    // trust the row. Share the rule rather than restating it — a copy is what
    // drifts.
    kasirmu_core::validate_sale_charges(sale).map_err(|e| PgError::Validation(e.to_string()))?;

    // Unlike money must never be relabelled. The header row stores ONE
    // currency code (`sale.currency`) beside minor units taken from
    // `total`/`subtotal`/`tax_total`, and each line row stores the
    // unit-price code beside `line_total`/`tax_amount` units — so a
    // `Money` denominated in another currency would be persisted as if
    // its units were sale-currency units, and every report summing the
    // row would trust the relabelled amount. The refund materializer
    // below already refuses the same shape; a sale no local door could
    // produce (the REST cart is single-currency by construction) must
    // refuse here too, before any row is written.
    let header_money = [
        ("total", &sale.total),
        ("subtotal", &sale.subtotal),
        ("tax_total", &sale.tax_total),
    ];
    for (field, money) in header_money {
        if money.currency != sale.currency {
            return Err(PgError::Validation(format!(
                "sale {field} currency must match the sale currency"
            )));
        }
    }
    for line in &sale.lines {
        let line_money = [
            ("unit_price", &line.unit_price),
            ("line_total", &line.line_total),
            ("tax_amount", &line.tax_amount),
        ];
        for (field, money) in line_money {
            if money.currency != sale.currency {
                return Err(PgError::Validation(format!(
                    "sale line {field} currency must match the sale currency"
                )));
            }
        }
    }
    Ok(())
}

/// Materialize one sale (header + lines) inside the CALLER's transaction.
///
/// ARCH-01 slice 2: this is the former body of [`create_sale`], extracted
/// unchanged so the cloud drain (slice 3) can write the sale inside the
/// push transaction — queue row and revenue rows commit or roll back
/// together (ADR-69 D1/D4). The caller owns commit/rollback and, for the
/// drain, the per-item SAVEPOINT that isolates a refused item from its
/// batch. This function never commits.
///
/// RLS: sets `oz.tenant_id` LOCAL on the caller's transaction, exactly as
/// the REST door always did. Re-setting the same tenant inside a drain
/// transaction that already scoped itself is a no-op; a caller can never
/// materialize under a tenant other than the one it names here, because
/// every row below binds `tenant_id` explicitly beside the GUC.
pub async fn materialize_sale_tx(
    tx: &tokio_postgres::Transaction<'_>,
    tenant_id: &str,
    sale: &Sale,
) -> Result<(), PgError> {
    validate_sale_materialization(sale)?;

    // RLS: scope this transaction to the tenant (LOCAL, auto-resets on commit).
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let cur_str = currency_str(&sale.currency)?;
    let status_str = sale.status.as_stored_str();
    tx.execute(
        // CUR-02 cloud gap: the tender metadata (base currency/total/rate)
        // and tip/service amounts must be written here — `get_sale` below
        // already reads all five columns, so omitting them made every
        // cloud-side sale show NULL tender info and lost the tip/service
        // amounts for reconciliation.
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, tendered_minor,
                            discount_percent, discount_label, user_id, created_at, updated_at,
                            subtotal_minor, tax_total_minor, customer_id, version, tenant_id,
                            base_currency, base_total_minor, tender_rate_millionths,
                            tip_minor, service_charge_minor)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, 1, $16,
                 $17, $18, $19, $20, $21)",
        &[
            &sale.id,
            &sale.total.minor_units,
            &cur_str,
            &sale.line_count,
            &status_str,
            &sale.payment_method,
            &sale.tendered_minor,
            &sale.discount_percent,
            &sale.discount_label,
            &sale.user_id,
            &sale.created_at,
            &sale.updated_at,
            &sale.subtotal.minor_units,
            &sale.tax_total.minor_units,
            &sale.customer_id,
            &tenant_id,
            &sale.base_currency,
            &sale.base_total_minor,
            &sale.tender_rate_millionths,
            &sale.tip_minor,
            &sale.service_charge_minor,
        ],
    )
    .await
    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    // O-H11: resolve EVERY line's product in ONE round trip, before the loop.
    // The loop below used to issue one `SELECT … FROM products WHERE tenant_id =
    // $1 AND sku = $2` per line INSIDE this transaction, so a 30-line receipt
    // made 30 round trips while holding the pooled connection and the header
    // row's locks. One `sku = ANY($2)` covers the whole receipt; the loop then
    // does a HashMap lookup.
    //
    // Cost/identity are frozen because: ADR #36 reporting wants the cost at
    // write time, and REP-05 wants the product identity — renaming a product,
    // moving it between categories, or reusing a deleted sku must never relabel
    // historical revenue in the email reports.
    //
    // Empty-line sales issue no query at all: an empty `ANY('{}')` binds a NULL
    // element on the wire (the driver has no element type to encode), which is
    // not the same thing as matching nothing.
    //
    // Tenant scoping is unchanged: `tenant_id = $1` is still an explicit
    // predicate beside the RLS GUC set above, so the batch can only ever see
    // this tenant's products however many SKUs it names.
    let mut products: HashMap<String, FrozenProduct> = HashMap::new();
    if !sale.lines.is_empty() {
        let skus: Vec<String> = sale.lines.iter().map(|l| l.sku.clone()).collect();
        let rows = tx
            .query(
                "SELECT sku, cost_minor, id, name, category_id FROM products \
                  WHERE tenant_id = $1 AND sku = ANY($2::text[])",
                &[&tenant_id, &skus],
            )
            .await
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
        for r in rows {
            // A duplicate sku cannot arrive twice: UNIQUE (tenant_id, sku) makes
            // the batch return at most one row per key, exactly as the old
            // per-line `query_opt` did.
            products.insert(
                r.get::<_, String>(0),
                (
                    Some(r.get::<_, i64>(1)).filter(|&v| v > 0),
                    r.get::<_, Option<String>>(2),
                    r.get::<_, Option<String>>(3),
                    r.get::<_, Option<String>>(4),
                ),
            );
        }
    }

    // Q5 parity with the SQLite `create_sale` ("If dish cost_minor is unset,
    // compute and snapshot BOM ingredient cost"): a recipe-composed product
    // carries no cost of its own, its cost lives in `product_recipes`. Without
    // this the cloud froze NULL for every composed dish while the local terminal
    // froze the ingredient sum, so the SAME sale reported different COGS and
    // gross profit depending on which layer wrote the row (measured: 4500 vs 0).
    // One batched query, never one per line (debt O-H11).
    if !products.is_empty() {
        let uncosted: Vec<String> = products
            .iter()
            .filter(|(_, (cost, ..))| cost.is_none())
            .map(|(sku, _)| sku.clone())
            .collect();
        if !uncosted.is_empty() {
            let rows = tx
                .query(
                    "SELECT p.sku, COALESCE(SUM(pr.quantity_required * ing.cost_minor), 0)::bigint \
                       FROM products p \
                       JOIN product_recipes pr ON pr.parent_product_id = p.id \
                       JOIN products ing ON ing.id = pr.ingredient_product_id \
                      WHERE p.tenant_id = $1 AND p.sku = ANY($2::text[]) \
                      GROUP BY p.sku",
                    &[&tenant_id, &uncosted],
                )
                .await
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
            for r in rows {
                let sku: String = r.get(0);
                let bom: i64 = r.get(1);
                // Same rule as the local writer: a BOM total of 0 is "no cost
                // known", so it stays NULL rather than becoming a frozen zero.
                if bom > 0
                    && let Some(entry) = products.get_mut(&sku)
                {
                    entry.0 = Some(bom);
                }
            }
        }
    }

    for line in &sale.lines {
        let line_cur = currency_str(&line.unit_price.currency)?;
        // The same values the per-line `query_opt(...).map(..).unwrap_or_default()`
        // produced: a sku with no product row was `None` there and is absent from
        // the map here, so `cloned` yields the IDENTICAL all-None tuple — the line
        // is still written (with NULL cost/id/name/category), never skipped and
        // never an error. A sku listed twice gets the same tuple on both lines,
        // exactly as the old repeated query did.
        let (cost_minor, product_id, product_name, category_id): FrozenProduct =
            products.get(&line.sku).cloned().unwrap_or_default();
        tx.execute(
            // tenant_id is written explicitly (not via column default) so
            // every line row lands in the caller's tenant — the header's
            // set_config scopes RLS, but the column default would still
            // stamp 'default' into the row itself.
            "INSERT INTO sale_lines (id, sale_id, tenant_id, sku, qty, unit_minor, line_minor, currency, line_position,
                                     tax_minor, tax_rate_id, tax_breakdown_json,
                                     serial_number, course, modifiers_json, cost_minor,
                                     product_id, product_name, category_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)",
            &[
                &line.id,
                // Header id, never line.sale_id (caller claim): a line
                // filed under a foreign sale evades own refund bounds
                // and mints foreign refundable qty (core twin fadc90ec4).
                &sale.id,
                &tenant_id,
                &line.sku,
                &line.qty,
                &line.unit_price.minor_units,
                &line.line_total.minor_units,
                &line_cur,
                &line.line_position,
                &line.tax_amount.minor_units,
                &line.tax_rate_id,
                &line.tax_breakdown_json,
                &line.serial_number,
                &line.course,
                &line.modifiers_json,
                &cost_minor,
                &product_id,
                &product_name,
                &category_id,
            ],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    }

    Ok(())
}

/// Materialize one refund (header + lines) inside the CALLER's transaction.
///
/// ARCH-01 slice 2: the refund counterpart of [`materialize_sale_tx`],
/// mirroring the SQLite writer's persist step (`db/refunds.rs` step 1:
/// same columns, header currency canonical on every line) so the drain
/// (slice 3) can route `refund_sale`/`void_sale` through one PG insert.
/// Unwired until then; no existing door calls this, so no behaviour
/// changes in this slice. Stock credit, loyalty reversal and the outbox
/// row stay with the local SQLite door that produced the refund — the
/// cloud materializer only lands the revenue rows the reports net.
///
/// Tenant attribution is the caller's `tenant_id`, bound explicitly on
/// the header beside the RLS GUC, never read back from the sale row:
/// the drain's tenant is the authenticated push tenant (ADR-69 D5).
///
/// Refund-before-sale (ADR-79 D-C): `refunds.sale_id` references
/// `sales(id)`, so a refund whose sale has not materialized yet fails
/// here with a `PgError::Db` foreign-key error and writes nothing. That
/// failure is the retryable signal slice 3's dispatch classifies — it
/// must not be pre-checked away (a SELECT-then-insert would race the
/// sale's own materialization) and must not be swallowed.
pub async fn materialize_refund_tx(
    tx: &tokio_postgres::Transaction<'_>,
    tenant_id: &str,
    refund: &Refund,
) -> Result<(), PgError> {
    if refund.total.minor_units < 0 {
        return Err(PgError::Validation(
            "refund total must be non-negative".into(),
        ));
    }
    // MONEY-BOUNDS parity with the SQLite refund door
    // (crates/kasirmu-core/src/db/refunds.rs): the sign checks alone
    // accepted a crafted i64::MAX total or line amount, which BIGINT
    // stores happily and every aggregate netting the row then sums.
    // The local ledger refuses each figure above MAX_MINOR_UNITS, so
    // the cloud materializer refuses the same payloads; the checked
    // fold keeps a many-line refund from wrapping its line sum into a
    // small number. Refusal, never saturation.
    if !refund.total.within_ceiling() {
        return Err(PgError::Validation(format!(
            "refund total {} exceeds the maximum of {} minor units",
            refund.total.minor_units,
            foundation::money::MAX_MINOR_UNITS
        )));
    }
    let cur_str = currency_str(&refund.total.currency)?;
    for line in &refund.lines {
        if line.qty <= 0 {
            return Err(PgError::Validation(format!(
                "refund line quantity must be positive, got {}",
                line.qty
            )));
        }
        if line.unit_price.minor_units < 0 || line.line_total.minor_units < 0 {
            return Err(PgError::Validation(
                "refund line amounts must be non-negative".into(),
            ));
        }
        if !line.unit_price.within_ceiling() || !line.line_total.within_ceiling() {
            return Err(PgError::Validation(format!(
                "refund line amounts exceed the maximum of {} minor units",
                foundation::money::MAX_MINOR_UNITS
            )));
        }
        // The SQLite door validates line currencies equal the header and
        // stores the canonical header code; a mismatched line here is a
        // payload no local door could produce, so refuse it the same way.
        if currency_str(&line.unit_price.currency)? != cur_str
            || currency_str(&line.line_total.currency)? != cur_str
        {
            return Err(PgError::Validation(
                "refund line currency must match the refund currency".into(),
            ));
        }
    }

    refund
        .lines
        .iter()
        .try_fold(0_i64, |acc, line| {
            acc.checked_add(line.line_total.minor_units)
        })
        .ok_or_else(|| PgError::Validation("refund line totals overflow".into()))?;

    // RLS: scope this transaction to the tenant (LOCAL, auto-resets on commit).
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    tx.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at, tenant_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        &[
            &refund.id,
            &refund.sale_id,
            &refund.total.minor_units,
            &cur_str,
            &refund.reason,
            &refund.note,
            &refund.processed_by,
            &refund.created_at,
            &tenant_id,
        ],
    )
    .await
    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    for line in &refund.lines {
        tx.execute(
            "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
            &[
                &line.id,
                // Header id, never line.refund_id (caller claim): a
                // foreign-filed line escapes bounds joining via refunds
                // (core twin cd781689e).
                &refund.id,
                &line.sale_line_id,
                &line.sku,
                &line.qty,
                &line.unit_price.minor_units,
                &line.line_total.minor_units,
                &cur_str,
                &line.created_at,
            ],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    }

    Ok(())
}

/// Build a [`SaleLine`] from a Postgres row.
pub(super) fn pg_row_to_sale_line(row: &tokio_postgres::Row) -> Result<SaleLine, PgError> {
    let cur_str: String = row
        .try_get("currency")
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let currency = cur_str
        .parse::<Currency>()
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(SaleLine {
        id: row
            .try_get("id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        sale_id: row
            .try_get("sale_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        sku: row
            .try_get("sku")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        qty: row
            .try_get("qty")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        unit_price: Money {
            minor_units: row
                .try_get("unit_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        line_total: Money {
            minor_units: row
                .try_get("line_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        line_position: row
            .try_get("line_position")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        tax_amount: Money {
            minor_units: row
                .try_get("tax_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        tax_rate_id: row
            .try_get("tax_rate_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        tax_breakdown_json: row
            .try_get("tax_breakdown_json")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        serial_number: row
            .try_get("serial_number")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        course: row
            .try_get("course")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        modifiers_json: row
            .try_get("modifiers_json")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
    })
}

// ────────────────────── Sale idempotency guard ───────────────────

/// Verdict of a claim attempt on one (tenant_id, key) slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaleClaim {
    /// This request holds the slot for the sale id it supplied, so it must go
    /// on and write that sale.
    Held,
    /// An earlier request already holds the slot. The payload is the ORIGINAL
    /// sale id, which the caller reads back and returns as the receipt.
    Replay(String),
}

/// Claim (tenant_id, key) on behalf of sale_id, BEFORE any ledger write.
///
/// Insert-first, then read the row back: a concurrent loser's
/// ON CONFLICT (tenant_id, key) DO NOTHING waits on the winner's unique-index
/// entry, affects zero rows, and then SELECTs the WINNER's sale id. That is why
/// 23505 (unique_violation) never reaches PgError::Db here, and why exactly one
/// of two racing submits answers 201 while the other answers 200 with the same
/// sale body. The key is the client's opaque string, matched by exact equality
/// only; nothing here parses it, and a request with no usable key never calls
/// this function at all.
///
/// RLS: sale_idempotency is a covered table, so the pair runs inside one
/// transaction with set_config('oz.tenant_id', …, true) exactly like every
/// other tenant-scoped helper in this module — one tenant can neither resolve
/// nor block another tenant's slot.
pub async fn claim_sale_idempotency(
    pool: &Pool,
    tenant_id: &str,
    key: &str,
    sale_id: &str,
) -> Result<SaleClaim, PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let claimed = tx
        .execute(
            "INSERT INTO sale_idempotency (tenant_id, key, sale_id)
             VALUES ($1, $2, $3)
             ON CONFLICT (tenant_id, key) DO NOTHING",
            &[&tenant_id, &key, &sale_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let verdict = if claimed == 1 {
        SaleClaim::Held
    } else {
        match tx
            .query_opt(
                "SELECT sale_id FROM sale_idempotency WHERE tenant_id = $1 AND key = $2",
                &[&tenant_id, &key],
            )
            .await
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?
        {
            Some(row) => SaleClaim::Replay(row.get::<_, String>(0)),
            // A conflicting slot rolled back between the two statements leaves
            // nothing to replay; inventing a sale is not this function's call.
            None => return Err(PgError::Db("idempotency slot vanished mid-race".into())),
        }
    };
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(verdict)
}

/// Drop a slot this request held but could not turn into a sale.
///
/// Called when the create behind a Held claim failed: leaving the slot bound to
/// a sale id that was never written would make every later retry resolve to a
/// receipt with no sale behind it. The delete is narrowed to our own sale_id,
/// so a concurrent winner's slot is never touched.
pub async fn release_sale_idempotency(
    pool: &Pool,
    tenant_id: &str,
    key: &str,
    sale_id: &str,
) -> Result<(), PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute(
        "DELETE FROM sale_idempotency WHERE tenant_id = $1 AND key = $2 AND sale_id = $3",
        &[&tenant_id, &key, &sale_id],
    )
    .await
    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(())
}

/// Record an UNGUARDED sale — one whose request carried no usable key — as a
/// row with a NULL key.
///
/// NULL is distinct in a SQL unique index in both engines, so these rows can
/// never resolve or block a later request: an unbounded number of unguarded
/// sales per tenant stays legal, which is the whole point of the nullable
/// column. This is bookkeeping, never a guard, and its failure must not turn an
/// already-written sale into an error response.
pub async fn record_unguarded_sale(
    pool: &Pool,
    tenant_id: &str,
    sale_id: &str,
) -> Result<(), PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.execute(
        "INSERT INTO sale_idempotency (tenant_id, key, sale_id) VALUES ($1, NULL, $2)",
        &[&tenant_id, &sale_id],
    )
    .await
    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    Ok(())
}

/// Build a [`Sale`] header (no lines) plus its RAW stored status
/// from a Postgres row. Shared by [`get_sale`] and the ADR-87 D1
/// list/detail reads in `super::sales_list`, which serve the raw
/// string at the API boundary instead of the enum's fallback.
pub(super) fn sale_header_from_row(
    sale_row: &tokio_postgres::Row,
) -> Result<(Sale, String), PgError> {
    let cur_str: String = sale_row
        .try_get("currency")
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let currency = cur_str
        .parse::<Currency>()
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let status_str: String = sale_row
        .try_get("status")
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let sale = Sale {
        id: sale_row
            .try_get("id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        // sales.status has no CHECK constraint: a writer from a newer build can
        // store a value from_stored_str does not know. Keep serving the row —
        // failing the whole read over a label costs the sale — but Pending is
        // itself a legitimate stored value, so the fallback is ambiguous between
        // "genuinely pending" and "unmapped status", and the warning is how you
        // tell them apart.
        status: match SaleStatus::from_stored_str(&status_str) {
            Some(s) => s,
            None => {
                // id is TEXT PRIMARY KEY (20260813_init.pg.sql:1006), so this
                // re-read cannot fail.
                let row_id: String = sale_row.try_get("id").unwrap_or_default();
                tracing::warn!(
                    sale_id = %row_id,
                    raw = %status_str,
                    "unmapped sale status on sales row; falling back to Pending"
                );
                SaleStatus::Pending
            }
        },
        total: Money {
            minor_units: sale_row
                .try_get("total_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        line_count: sale_row
            .try_get("line_count")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        currency,
        payment_method: sale_row
            .try_get("payment_method")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        tendered_minor: sale_row
            .try_get("tendered_minor")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        discount_percent: sale_row
            .try_get::<_, i64>("discount_percent")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        discount_label: sale_row
            .try_get("discount_label")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        user_id: sale_row
            .try_get("user_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        created_at: sale_row
            .try_get("created_at")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        updated_at: sale_row
            .try_get("updated_at")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        lines: Vec::new(),
        subtotal: Money {
            minor_units: sale_row
                .try_get("subtotal_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        tax_total: Money {
            minor_units: sale_row
                .try_get("tax_total_minor")
                .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            currency,
        },
        customer_id: sale_row
            .try_get("customer_id")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        version: sale_row
            .try_get("version")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        // CUR-02: multi-currency tender fields (nullable — None for
        // single-currency sales, matching the migration defaults).
        base_currency: sale_row
            .try_get("base_currency")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        base_total_minor: sale_row
            .try_get("base_total_minor")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        tender_rate_millionths: sale_row
            .try_get("tender_rate_millionths")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        // CUR-02 charge fields: BIGINT NOT NULL DEFAULT 0 in PG
        // (20260813_init.pg.sql:1028) and INTEGER NOT NULL DEFAULT 0 in SQLite
        // (20260822_sale_charges.sql:5-6), so a failed read here is a type
        // drift, never a legitimate empty tip. Unlike the fallbacks above, 0 is
        // a real answer on a receipt that nothing downstream can tell apart
        // from a drifted read — the one swallow in this set that must fail the
        // read instead of serving a wrong number.
        tip_minor: sale_row
            .try_get("tip_minor")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
        service_charge_minor: sale_row
            .try_get("service_charge_minor")
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
    };
    Ok((sale, status_str))
}

/// Get a single sale by id, including line items.
pub async fn get_sale(pool: &Pool, tenant_id: &str, id: &str) -> Result<Option<Sale>, PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    // RLS: scope to the tenant (LOCAL setting — auto-resets on commit).
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let sale_row = tx
        .query_opt(
            "SELECT id, total_minor, currency, line_count, status, payment_method, tendered_minor,
                    discount_percent, discount_label, user_id, created_at, updated_at,
                    subtotal_minor, tax_total_minor, customer_id, version,
                    base_currency, base_total_minor, tender_rate_millionths,
                    tip_minor, service_charge_minor
             FROM sales WHERE id = $1 AND tenant_id = $2",
            &[&id, &tenant_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    let Some(sale_row) = sale_row else {
        return Ok(None);
    };
    let (mut sale, _raw_status) = sale_header_from_row(&sale_row)?;

    let line_rows = tx
        .query(
            "SELECT id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position,
                    tax_minor, tax_rate_id, tax_breakdown_json, serial_number, course, modifiers_json
             FROM sale_lines WHERE sale_id = $1 AND tenant_id = $2 ORDER BY line_position",
            &[&id, &tenant_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    for row in &line_rows {
        sale.lines.push(pg_row_to_sale_line(row)?);
    }

    let result = Ok(Some(sale));
    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    result
}

/// Transition a sale's status, validating the state machine first.
///
/// The UPDATE is a compare-and-swap (`WHERE id = $1 AND status = $2`) so
/// two concurrent transitions cannot both validate against the same stale
/// status and double-apply (the loser re-reads and reports the current
/// state).
pub async fn update_sale_status(
    pool: &Pool,
    tenant_id: &str,
    id: &str,
    to: SaleStatus,
) -> Result<Sale, PgError> {
    let mut client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let tx = client
        .transaction()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    // RLS: scope to the tenant (LOCAL setting — auto-resets on commit).
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant_id])
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let current_str: Option<String> = tx
        .query_opt(
            "SELECT status FROM sales WHERE id = $1 AND tenant_id = $2",
            &[&id, &tenant_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?
        .map(|r| r.get(0));
    let current_str = match current_str {
        Some(s) => s,
        None => return Err(PgError::NotFound),
    };

    let current = SaleStatus::from_stored_str(&current_str)
        .ok_or_else(|| PgError::Validation(format!("invalid stored status: {current_str}")))?;
    if !SaleStatus::can_transition_to(current, to) {
        return Err(PgError::Validation(format!(
            "cannot transition from {} to {}",
            current.as_stored_str(),
            to.as_stored_str()
        )));
    }

    let now = now_rfc3339();
    let updated = tx
        .execute(
            "UPDATE sales SET status = $1, updated_at = $2, version = version + 1 \
                 WHERE id = $3 AND status = $4 AND tenant_id = $5",
            &[&to.as_stored_str(), &now, &id, &current_str, &tenant_id],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;

    if updated == 0 {
        // Lost the race to a concurrent transition — re-read to report the
        // status we actually saw, rather than silently succeeding.
        let now_str: Option<String> = tx
            .query_opt(
                "SELECT status FROM sales WHERE id = $1 AND tenant_id = $2",
                &[&id, &tenant_id],
            )
            .await
            .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?
            .map(|r| r.get(0));
        return match now_str {
            None => Err(PgError::NotFound),
            Some(s) => Err(PgError::Validation(format!(
                "cannot transition from {s} to {}",
                to.as_stored_str()
            ))),
        };
    }

    tx.commit()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    match get_sale(pool, tenant_id, id).await? {
        Some(sale) => Ok(sale),
        None => Err(PgError::NotFound),
    }
}

#[cfg(test)]
#[path = "sales_tests.rs"]
mod tests;

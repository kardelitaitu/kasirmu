//! Shared list-query machinery for the ADR-87 D1 integration reads
//! (`GET /api/v1/sales`, `GET /api/v1/refunds`).
//!
//! Owns: query parsing (`since`/`until`/`status`/`limit`/`after`), the
//! opaque keyset cursor, the sale response DTO whose `status` is the
//! RAW stored string, the two list envelopes, and the SQLite arms of
//! both lists. The Postgres twins live in `crate::pg::sales_list` and
//! `crate::pg::refunds` and share the query/DTO/envelope types here,
//! so the two engines cannot drift in contract shape.
//!
//! Why the SQLite queries live here and not in `kasirmu-core`: the
//! core sale mapper (`Store::get_sale_for_tenant`) returns the domain
//! [`kasirmu_core::Sale`], whose `status` is the
//! [`kasirmu_core::SaleStatus`] enum — and that
//! enum does not model the stored value `refunded`, let alone a
//! label a future writer may store; its mappers default unknown
//! values to `Pending`. ADR-87 D1 rules the API boundary returns the
//! raw stored string, so this module reads the same header/line
//! projection as core and PG, but keeps `status` a `String`. Tenant
//! predicates sit on headers AND lines, exactly as core's door does.
//!
//! Cursor contract: the cursor freezes the `(timestamp, id)` tuple
//! of the last row of a page. It is opaque — clients pass
//! `next_after` back verbatim and must not parse, construct, or
//! compare cursors. A row whose `updated_at` moves between pages can
//! therefore reappear (at-least-once); integrators overlap their
//! watermark and upsert by `id`, per ADR-87 D1.

use std::collections::HashMap;

use rusqlite::types::Value as SqlValue;
use serde::Serialize;

use kasirmu_core::{Currency, Money, Refund, RefundLine, Sale, SaleLine};

/// Default page size when `limit` is absent.
pub const DEFAULT_LIST_LIMIT: usize = 100;
/// Largest page size; a larger `limit` is clamped, not rejected.
pub const MAX_LIST_LIMIT: usize = 500;
/// Most `status` values one filter may name.
const MAX_STATUS_FILTERS: usize = 32;

/// A parsed, validated list query shared by both D1 endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListQuery {
    /// Inclusive lower bound on the ordering timestamp, normalized
    /// to UTC millisecond RFC3339 (the stored format).
    pub since: Option<String>,
    /// Exclusive upper bound, same normalization.
    pub until: Option<String>,
    /// Raw status values to match (sales only; empty = no filter).
    pub statuses: Vec<String>,
    /// Page size, clamped to `1..=MAX_LIST_LIMIT`.
    pub limit: usize,
    /// Frozen `(timestamp, id)` tuple to page strictly after.
    pub after: Option<(String, String)>,
}

/// Parse an RFC3339 bound to the exact instant it names.
fn parse_instant(raw: &str) -> Result<chrono::DateTime<chrono::Utc>, String> {
    let parsed = chrono::DateTime::parse_from_rfc3339(raw)
        .map_err(|_| format!("timestamp {raw:?} is not RFC3339"))?;
    Ok(parsed.with_timezone(&chrono::Utc))
}

/// Normalize a parsed bound to the stored UTC millisecond form, so
/// text comparison against stored timestamps is chronological.
/// Stored timestamps are written in exactly this form
/// (`Sale::from_cart`, the PG `now_rfc3339` helper, the schema
/// defaults) and carry no finer precision, so a sub-millisecond
/// bound rounds UP to the first stored millisecond it can still
/// name: truncating an exclusive `until` of `.123456` to `.123`
/// would drop the row stored at `.123` from a window that contains
/// it, and truncating an inclusive `since` would admit that row to
/// a window starting after it. Rounding up judges both bounds at
/// the instant the client named. A bound whose rounded form needs
/// a five-digit year cannot be written in the stored format (and
/// would sort wrong as text), so it is refused.
fn normalize_instant(raw: &str, parsed: chrono::DateTime<chrono::Utc>) -> Result<String, String> {
    use chrono::Datelike;
    let rounded = if parsed.timestamp_subsec_nanos().is_multiple_of(1_000_000) {
        parsed
    } else {
        parsed
            .checked_add_signed(chrono::TimeDelta::milliseconds(1))
            .ok_or_else(|| format!("timestamp {raw:?} is out of range"))?
    };
    if !(0..=9999).contains(&rounded.year()) {
        return Err(format!("timestamp {raw:?} is out of range"));
    }
    Ok(rounded.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
}

/// Encode the frozen `(timestamp, id)` tuple as an opaque cursor.
/// Hex over a versioned payload: opaque to clients (never a bare
/// id), trivially validated on return, no new dependency.
pub(crate) fn encode_cursor(timestamp: &str, id: &str) -> String {
    format!("v1.{}", hex::encode(format!("{timestamp}\n{id}")))
}

/// Decode a cursor minted by [`encode_cursor`]. Anything else —
/// wrong version, non-hex, a payload that is not exactly
/// `timestamp\nid` with an RFC3339 timestamp and a non-empty id —
/// is malformed and the handler answers 400; a cursor is never
/// guessed at or partially honoured.
fn decode_cursor(raw: &str) -> Result<(String, String), String> {
    let hex_part = raw
        .strip_prefix("v1.")
        .ok_or_else(|| "malformed cursor".to_string())?;
    let bytes = hex::decode(hex_part).map_err(|_| "malformed cursor".to_string())?;
    let payload = String::from_utf8(bytes).map_err(|_| "malformed cursor".to_string())?;
    let (timestamp, id) = payload
        .split_once('\n')
        .ok_or_else(|| "malformed cursor".to_string())?;
    if id.is_empty() || id.contains('\n') {
        return Err("malformed cursor".to_string());
    }
    // The timestamp half must be a real instant; it is kept VERBATIM
    // (not normalized) because the tuple comparison must freeze the
    // exact stored string the page ended on.
    chrono::DateTime::parse_from_rfc3339(timestamp).map_err(|_| "malformed cursor".to_string())?;
    Ok((timestamp.to_string(), id.to_string()))
}

/// Parse the query string of a D1 list endpoint.
///
/// `allow_status` is true for sales and false for refunds (refunds
/// carry no status column; naming one is a client bug and is
/// refused rather than silently ignored, because a silently
/// unfiltered refund sync is a wrong ledger). Unknown parameters
/// other than `status` are ignored, as elsewhere on this surface.
///
/// Errors are client errors: the handler maps them to 400.
pub(crate) fn parse_list_query(
    params: &HashMap<String, String>,
    allow_status: bool,
) -> Result<ListQuery, String> {
    let since_parsed = params.get("since").map(|v| parse_instant(v)).transpose()?;
    let until_parsed = params.get("until").map(|v| parse_instant(v)).transpose()?;
    // Inversion is judged on the exact instants named, before
    // millisecond rounding: a `since` after `until` inside one
    // stored millisecond is still an inverted window, not an
    // empty one.
    if let (Some(s), Some(u)) = (since_parsed, until_parsed)
        && s > u
    {
        return Err("since must not be after until".to_string());
    }
    let since = match (params.get("since"), since_parsed) {
        (Some(raw), Some(parsed)) => Some(normalize_instant(raw, parsed)?),
        _ => None,
    };
    let until = match (params.get("until"), until_parsed) {
        (Some(raw), Some(parsed)) => Some(normalize_instant(raw, parsed)?),
        _ => None,
    };

    let limit = match params.get("limit") {
        None => DEFAULT_LIST_LIMIT,
        Some(raw) => {
            let parsed: i64 = raw
                .parse()
                .map_err(|_| format!("limit {raw:?} is not an integer"))?;
            parsed.clamp(1, MAX_LIST_LIMIT as i64) as usize
        }
    };

    let after = params.get("after").map(|v| decode_cursor(v)).transpose()?;

    let mut statuses = Vec::new();
    if let Some(raw) = params.get("status") {
        if !allow_status {
            return Err("refunds have no status; the status filter does not apply".to_string());
        }
        for part in raw.split(',') {
            let value = part.trim();
            // Raw stored values are matched verbatim — including
            // values the domain enum does not model — so the only
            // malformed shapes are empty segments and values that
            // cannot be a stored label (whitespace/control inside).
            if value.is_empty()
                || value.len() > 64
                || value.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err(format!("malformed status filter {raw:?}"));
            }
            if !statuses.iter().any(|s: &String| s == value) {
                statuses.push(value.to_string());
            }
        }
        if statuses.len() > MAX_STATUS_FILTERS {
            return Err("too many status filter values".to_string());
        }
    }

    Ok(ListQuery {
        since,
        until,
        statuses,
        limit,
        after,
    })
}

/// Sale detail as the API serves it: every field of the domain
/// [`Sale`], except `status` is the raw stored string (ADR-87 D1).
/// A stored `refunded`, or a label this build's enum does not know,
/// surfaces verbatim instead of being remapped to `pending`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SaleDetailDto {
    /// Sale id.
    pub id: String,
    /// Raw stored status string, verbatim.
    pub status: String,
    /// Grand total.
    pub total: Money,
    /// Number of line items.
    pub line_count: i64,
    /// Currency for all monetary values in this sale.
    pub currency: Currency,
    /// Payment method used, if recorded.
    pub payment_method: Option<String>,
    /// Amount tendered in minor units, if recorded.
    pub tendered_minor: Option<i64>,
    /// Cashier user id, if recorded.
    pub user_id: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 timestamp of the last update; the list ordering key.
    pub updated_at: String,
    /// Line items in positional order.
    pub lines: Vec<SaleLine>,
    /// Discount percentage applied (0-100).
    pub discount_percent: i64,
    /// Human-readable discount label.
    pub discount_label: Option<String>,
    /// Subtotal before discount.
    pub subtotal: Money,
    /// Total tax amount.
    pub tax_total: Money,
    /// Linked customer id, if any.
    pub customer_id: Option<String>,
    /// Original tender currency (multi-currency sales only).
    pub base_currency: Option<String>,
    /// Original total in `base_currency` minor units.
    pub base_total_minor: Option<i64>,
    /// Fixed-point tender rate in millionths.
    pub tender_rate_millionths: Option<i64>,
    /// Tip amount in minor units.
    pub tip_minor: i64,
    /// Service-charge amount in minor units.
    pub service_charge_minor: i64,
    /// Optimistic concurrency version.
    pub version: i64,
}

impl SaleDetailDto {
    /// Build the DTO from a domain sale plus its raw stored status.
    /// The PG arm reads both from one row; the enum on `sale` is
    /// deliberately not consulted for the wire value.
    pub(crate) fn from_sale(sale: Sale, raw_status: String) -> Self {
        Self {
            id: sale.id,
            status: raw_status,
            total: sale.total,
            line_count: sale.line_count,
            currency: sale.currency,
            payment_method: sale.payment_method,
            tendered_minor: sale.tendered_minor,
            user_id: sale.user_id,
            created_at: sale.created_at,
            updated_at: sale.updated_at,
            lines: sale.lines,
            discount_percent: sale.discount_percent,
            discount_label: sale.discount_label,
            subtotal: sale.subtotal,
            tax_total: sale.tax_total,
            customer_id: sale.customer_id,
            base_currency: sale.base_currency,
            base_total_minor: sale.base_total_minor,
            tender_rate_millionths: sale.tender_rate_millionths,
            tip_minor: sale.tip_minor,
            service_charge_minor: sale.service_charge_minor,
            version: sale.version,
        }
    }
}

/// `GET /api/v1/sales` response envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ListSalesResponse {
    /// One page of sales, `(updated_at, id)` ascending, with lines.
    pub sales: Vec<SaleDetailDto>,
    /// Whether another page follows.
    pub has_more: bool,
    /// Opaque cursor for the next page; null on the last page.
    pub next_after: Option<String>,
}

/// `GET /api/v1/refunds` response envelope. Refunds serialize as
/// the domain [`Refund`] unchanged — there is no status to keep raw.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListRefundsResponse {
    /// One page of refunds, `(created_at, id)` ascending, with lines.
    pub refunds: Vec<Refund>,
    /// Whether another page follows.
    pub has_more: bool,
    /// Opaque cursor for the next page; null on the last page.
    pub next_after: Option<String>,
}

/// Trim a `limit + 1` fetch into the sales envelope: the extra row
/// only proves `has_more`, it is never served on this page.
pub(crate) fn sales_envelope(mut rows: Vec<SaleDetailDto>, limit: usize) -> ListSalesResponse {
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let next_after = if has_more {
        rows.last().map(|r| encode_cursor(&r.updated_at, &r.id))
    } else {
        None
    };
    ListSalesResponse {
        sales: rows,
        has_more,
        next_after,
    }
}

/// Refund twin of [`sales_envelope`], keyed on `created_at`:
/// refunds have no `updated_at` and are never mutated after insert
/// (no writer updates the table), so `created_at` is the timestamp
/// that orders the feed and the only one a cursor can freeze.
pub(crate) fn refunds_envelope(mut rows: Vec<Refund>, limit: usize) -> ListRefundsResponse {
    let has_more = rows.len() > limit;
    rows.truncate(limit);
    let next_after = if has_more {
        rows.last().map(|r| encode_cursor(&r.created_at, &r.id))
    } else {
        None
    };
    ListRefundsResponse {
        refunds: rows,
        has_more,
        next_after,
    }
}

// ── SQLite arms ──────────────────────────────────────────────────────

/// Header projection shared by the SQLite list and get-by-id reads.
/// Identical column list to core's `get_sale_for_tenant` and the PG
/// `get_sale`, so the three reads cannot drift in what they serve.
const SALE_HEADER_COLUMNS: &str = "id, total_minor, currency, line_count, status, \
    payment_method, tendered_minor, discount_percent, discount_label, user_id, \
    created_at, updated_at, subtotal_minor, tax_total_minor, customer_id, version, \
    base_currency, base_total_minor, tender_rate_millionths, tip_minor, \
    service_charge_minor";

/// Line projection, likewise shared with core and PG.
const SALE_LINE_COLUMNS: &str = "id, sale_id, sku, qty, unit_minor, line_minor, \
    currency, line_position, tax_minor, tax_rate_id, tax_breakdown_json, \
    serial_number, course, modifiers_json";

fn currency_of(row: &rusqlite::Row) -> rusqlite::Result<Currency> {
    let raw: String = row.get("currency")?;
    raw.parse::<Currency>().map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })
}

fn sale_header_from_row(row: &rusqlite::Row) -> rusqlite::Result<SaleDetailDto> {
    let currency = currency_of(row)?;
    let money = |col: &str| -> rusqlite::Result<Money> {
        Ok(Money {
            minor_units: row.get(col)?,
            currency,
        })
    };
    Ok(SaleDetailDto {
        id: row.get("id")?,
        // RAW stored string — the whole point of this DTO.
        status: row.get("status")?,
        total: money("total_minor")?,
        line_count: row.get("line_count")?,
        currency,
        payment_method: row.get("payment_method")?,
        tendered_minor: row.get("tendered_minor")?,
        user_id: row.get("user_id")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        lines: Vec::new(),
        discount_percent: row.get("discount_percent")?,
        discount_label: row.get("discount_label")?,
        subtotal: money("subtotal_minor")?,
        tax_total: money("tax_total_minor")?,
        customer_id: row.get("customer_id")?,
        base_currency: row.get("base_currency")?,
        base_total_minor: row.get("base_total_minor")?,
        tender_rate_millionths: row.get("tender_rate_millionths")?,
        tip_minor: row.get("tip_minor")?,
        service_charge_minor: row.get("service_charge_minor")?,
        version: row.get("version")?,
    })
}

fn sale_line_from_row(row: &rusqlite::Row) -> rusqlite::Result<SaleLine> {
    let currency = currency_of(row)?;
    let money = |col: &str| -> rusqlite::Result<Money> {
        Ok(Money {
            minor_units: row.get(col)?,
            currency,
        })
    };
    Ok(SaleLine {
        id: row.get("id")?,
        sale_id: row.get("sale_id")?,
        sku: row.get("sku")?,
        qty: row.get("qty")?,
        unit_price: money("unit_minor")?,
        line_total: money("line_minor")?,
        line_position: row.get("line_position")?,
        tax_amount: money("tax_minor")?,
        tax_rate_id: row.get("tax_rate_id")?,
        tax_breakdown_json: row.get("tax_breakdown_json")?,
        serial_number: row.get("serial_number")?,
        course: row.get("course")?,
        modifiers_json: row.get("modifiers_json")?,
    })
}

/// Attach lines to a page of sale headers with ONE batched
/// `sale_id IN (...)` query, tenant-predicated on the lines
/// themselves so a foreign-tenant line cannot ride a matching
/// header. Grouping happens in Rust; header order is preserved.
fn attach_sale_lines_sqlite(
    db: &rusqlite::Connection,
    tenant_id: &str,
    sales: &mut [SaleDetailDto],
) -> rusqlite::Result<()> {
    if sales.is_empty() {
        return Ok(());
    }
    let placeholders = vec!["?"; sales.len()].join(",");
    let sql = format!(
        "SELECT {SALE_LINE_COLUMNS} FROM sale_lines \
         WHERE tenant_id = ? AND sale_id IN ({placeholders}) \
         ORDER BY sale_id, line_position"
    );
    let mut values: Vec<SqlValue> = vec![SqlValue::Text(tenant_id.to_string())];
    values.extend(sales.iter().map(|s| SqlValue::Text(s.id.clone())));
    let mut stmt = db.prepare(&sql)?;
    let lines = stmt
        .query_map(rusqlite::params_from_iter(values), sale_line_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut by_sale: HashMap<String, Vec<SaleLine>> = HashMap::new();
    for line in lines {
        by_sale.entry(line.sale_id.clone()).or_default().push(line);
    }
    for sale in sales.iter_mut() {
        if let Some(lines) = by_sale.remove(&sale.id) {
            sale.lines = lines;
        }
    }
    Ok(())
}

/// SQLite arm of `GET /api/v1/sales`: one page (`limit + 1` fetched
/// to prove `has_more`), `(updated_at, id)` ascending.
pub(crate) fn list_sales_sqlite(
    db: &rusqlite::Connection,
    tenant_id: &str,
    query: &ListQuery,
) -> rusqlite::Result<ListSalesResponse> {
    let mut values: Vec<SqlValue> = vec![
        SqlValue::Text(tenant_id.to_string()),
        query.since.clone().map_or(SqlValue::Null, SqlValue::Text),
        query.until.clone().map_or(SqlValue::Null, SqlValue::Text),
        query
            .after
            .as_ref()
            .map_or(SqlValue::Null, |(ts, _)| SqlValue::Text(ts.clone())),
        query
            .after
            .as_ref()
            .map_or(SqlValue::Null, |(_, id)| SqlValue::Text(id.clone())),
    ];
    let status_clause = if query.statuses.is_empty() {
        String::default()
    } else {
        let placeholders = vec!["?"; query.statuses.len()].join(",");
        values.extend(query.statuses.iter().cloned().map(SqlValue::Text));
        format!(" AND status IN ({placeholders})")
    };
    values.push(SqlValue::Integer(query.limit as i64 + 1));
    let sql = format!(
        "SELECT {SALE_HEADER_COLUMNS} FROM sales \
         WHERE tenant_id = ? \
           AND (? IS NULL OR updated_at >= ?) \
           AND (? IS NULL OR updated_at < ?) \
           AND (? IS NULL OR updated_at > ? OR (updated_at = ? AND id > ?))\
         {status_clause} \
         ORDER BY updated_at ASC, id ASC LIMIT ?"
    );
    // The nullable-bound trick repeats each bound parameter: expand
    // the value list to match the placeholder positions above.
    let (tenant, since, until, after_ts, after_id) = (
        values[0].clone(),
        values[1].clone(),
        values[2].clone(),
        values[3].clone(),
        values[4].clone(),
    );
    let mut bound: Vec<SqlValue> = vec![
        tenant,
        since.clone(),
        since,
        until.clone(),
        until,
        after_ts.clone(),
        after_ts.clone(),
        after_ts,
        after_id,
    ];
    bound.extend(values.into_iter().skip(5));
    let mut stmt = db.prepare(&sql)?;
    let mut sales = stmt
        .query_map(rusqlite::params_from_iter(bound), sale_header_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Lines only for the page actually served, not the +1 probe row.
    let page_len = sales.len().min(query.limit);
    attach_sale_lines_sqlite(db, tenant_id, &mut sales[..page_len])?;
    Ok(sales_envelope(sales, query.limit))
}

/// SQLite arm of `GET /api/v1/sales/{id}` with raw status. Same
/// tenant predicates as core's door; `None` when the sale does not
/// exist for this tenant.
pub(crate) fn get_sale_detail_sqlite(
    db: &rusqlite::Connection,
    tenant_id: &str,
    id: &str,
) -> rusqlite::Result<Option<SaleDetailDto>> {
    let sql = format!("SELECT {SALE_HEADER_COLUMNS} FROM sales WHERE id = ?1 AND tenant_id = ?2");
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query_map(rusqlite::params![id, tenant_id], sale_header_from_row)?;
    let Some(sale) = rows.next() else {
        return Ok(None);
    };
    let mut sale = vec![sale?];
    attach_sale_lines_sqlite(db, tenant_id, &mut sale)?;
    Ok(sale.into_iter().next())
}

fn refund_header_from_row(row: &rusqlite::Row) -> rusqlite::Result<Refund> {
    let currency = currency_of(row)?;
    Ok(Refund {
        id: row.get("id")?,
        sale_id: row.get("sale_id")?,
        total: Money {
            minor_units: row.get("total_minor")?,
            currency,
        },
        reason: row.get("reason")?,
        note: row.get("note")?,
        processed_by: row.get("processed_by")?,
        created_at: row.get("created_at")?,
        lines: Vec::new(),
    })
}

fn refund_line_from_row(row: &rusqlite::Row) -> rusqlite::Result<RefundLine> {
    let currency = currency_of(row)?;
    let money = |col: &str| -> rusqlite::Result<Money> {
        Ok(Money {
            minor_units: row.get(col)?,
            currency,
        })
    };
    Ok(RefundLine {
        id: row.get("id")?,
        refund_id: row.get("refund_id")?,
        sale_line_id: row.get("sale_line_id")?,
        sku: row.get("sku")?,
        qty: row.get("qty")?,
        unit_price: money("unit_minor")?,
        line_total: money("line_minor")?,
        created_at: row.get("created_at")?,
    })
}

/// SQLite arm of `GET /api/v1/refunds`: one page keyed on
/// `(created_at, id)` — refunds have no `updated_at`, no status,
/// and no mutation writer, so creation time is the feed order.
/// `refund_lines` carries no `tenant_id` in either engine, so the
/// line query joins the header and predicates on ITS tenant.
pub(crate) fn list_refunds_sqlite(
    db: &rusqlite::Connection,
    tenant_id: &str,
    query: &ListQuery,
) -> rusqlite::Result<ListRefundsResponse> {
    let since = query.since.clone().map_or(SqlValue::Null, SqlValue::Text);
    let until = query.until.clone().map_or(SqlValue::Null, SqlValue::Text);
    let after_ts = query
        .after
        .as_ref()
        .map_or(SqlValue::Null, |(ts, _)| SqlValue::Text(ts.clone()));
    let after_id = query
        .after
        .as_ref()
        .map_or(SqlValue::Null, |(_, id)| SqlValue::Text(id.clone()));
    let bound: Vec<SqlValue> = vec![
        SqlValue::Text(tenant_id.to_string()),
        since.clone(),
        since,
        until.clone(),
        until,
        after_ts.clone(),
        after_ts.clone(),
        after_ts,
        after_id,
        SqlValue::Integer(query.limit as i64 + 1),
    ];
    let mut stmt = db.prepare(
        "SELECT id, sale_id, total_minor, currency, reason, note, processed_by, created_at \
         FROM refunds \
         WHERE tenant_id = ? \
           AND (? IS NULL OR created_at >= ?) \
           AND (? IS NULL OR created_at < ?) \
           AND (? IS NULL OR created_at > ? OR (created_at = ? AND id > ?)) \
         ORDER BY created_at ASC, id ASC LIMIT ?",
    )?;
    let mut refunds = stmt
        .query_map(rusqlite::params_from_iter(bound), refund_header_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let page_len = refunds.len().min(query.limit);
    if page_len > 0 {
        let placeholders = vec!["?"; page_len].join(",");
        let sql = format!(
            "SELECT rl.id, rl.refund_id, rl.sale_line_id, rl.sku, rl.qty, rl.unit_minor, \
                    rl.line_minor, rl.currency, rl.created_at \
             FROM refund_lines rl JOIN refunds r ON r.id = rl.refund_id \
             WHERE r.tenant_id = ? AND rl.refund_id IN ({placeholders}) \
             ORDER BY rl.refund_id, rl.created_at ASC, rl.id ASC"
        );
        let mut values: Vec<SqlValue> = vec![SqlValue::Text(tenant_id.to_string())];
        values.extend(
            refunds[..page_len]
                .iter()
                .map(|r| SqlValue::Text(r.id.clone())),
        );
        let mut line_stmt = db.prepare(&sql)?;
        let lines = line_stmt
            .query_map(rusqlite::params_from_iter(values), refund_line_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut by_refund: HashMap<String, Vec<RefundLine>> = HashMap::new();
        for line in lines {
            by_refund
                .entry(line.refund_id.clone())
                .or_default()
                .push(line);
        }
        for refund in refunds[..page_len].iter_mut() {
            if let Some(lines) = by_refund.remove(&refund.id) {
                refund.lines = lines;
            }
        }
    }
    Ok(refunds_envelope(refunds, query.limit))
}

#[cfg(test)]
#[path = "integration_list_tests.rs"]
mod tests;

/*
last audited 25-07-26 by RSA-Agent (kasirmu-reporting slice A: deep read)
crate: kasirmu-reporting | status: SAFE | lint: CLEAN
findings: R-1 INFO (menu_engineering merge_same_product_rows keeps the first-seen unit price/cost — the revenue-descending SQL order's first row, not the mode — so merged margin_per_unit can misrepresent; proposed: derive unit price as total_revenue/total_volume or document) | R-2 INFO (all reporting queries wrap DATE(s.created_at) in WHERE predicates — non-sargable, full table scans on large sales tables; fine today, propose sargable range predicates when volume grows)
next: none | perf: R-2 RESOLVED HERE 2026-10-22 (O-M54) for THIS query only —
  query_menu_engineering's WHERE was DATE(s.created_at) BETWEEN ?1 AND ?2 and is
  now the half-open sargable range s.created_at >= ?1 AND s.created_at <
  date(?2, '+1 day'). MEASURED with EXPLAIN QUERY PLAN over 200 seeded rows:
  old = "SCAN s USING COVERING INDEX idx_sales_created_at" (walks every row);
  new = "SEARCH s USING INDEX idx_sales_status_created_date (status=? AND <expr>>?
  AND <expr><?)" (seeks the range). The remaining DATE() predicates in the
  crate's OTHER report queries (and the tz-aware DATE(created_at, tz) form)
  are unchanged and still R-2 INFO.
R-1 RESOLVED 2026-10-04 by documentation, the audit's second option:
  merge_same_product_rows (menu_engineering.rs) carries a `// REP-B:` comment
  stating the kept unit price/cost is the FIRST-SEEN row from the
  revenue-descending SQL — the highest-revenue price point, NOT the mode or
  an average — so merged margin_per_unit is representative of that price
  point; derive total_revenue/total_volume if an average is wanted.
  The former `next: cosmetic analytics polish in fix-order` named a phase
  that no longer exists in any live plan; R-2 was never a fix-order item.
*/
//! Menu Engineering Analytics — volume, contribution margin, and quadrant
//! classification for restaurant menu items.
//!
//! This module provides SQL-backed aggregation queries that calculate:
//!
//! - **Total volume** — `SUM(sl.qty)` per product over a date range
//! - **Contribution margin** —
//!   `SUM((sl.unit_minor - COALESCE(sl.cost_minor, p.cost_minor, 0)) * sl.qty)`
//!   per product over a date range
//!
//! The menu engineering matrix classifies each product into one of four
//! quadrants based on median volume and median margin:
//!
//! | Quadrant | Volume | Margin |
//! |---|---|---|
//! | **Star** | ≥ median | ≥ median |
//! | **Plowhorse** | ≥ median | < median |
//! | **Puzzle** | < median | ≥ median |
//! | **Dog** | < median | < median |
//!
//! # Medians are integer money (O-L20)
//!
//! Both medians are `i64`, never `f64`: volume is a count and the margin is
//! money in minor units, and this crate forbids floating point in the money
//! path. The comparison those medians drive is "is this row's margin high?",
//! and for an integer margin that question has exactly one right answer:
//!
//! ```text
//! margin >= (lower + upper) / 2      the exact median, halved
//! ```
//!
//! Halving is the only place a float would appear, and it can be avoided
//! without changing the answer. For an **integer** `margin`, `margin >= mean`
//! holds exactly when `margin >= ceil(mean)`, so the whole test reduces to a
//! comparison against one integer, `ceil((lower + upper) / 2)`. That is the
//! value `MarginMedian::high_water_mark` produces and the value this module
//! publishes and compares against — one integer, no float, and **not one
//! boundary case moves** relative to the previous `f64` code.
//!
//! The two middle elements are still kept, as `(lower, upper)`, so the exact
//! interval survives: `MenuEngineeringResult::median_margin_range` returns it
//! and `classify_quadrant_with_range` classifies from it without any rounding
//! at all. `median_margin` and `median_volume` are then **thresholds, not
//! averages** — see `MenuEngineeringResult` for why that distinction is the
//! contract the screen depends on.

use rusqlite::params;
use serde::{Deserialize, Serialize};

use kasirmu_core::CoreError;

/// Aggregated menu engineering row for a single product.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct MenuEngineeringRow {
    /// Product unique identifier.
    pub product_id: String,
    /// Product SKU.
    pub sku: String,
    /// Product display name.
    pub name: String,
    /// Total quantity sold over the selected period.
    pub total_volume: i64,
    /// Unit price in minor units (latest sale price or product price).
    pub unit_price_minor: i64,
    /// Cost per unit in minor units.
    pub unit_cost_minor: i64,
    /// Contribution margin per unit: unit_price - unit_cost.
    pub margin_per_unit: i64,
    /// Total contribution margin: (unit_price - unit_cost) * volume.
    pub total_margin_minor: i64,
    /// Total revenue: unit_price * volume.
    pub total_revenue_minor: i64,
    /// ISO-4217 code the three money fields above are denominated in.
    ///
    /// C22: this report used to sum every line regardless of currency, so a
    /// USD line and an IDR line produced one total that was not money in any
    /// currency — and the screen, having no code to read, formatted it with
    /// the workspace default. Rows are now grouped per (product, currency)
    /// and this field is what lets the UI label them correctly. It is a
    /// validated ISO-4217 code: a stored garbage code refuses the report
    /// rather than denominating the row's money in no currency.
    pub currency: String,
}

/// Menu engineering classification quadrant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MenuQuadrant {
    /// High volume, high margin.
    Star,
    /// High volume, low margin.
    Plowhorse,
    /// Low volume, high margin.
    Puzzle,
    /// Low volume, low margin.
    Dog,
}

/// The full menu engineering result: per-product rows plus quadrant
/// classifications.
///
/// # `median_volume` and `median_margin` are thresholds, not averages
///
/// Both are integers (O-L20): volume is a count and margin is money in minor
/// units, and neither may be a float. Each is the value a row is compared
/// against to decide whether it is "high":
///
/// ```text
/// volume_high = row.total_volume       >= median_volume
/// margin_high = row.total_margin_minor >= median_margin
/// ```
///
/// That is deliberately the rule the menu-engineering screen already applies
/// (the MenuEngineeringScreen report view, its own
/// `classifyQuadrant`), and it is the *only* rule this struct's scalars
/// support. They are the ceil of the exact median, not the exact median:
/// for products with margins `{4, 5}` the median is `4.5` but
/// `median_margin` is `5`, because `4 >= 4.5` is false and `5 >= 4.5` is
/// true. Publishing `4` would make the screen paint row 4 as high when it is
/// below the median.
///
/// So these fields are not "the median" in the arithmetic sense and must not
/// be displayed as one or averaged with anything. A caller that needs the
/// exact median asks for `median_margin_range()`; the two are equal for every
/// odd-length product set, and differ by one only when the two middle margins
/// straddle a half unit of money.
///
/// Zero medians mean an empty result.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct MenuEngineeringResult {
    /// Aggregated rows sorted by total revenue descending.
    pub rows: Vec<MenuEngineeringRow>,
    /// Classification threshold for total volume, in units: a row is high
    /// volume when `total_volume >= median_volume`.
    ///
    /// That is also the exact median, re-expressed as the integer it must
    /// exceed — see the struct note.
    pub median_volume: i64,
    /// Classification threshold for total contribution margin, in minor units
    /// of each row's own currency (see `MenuEngineeringRow::currency`): a row
    /// is high margin when `total_margin_minor >= median_margin`.
    ///
    /// The ceil of the exact median; see the struct note, and
    /// `median_margin_range` for the exact bounds.
    pub median_margin: i64,
}

impl MenuEngineeringResult {
    /// Exact bounds of the margin median, as `(lower, upper)` minor units.
    ///
    /// For an odd-length product set both elements are the median. For an
    /// even-length set they are the two middle margins, so an odd sum is
    /// represented exactly (`(4, 5)` means the median is `4.5`) instead of
    /// being rounded. Empty results report `(0, 0)`.
    ///
    /// `median_margin` is the ceil of the mean of this pair; when the two
    /// bounds differ this is what lets a caller see that the median is
    /// fractional rather than believing the threshold is the average.
    ///
    /// Recovered from the rows the result already carries, which are sorted
    /// by revenue, so this sorts a copy of the margins — no extra field and no
    /// extra serde key.
    #[must_use]
    pub fn median_margin_range(&self) -> (i64, i64) {
        margin_median_of(&self.rows).lower_upper()
    }
}

/// The menu engineering aggregation SQL.
///
/// Hoisted to a module constant so the test that asserts its QUERY PLAN
/// (`menu_engineering_date_filter_can_use_an_index`) reads the SAME text the
/// product runs. A plan test against a copy of the SQL is worthless: the
/// earlier version of that test kept its own literal and stayed green when the
/// production predicate was reverted to the non-sargable form.
///
/// REP-03: `?1`/`?2` are UTC INSTANTS, not calendar dates — the store's
/// calendar day is converted to its UTC edges by [`store_day_bounds`] before
/// the query runs. Comparing the date strings directly made a day mean
/// `00:00Z..24:00Z` for every store, which is only the store's day on UTC.
///
/// The resolved unit cost is a GROUP BY key alongside `unit_minor`: without
/// it, `unit_cost_minor`/`margin_per_unit` are bare columns over a group
/// whose lines can carry different cost snapshots (the product cost changed
/// between sales at one price), and SQLite picks an arbitrary line's cost —
/// measured: one unit at cost 900 hid fifty at cost 0, reporting a unit
/// margin of 100 on a product whose representative margin is 1000. Grouping
/// by (price, cost) lets the merge keep the highest-revenue point (REP-B).
///
/// REP-05 residue: identity and label come from the sale-line snapshots
/// (`product_id`, `product_name`) with the mutable `products` row as the
/// legacy fallback, and both are GROUP BY keys. Reading `p.id`/`p.name`
/// alone relabelled past sales after a rename and fused two products that
/// shared a sku into one row labelled with whichever product still existed.
///
/// // REP-A, C22 and O-M54 comments live at the call site below.
const MENU_ENGINEERING_SQL: &str = "SELECT COALESCE(sl.product_id, p.id, TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))) AS product_id, TRIM(sl.sku, char(9, 10, 11, 12, 13, 32)) AS sku,
                COALESCE(sl.product_name, p.name, TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))) AS name,
                UPPER(TRIM(sl.currency, char(9, 10, 11, 12, 13, 32))) AS currency,
                COALESCE(SUM(sl.qty), 0) AS total_volume,
                sl.unit_minor AS unit_price_minor,
                COALESCE(sl.cost_minor, p.cost_minor, 0) AS unit_cost_minor,
                SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * sl.qty) AS total_cost_minor,
                SUM(sl.line_minor) AS total_revenue_minor
         FROM sale_lines sl
         JOIN sales s ON sl.sale_id = s.id
         LEFT JOIN products p
                ON p.id = COALESCE(sl.product_id,
                                   (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = s.tenant_id),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = s.tenant_id),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))),
                                   (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))))
         WHERE s.status = 'completed'
           AND s.created_at >= ?1 AND s.created_at < ?2
         GROUP BY COALESCE(sl.product_id, p.id, TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))), UPPER(TRIM(sl.currency, char(9, 10, 11, 12, 13, 32))), sl.unit_minor,
                  COALESCE(sl.cost_minor, p.cost_minor, 0),
                  COALESCE(sl.product_name, p.name, TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))), TRIM(sl.sku, char(9, 10, 11, 12, 13, 32))
         ORDER BY total_revenue_minor DESC, product_id, sku, currency, name,\
                  unit_price_minor, unit_cost_minor";

/// Refunded units and money per product, in the report window.
///
/// MENU-ENGINEERING-REFUNDS-NOT-NETTED-01: a refund never transitions its sale
/// (`db/refunds.rs` keeps it `completed`), so the sales aggregate cannot see it and
/// refunded units used to count as sold with full margin. Refunds are attributed to
/// the REFUND's own instant, the same REP-04 convention the revenue reports use
/// (`reports/revenue.rs`), and the cost reversed is the SALE LINE's snapshot
/// (`sl.cost_minor`), never today's product cost.
///
/// SKU identity is TRIMMED equality — the rule both refund doors enforce
/// (`create_refund` and the sync applier compare trimmed SKUs) while
/// storing the caller's spelling verbatim — so both aggregates key on
/// a trimmed SKU: matching raw strings left a refund stored as ` TEA `
/// un-netted, its unit still counted as sold at full revenue and margin.
/// The trim names its character set (`char(9, 10, 11, 12, 13, 32)`:
/// tab, LF, VT, FF, CR, space) because bare SQLite `TRIM(x)` strips
/// spaces only, while the doors' Rust `trim()` also strips tabs and
/// newlines, so a tab/newline-padded refund was the same product at
/// the door yet still missed netting here.
///
/// The product join repeats the scoped rule the sales query uses: the sale line's
/// snapshot when present, then the refund tenant's own product for a legacy
/// line, then one deterministic legacy row — so it resolves the same product
/// identity the sales aggregate resolved and the refund actually nets. Both
/// joins trim the product side too (exact spelling first within each tenant
/// scope), so a product row carrying the padded stored SKU still resolves
/// instead of booking cost 0 under the bare SKU identity.
const REFUNDED_SQL: &str = "SELECT COALESCE(sl.product_id, p.id, TRIM(rl.sku, char(9, 10, 11, 12, 13, 32))) AS product_id,
                TRIM(rl.sku, char(9, 10, 11, 12, 13, 32)) AS sku,
                UPPER(TRIM(rl.currency, char(9, 10, 11, 12, 13, 32))) AS currency,
                COALESCE(SUM(rl.qty), 0) AS refunded_volume,
                COALESCE(SUM(rl.line_minor), 0) AS refunded_revenue_minor,
                COALESCE(SUM(COALESCE(sl.cost_minor, p.cost_minor, 0) * rl.qty), 0) AS refunded_cost_minor
         FROM refund_lines rl
         JOIN refunds r ON r.id = rl.refund_id
         LEFT JOIN sale_lines sl ON sl.id = rl.sale_line_id
         LEFT JOIN products p ON p.id = COALESCE(sl.product_id, (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(rl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = r.tenant_id), (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(rl.sku, char(9, 10, 11, 12, 13, 32)) AND p2.tenant_id = r.tenant_id), (SELECT MIN(p2.id) FROM products p2 WHERE p2.sku = TRIM(rl.sku, char(9, 10, 11, 12, 13, 32))), (SELECT MIN(p2.id) FROM products p2 WHERE TRIM(p2.sku, char(9, 10, 11, 12, 13, 32)) = TRIM(rl.sku, char(9, 10, 11, 12, 13, 32))))
         WHERE r.created_at >= ?1 AND r.created_at < ?2
         GROUP BY COALESCE(sl.product_id, p.id, TRIM(rl.sku, char(9, 10, 11, 12, 13, 32))), UPPER(TRIM(rl.currency, char(9, 10, 11, 12, 13, 32))), TRIM(rl.sku, char(9, 10, 11, 12, 13, 32))";

/// Refuse a stored currency code that is not a real ISO-4217 shape
/// (three ASCII letters, the `Currency::from_str` rule) instead of
/// projecting or silently unmatching the money it denominates.
fn validate_stored_currency(currency: &str, sku: &str) -> Result<(), CoreError> {
    currency
        .parse::<kasirmu_core::Currency>()
        .map(|_| ())
        .map_err(|_| CoreError::Validation {
            field: "currency",
            message: format!(
                "menu engineering row for {sku} carries invalid stored currency code {currency:?}"
            ),
        })
}

/// Subtract the refunds processed in the window from the sold totals.
///
/// Only rows the sales aggregate already produced are adjusted: a refund whose
/// product did not sell in this window has no row to belong to, and inventing a
/// negative one would put a product into the matrix that was never sold here.
/// That is the documented limit of netting by the REFUND's day.
fn subtract_refunds(
    conn: &rusqlite::Connection,
    rows: &mut [MenuEngineeringRow],
    start_instant: &str,
    end_instant: &str,
) -> Result<(), CoreError> {
    let mut stmt = conn.prepare(REFUNDED_SQL)?;
    let refunds = stmt
        .query_map(params![start_instant, end_instant], |row| {
            Ok((
                row.get::<_, String>("product_id")?,
                row.get::<_, String>("sku")?,
                row.get::<_, String>("currency")?,
                row.get::<_, i64>("refunded_volume")?,
                row.get::<_, i64>("refunded_revenue_minor")?,
                row.get::<_, i64>("refunded_cost_minor")?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    // A garbage refund code matches no sale row and would silently
    // never net, leaving the refunded unit counted as sold at full
    // margin; refuse it like a garbage sale-line code.
    for (_, sku, currency, ..) in &refunds {
        validate_stored_currency(currency, sku)?;
    }

    for row in rows.iter_mut() {
        for (product_id, sku, currency, volume, revenue, cost) in &refunds {
            if *product_id == row.product_id && *sku == row.sku && *currency == row.currency {
                // MONEY-BOUNDS: checked — the sold totals and the refund
                // totals can each fit i64 while netting one from the
                // other does not (poisoned stored rows). Compute every
                // netted value before assigning any, so a refusal never
                // leaves a half-netted row behind.
                let margin_delta = checked_total("total_margin_minor", revenue.checked_sub(*cost))?;
                let total_volume =
                    checked_total("total_volume", row.total_volume.checked_sub(*volume))?;
                let total_revenue_minor = checked_total(
                    "total_revenue_minor",
                    row.total_revenue_minor.checked_sub(*revenue),
                )?;
                let total_margin_minor = checked_total(
                    "total_margin_minor",
                    row.total_margin_minor.checked_sub(margin_delta),
                )?;
                row.total_volume = total_volume;
                row.total_revenue_minor = total_revenue_minor;
                row.total_margin_minor = total_margin_minor;
                break;
            }
        }
    }
    Ok(())
}

/// Run the menu engineering aggregation query for a date range.
///
/// Returns per-product totals for volume, revenue, and contribution margin,
/// along with the median values used for quadrant classification.
///
/// # Range semantics
///
/// Both bounds are INCLUSIVE CALENDAR DAYS, in whatever zone the stored
/// `created_at` values are written in (the same convention as the rest of the
/// report suite). The predicate is written as a half-open instant range,
/// `created_at >= start AND created_at < (end + 1 day)`, rather than
/// `DATE(created_at) BETWEEN start AND end`.
///
/// O-M54: the `DATE(...)` form wraps the COLUMN in a function, so SQLite cannot
/// use an index on `sales.created_at` and every report is a full scan that grows
/// with history. The half-open range leaves the column bare, so the planner can
/// seek. It is equivalent for the stored format (`YYYY-MM-DDTHH:MM:SS.sssZ`:
/// ISO-8601 strings sort lexicographically, and `date(?2, '+1 day')` yields
/// `YYYY-MM-DD`, which is BELOW every timestamp sharing that date prefix — so
/// the upper bound excludes the whole end day and only that day).
/// `menu_engineering_range_is_half_open_on_calendar_days` pins the boundary.
///
/// REP-03 (store timezone): the stored `created_at` values are UTC instants
/// while both bounds name the STORE's calendar days. `store_day_bounds`
/// converts them through the primary location's zone, so a WIB store's
/// `2026-12-09` means `2026-12-08T17:00:00Z .. 2026-12-09T17:00:00Z` instead
/// of the UTC day it used to mean. An unresolvable zone still falls back to
/// UTC, with the logged warning `Store::tz_modifier` already emits, so a
/// misconfigured store reports the pre-REP-03 buckets rather than an error.
pub fn query_menu_engineering(
    conn: &rusqlite::Connection,
    start_date: &str,
    end_date: &str,
) -> Result<MenuEngineeringResult, CoreError> {
    let (start_instant, end_instant) = store_day_bounds(conn, start_date, end_date)?;
    let mut stmt = conn.prepare(
        // REPORT-PRODUCT-JOIN-CROSSES-TENANTS-01: the join keys on the product ID
        // the line SNAPSHOTTED (`sl.product_id`, written by `insert_sale_line`),
        // and only a legacy line with no snapshot falls back to the SKU -- through
        // scalar subqueries that pick ONE row, the SALE tenant's own product
        // first (the core reports' round-159 rule) and any tenant's only when
        // the sale tenant has none. A sku-only join matched every tenant
        // that shares the SKU (`products` is unique on `(tenant_id, sku)`), and each
        // match multiplied SUM(qty)/SUM(line_minor); picking the first product
        // by id regardless of tenant booked another tenant's cost instead.
        //
        // REP-A: still a LEFT JOIN, with the SKU as the name/id fallback, so a
        // product later deleted keeps its sale history. An INNER join erased the whole
        // menu history of any product later deleted, while margin reporting and
        // `kasirmu_core::db::reports`'s daily aggregates still counted those
        // lines (reproduced: 0 rows after delete_product). `sale_lines.sku` has
        // no foreign key to products.
        // Currency identity is case/trim-insensitive (`Currency::from_str`
        // normalises to uppercase; core refund lookups compare via
        // `UPPER(TRIM(...))`), so both aggregates group on
        // `UPPER(TRIM(currency))`: grouping on the raw string split one
        // product in one currency spelled two ways into two half-volume
        // rows, and a refund in another spelling matched neither row and
        // never netted. The merge key and the refund match then compare
        // already-normalised codes. The trim names the ASCII-whitespace
        // set, like the SKU trim: bare SQLite TRIM(x) strips spaces
        // only, so a tab/newline-padded stored code projected with its
        // padding intact, failed stored-currency validation, and
        // refused the whole report instead of netting.
        // C22: `sl.currency` is part of BOTH the grouping and the ordering key.
        // Without it, USD and IDR amounts were added into one number that is
        // money in no currency, and the row carried no code for the UI to
        // format with. Same convention as the rest of the report suite --
        // see db/reports/product_sales.rs:175 and revenue.rs:144.
        MENU_ENGINEERING_SQL,
    )?;

    // MONEY-BOUNDS: both margins are subtracted here, not in SQL.
    // SQLite turns an overflowing integer subtraction into a REAL, so
    // `unit_minor - cost` and `SUM(line_minor) - SUM(cost * qty)` in
    // the query made a margin that leaves i64 fail to read back as a
    // database error instead of refusing by field name like the merge
    // and refund-netting folds below (and the margin report's
    // exact-margin fix). The SQL returns the two sums separately and
    // the checked subtractions name the margin that overflowed.
    let raw_rows = stmt
        .query_map(params![start_instant, end_instant], |row| {
            Ok((
                row.get::<_, String>("product_id")?,
                row.get::<_, String>("sku")?,
                row.get::<_, String>("name")?,
                row.get::<_, i64>("total_volume")?,
                row.get::<_, i64>("unit_price_minor")?,
                row.get::<_, i64>("unit_cost_minor")?,
                row.get::<_, i64>("total_cost_minor")?,
                row.get::<_, i64>("total_revenue_minor")?,
                row.get::<_, String>("currency")?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut rows: Vec<MenuEngineeringRow> = raw_rows
        .into_iter()
        .map(
            |(
                product_id,
                sku,
                name,
                total_volume,
                unit_price_minor,
                unit_cost_minor,
                total_cost_minor,
                total_revenue_minor,
                currency,
            )| {
                Ok(MenuEngineeringRow {
                    product_id,
                    sku,
                    name,
                    total_volume,
                    unit_price_minor,
                    unit_cost_minor,
                    margin_per_unit: checked_total(
                        "margin_per_unit",
                        unit_price_minor.checked_sub(unit_cost_minor),
                    )?,
                    total_margin_minor: checked_total(
                        "total_margin_minor",
                        total_revenue_minor.checked_sub(total_cost_minor),
                    )?,
                    total_revenue_minor,
                    currency,
                })
            },
        )
        .collect::<Result<Vec<_>, CoreError>>()?;

    // The SQL normalises spelling (`UPPER(TRIM(...))`) but cannot
    // judge validity: a blank or garbage stored code would project
    // as a row denominated in no currency (and an empty code
    // reformats as the workspace default on screen). Refuse by
    // field name, the margin/CRM stored-currency classification.
    for row in &rows {
        validate_stored_currency(&row.currency, &row.sku)?;
    }

    // Merge rows for the same product (same product sold at different prices).
    // Note: merge_same_product_rows already returns rows sorted by total_revenue_minor descending,
    // so an immediate re-sort here is redundant (O-M55).
    rows = merge_same_product_rows(rows)?;

    // Calculate medians. Both stay integer (O-L20): the volume median is a
    // plain i64 because every element is one; the margin median keeps its
    // exact interval, and the published scalar is its ceil — the threshold a
    // scalar reader must use so that IT and `classify_quadrant` agree on every
    // row (see `MenuEngineeringResult`).
    // MENU-ENGINEERING-REFUNDS-NOT-NETTED-01: net the refunds processed in the
    // same window before the medians are taken, so a refunded unit cannot lift a
    // product into a higher quadrant.
    subtract_refunds(conn, &mut rows, &start_instant, &end_instant)?;
    // A product that was sold and then FULLY refunded in the window has nothing
    // net sold. Leaving the zero row in would put a product with no sales into the
    // matrix — and, when every row nets to zero, into `Star` at a zero median.
    // Only the ALL-zero row goes: refunds net on the refund's day while sales
    // net on the sale's, so a window's refunds can exceed its sales (negative
    // volume/revenue/margin), and volume/revenue can net to zero at a
    // different cost snapshot while margin does not. Those rows are real
    // money the medians must see; a `> 0` filter silently dropped them.
    rows.retain(|row| {
        row.total_volume != 0 || row.total_revenue_minor != 0 || row.total_margin_minor != 0
    });
    // Netting rewrites total_revenue_minor after merge_same_product_rows
    // sorted by the gross figure, so the documented revenue-descending
    // order only holds if the rows are sorted again on the net figure:
    // a product refunded below another must rank below it.
    sort_menu_rows(&mut rows);

    let median_volume = volume_median_of(&rows);
    let margin_median = margin_median_of(&rows);

    Ok(MenuEngineeringResult {
        rows,
        median_volume,
        median_margin: margin_median.high_water_mark(),
    })
}

/// Convert the inclusive store-local day window `[start_date, end_date]` into
/// the half-open UTC instant range the query compares `created_at` against.
///
/// The zone comes from `Store::tz_modifier` — the same `locations.timezone`
/// resolution every other report buckets with — so menu engineering cannot
/// disagree with the revenue screens about which day a sale fell on. A fixed
/// offset is applied to the naive local midnight: local midnight is UTC
/// midnight MINUS the offset, which is why the modifier is the negated offset.
/// SQLite formats the result as `YYYY-MM-DDTHH:MM:SS.sssZ`, byte-identical to
/// the stored `created_at` shape, so the lexicographic comparison is exact.
///
/// An unreadable connection propagates the error rather than silently
/// reporting the wrong day — the main query would fail on the same connection
/// anyway, and the pre-REP-03 fallback (bare UTC days) is exactly the defect
/// this helper exists to remove.
fn store_day_bounds(
    conn: &rusqlite::Connection,
    start_date: &str,
    end_date: &str,
) -> Result<(String, String), CoreError> {
    check_calendar_day("start_date", start_date)?;
    check_calendar_day("end_date", end_date)?;
    // A transposed window is not an empty period: both bounds are real
    // days, so the half-open range would simply match nothing and the
    // matrix would report zero medians over days that traded, with no
    // signal the bounds were swapped. Refuse it like a malformed bound.
    // Valid `YYYY-MM-DD` strings sort chronologically, so the string
    // comparison is the date comparison.
    if start_date > end_date {
        return Err(CoreError::Validation {
            field: "end_date",
            message: format!("end_date {end_date:?} is before start_date {start_date:?}"),
        });
    }
    let inverse = negate_offset(&kasirmu_core::db::Store::new(conn).tz_modifier());
    let (start_instant, end_instant) = conn.query_row(
        "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1 || 'T00:00:00Z', ?3), strftime('%Y-%m-%dT%H:%M:%fZ', ?2 || 'T00:00:00Z', ?3, '+1 day')",
        params![start_date, end_date, inverse],
        |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
            ))
        },
    )?;
    Ok((
        representable_instant("start_date", start_date, start_instant)?,
        representable_instant("end_date", end_date, end_instant)?,
    ))
}

/// Refuse a bound whose UTC instant edge cannot be written in the
/// stored `YYYY-MM-DDTHH:MM:SS.sssZ` shape the lexicographic compare
/// relies on.
///
/// A real calendar day can still have no such edge: the half-open end
/// of `9999-12-31` in a UTC store is in year 10000, which SQLite
/// `strftime` returns as NULL (surfacing as a database error), and
/// the start of `0000-01-01` in a +07:00 store is
/// `-001-12-31T17:00:00.000Z`, which sorts before every stored
/// timestamp and would silently widen the window to all history
/// before the end bound. Both are caller-bound problems, so both
/// refuse as Validation naming the bound, like a malformed or
/// reversed bound.
fn representable_instant(
    field: &'static str,
    bound: &str,
    instant: Option<String>,
) -> Result<String, CoreError> {
    let representable = instant.as_deref().is_some_and(|value| {
        let bytes = value.as_bytes();
        bytes.len() == 24
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                10 => *byte == b'T',
                13 | 16 => *byte == b':',
                19 => *byte == b'.',
                23 => *byte == b'Z',
                _ => byte.is_ascii_digit(),
            })
    });
    match instant {
        Some(value) if representable => Ok(value),
        _ => Err(CoreError::Validation {
            field,
            message: format!(
                "{field} {bound:?} has no representable UTC instant edge in the store zone"
            ),
        }),
    }
}

/// Refuse a bound that is not a real `YYYY-MM-DD` calendar day.
///
/// Twin parity with `kasirmu_core::db::reports::check_date_bound`, which
/// every core report runs at the door: SQLite date functions silently
/// NULL garbage (surfacing here as a database error from reading the
/// NULL bound) and normalise a non-existent day such as `2026-02-31`
/// into `2026-03-03`, serving a different day's money under the asked
/// label. This gate is stricter than the core shape check in one
/// respect: the day must exist, so February never rolls into March.
/// The format round-trip also refuses non-padded spellings chrono's
/// parser alone would accept (`2026-2-01`).
fn check_calendar_day(field: &'static str, value: &str) -> Result<(), CoreError> {
    let real_day = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .is_ok_and(|day| day.format("%Y-%m-%d").to_string() == value);
    if real_day {
        Ok(())
    } else {
        Err(CoreError::Validation {
            field,
            message: format!("expected a real YYYY-MM-DD calendar day, got {value:?}"),
        })
    }
}

/// The offset that turns a naive local midnight into its UTC instant.
///
/// `Store::tz_modifier` returns `+HH:MM` / `-HH:MM`; the instant is the local
/// wall time MINUS that offset, so the two signs swap. A `UTC` spelling (which
/// the modifier never returns, but a future caller might) becomes `+00:00`.
fn negate_offset(tz: &str) -> String {
    match tz.strip_prefix('+') {
        Some(rest) => format!("-{rest}"),
        None => match tz.strip_prefix('-') {
            Some(rest) => format!("+{rest}"),
            None => "+00:00".to_string(),
        },
    }
}

/// Merge rows that belong to the same product sold at different prices.
///
/// The key is `(product_id, sku, currency)`, and every component is load
/// bearing:
///
/// - `currency` (C22) — a product sold in two currencies is two different
///   amounts of money, and keying on anything that ignores the currency
///   would fuse them straight back together after the SQL had separated
///   them.
/// - `product_id` (REP-05) — the SQL resolves the identity from the
///   `sale_lines.product_id` snapshot, so two products that shared a sku
///   keep two identities. Keying on the SKU alone fused those sale eras
///   into one row carrying whichever name the current `products` row
///   happened to hold.
/// - `sku` — a product whose sku was edited after the sale keeps one row per
///   sale-time sku instead of picking one of them arbitrarily.
///
/// The folds are checked: groups that each fit `i64` can still sum past
/// it on poisoned stored rows, and that refuses with
/// [`CoreError::Validation`] naming the overflowing total rather than
/// wrapping or panicking.
fn merge_same_product_rows(
    rows: Vec<MenuEngineeringRow>,
) -> Result<Vec<MenuEngineeringRow>, CoreError> {
    let mut merged: std::collections::HashMap<(String, String, String), MenuEngineeringRow> =
        std::collections::HashMap::new();

    for row in rows {
        use std::collections::hash_map::Entry;
        match merged.entry((
            row.product_id.clone(),
            row.sku.clone(),
            row.currency.clone(),
        )) {
            Entry::Occupied(mut existing) => {
                let existing = existing.get_mut();
                // MONEY-BOUNDS: checked — each SQL group can fit i64
                // while the merged total does not (poisoned stored
                // rows). `+=` wrapped where overflow checks are off
                // and panicked where they are on; refuse instead.
                // All three totals are computed before any is stored.
                let total_volume = checked_total(
                    "total_volume",
                    existing.total_volume.checked_add(row.total_volume),
                )?;
                let total_margin_minor = checked_total(
                    "total_margin_minor",
                    existing
                        .total_margin_minor
                        .checked_add(row.total_margin_minor),
                )?;
                let total_revenue_minor = checked_total(
                    "total_revenue_minor",
                    existing
                        .total_revenue_minor
                        .checked_add(row.total_revenue_minor),
                )?;
                existing.total_volume = total_volume;
                existing.total_margin_minor = total_margin_minor;
                existing.total_revenue_minor = total_revenue_minor;
                // REP-B: keep the first-seen unit price/cost. That is the row
                // the SQL ordered first — the HIGHEST-REVENUE (price, cost)
                // point, not "the most common" as this comment used to claim.
                // The merged margin_per_unit is therefore representative of
                // the biggest price/cost point rather than of the product
                // overall; derive it from
                // total_revenue/total_volume if an average is wanted.
            }
            Entry::Vacant(entry) => {
                entry.insert(row);
            }
        }
    }

    let mut result: Vec<MenuEngineeringRow> = merged.into_values().collect();
    sort_menu_rows(&mut result);
    Ok(result)
}

/// Order rows by total revenue descending, breaking ties on the row
/// identity (`sku`, then `product_id`, then `currency`).
///
/// The tie-break is load bearing: merged rows come out of a `HashMap`,
/// so a revenue-only sort leaves equal-revenue rows in hash iteration
/// order and the same period prints a different sheet on every query.
/// Identity keys make the order a function of the data alone.
fn sort_menu_rows(rows: &mut [MenuEngineeringRow]) {
    rows.sort_by(|a, b| {
        b.total_revenue_minor
            .cmp(&a.total_revenue_minor)
            .then_with(|| a.sku.cmp(&b.sku))
            .then_with(|| a.product_id.cmp(&b.product_id))
            .then_with(|| a.currency.cmp(&b.currency))
    });
}

/// Turn a checked menu-engineering total into the query's error type.
///
/// MONEY-BOUNDS: refusal, never saturation or wrapping — a clamped or
/// wrapped report total is a wrong number that looks right. `field`
/// names the total that overflowed, matching the report suite's
/// overflow refusals (e.g. the category-breakdown grand total).
fn checked_total(field: &'static str, value: Option<i64>) -> Result<i64, CoreError> {
    value.ok_or_else(|| CoreError::Validation {
        field,
        message: format!("menu engineering {field} overflow"),
    })
}

/// The median of an integer set, as a closed integer interval.
///
/// # Why an interval, and why a threshold rather than an average
///
/// An odd-length set has a single middle element, so `lower == upper`. An
/// even-length set has two middle elements whose mean is the median only when
/// their sum is even; when it is odd the median is genuinely fractional
/// (the median of `{4, 5}` is `4.5`). Money must not become a float (O-L20),
/// so the exact bounds are kept as two integers.
///
/// The question the quadrant rule actually asks is not "what is the median"
/// but "is this row at or above it", and that has an integer answer:
/// `row >= (lower + upper) / 2` for an integer `row` is the same test as
/// `row >= ceil((lower + upper) / 2)`. `high_water_mark` is that ceil, it needs
/// no division (the two sets are the same except in their last bit), and it is
/// the single integer both this module and the screen compare against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarginMedian {
    /// Lower bound of the median; equals `upper` for an odd-length set.
    lower: i64,
    /// Upper bound of the median; equals `lower` for an odd-length set.
    upper: i64,
}

impl MarginMedian {
    /// A median known to be exactly `value` — an odd-length median, or an
    /// even-length one whose two middle values are equal.
    #[must_use]
    pub fn point(value: i64) -> Self {
        Self {
            lower: value,
            upper: value,
        }
    }

    /// The empty-set median: both bounds zero, matching the historical
    /// `0.0` sentinel and `Money`'s additive identity.
    #[must_use]
    pub fn zero() -> Self {
        Self::point(0)
    }

    /// The two bounds as `(lower, upper)`, lower ≤ upper.
    #[must_use]
    pub fn lower_upper(self) -> (i64, i64) {
        (self.lower, self.upper)
    }

    /// The smallest integer that is at or above this median — its ceil.
    ///
    /// This is the value a scalar reader must compare against, and the one
    /// `median_margin` carries. For an integer row that comparison is exactly
    /// "at or above the exact median": `row >= mean` and `row >= ceil(mean)`
    /// agree for every integer `row`, so no boundary case differs from the
    /// `f64` code that previously computed `row as f64 >= mean`.
    ///
    /// Because `lower <= upper`, the ceil is `upper` whenever the two bounds
    /// straddle a half unit, and the common value otherwise. No addition, so
    /// no overflow anywhere on the `i64` range: the old mean computation
    /// added the two middle values, which could overflow even though the
    /// median itself never can.
    #[must_use]
    pub fn high_water_mark(self) -> i64 {
        self.ceil_of_mean()
    }

    /// Build the median from two known bounds, in either order.
    ///
    /// Accepts a reversed pair and normalises it, so a caller reconstructing a
    /// median from stored data cannot invert the comparison.
    #[must_use]
    pub fn from_bounds(lower: i64, upper: i64) -> Self {
        Self {
            lower: lower.min(upper),
            upper: lower.max(upper),
        }
    }

    /// `ceil((lower + upper) / 2)` without ever forming the sum.
    ///
    /// `lower + upper` would overflow for a large opposite pair
    /// (`i64::MIN` with `i64::MAX - 1`), and so would `upper - lower`; the
    /// mean itself is always representable, since it cannot exceed either
    /// bound. So the halves are taken separately:
    ///
    /// ```text
    /// ceil((a + b) / 2) = floor(a / 2) + floor(b / 2) + (a odd || b odd)
    /// ```
    ///
    /// `>> 1` on `i64` is an arithmetic shift, which IS floor division by two
    /// for negatives (unlike `/ 2`, which truncates toward zero), and `& 1` is
    /// the low bit, so the odd test is sign-correct. No operation in here can
    /// overflow: halving moves inward and the sum of two halves of `a <= b`
    /// cannot exceed `b`.
    fn ceil_of_mean(self) -> i64 {
        let a = self.lower;
        let b = self.upper;
        let halves = (a >> 1) + (b >> 1);
        if (a & 1) != 0 || (b & 1) != 0 {
            halves + 1
        } else {
            halves
        }
    }
}

/// Median of a slice of integer-valued items, extracted by `extract`.
///
/// An empty slice yields the zero interval.
/// Uses `select_nth_unstable` in $O(n)$ time rather than a full $O(n \log n)$ sort (O-M55).
fn median_of<T>(items: &[T], extract: impl Fn(&T) -> i64) -> MarginMedian {
    if items.is_empty() {
        return MarginMedian::zero();
    }

    let mut values: Vec<i64> = items.iter().map(extract).collect();
    let len = values.len();
    let mid = len / 2;

    if len.is_multiple_of(2) {
        values.select_nth_unstable(mid);
        let upper = values[mid];
        let lower = *values[..mid].iter().max().unwrap_or(&upper);
        MarginMedian { lower, upper }
    } else {
        values.select_nth_unstable(mid);
        MarginMedian::point(values[mid])
    }
}

/// Median total volume across the rows, in units.
fn volume_median_of(rows: &[MenuEngineeringRow]) -> i64 {
    // Volume is a count and always an integer, so its threshold is its ceil_of_mean.
    median_of(rows, |r| r.total_volume).high_water_mark()
}

/// Exact median of the rows' total contribution margin, in minor units.
fn margin_median_of(rows: &[MenuEngineeringRow]) -> MarginMedian {
    median_of(rows, |r| r.total_margin_minor)
}

/// Classify a product into a menu engineering quadrant based on median
/// thresholds.
///
/// `volume` is sold units and `margin_minor` is contribution margin in minor
/// units; both are integers, and so are the medians they are compared
/// against (O-L20 — no money value in this crate is a float).
///
/// # Boundary semantics
///
/// "High" means **at or above** the median, so a product exactly on the
/// median is high: equal volume *and* equal margin is a `Star`, and
/// `classify_quadrant(m, m)` is a `Star` for every `m`.
///
/// For an even-length product set the exact median may fall between two
/// integers: products with margins `{4, 5}` have a median of `4.5`, so a
/// margin of `4` is **below** it (low) and `5` is above it (high). This
/// function gets that right without a float by comparing against the ceil of
/// the median, which for an integer margin is the same test — see
/// `MarginMedian`.
///
/// The published `MenuEngineeringResult::median_margin` is that same ceil, so
/// a caller applying `margin_minor >= median_margin` — as the menu
/// engineering screen does — reproduces this function's answer for every row.
pub fn classify_quadrant(
    volume: i64,
    margin_minor: i64,
    median_volume: i64,
    margin_median: MarginMedian,
) -> MenuQuadrant {
    let volume_high = volume >= median_volume;
    let margin_high = margin_minor >= margin_median.high_water_mark();

    match (volume_high, margin_high) {
        (true, true) => MenuQuadrant::Star,
        (true, false) => MenuQuadrant::Plowhorse,
        (false, true) => MenuQuadrant::Puzzle,
        (false, false) => MenuQuadrant::Dog,
    }
}

/// Classify a product using an exact margin-median interval.
///
/// Identical to `classify_quadrant` for the same median, spelled with the raw
/// `(lower, upper)` pair so a caller holding
/// `MenuEngineeringResult::median_margin_range`'s output — or `(m, m)` for a
/// known integer median — does not have to know about the internal type.
///
/// Note what "exact" does *not* mean here: a margin strictly inside
/// `[lower, upper]` is already below the mean when the two bounds differ
/// (`4` against `{4, 5}` is below `4.5`), so it is low. The interval buys
/// exactness for the *median*, not a wider high band.
pub fn classify_quadrant_with_range(
    volume: i64,
    margin_minor: i64,
    median_volume: i64,
    margin_median: (i64, i64),
) -> MenuQuadrant {
    let (lower, upper) = margin_median;
    classify_quadrant(
        volume,
        margin_minor,
        median_volume,
        MarginMedian::from_bounds(lower, upper),
    )
}

/// Generate a human-readable recommendation for a menu quadrant.
pub fn quadrant_recommendation(quadrant: MenuQuadrant) -> &'static str {
    match quadrant {
        MenuQuadrant::Star => "Promote Star — high volume & high margin. Feature prominently.",
        MenuQuadrant::Plowhorse => {
            "Increase Price on Plowhorse — high volume but low margin. Raise price or reduce cost."
        }
        MenuQuadrant::Puzzle => {
            "Reposition Puzzle — low volume but high margin. Improve visibility or bundle."
        }
        MenuQuadrant::Dog => "Remove Dog — low volume & low margin. Consider delisting.",
    }
}

#[cfg(test)]
#[path = "menu_engineering_tests.rs"]
mod tests;

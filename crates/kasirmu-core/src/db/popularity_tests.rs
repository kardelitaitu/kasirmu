// P2-5: `float_cmp` assertions on exact values the code produces by
// construction — a fully-attributed percentile is exactly 1.0, a zero trend
// is exactly 0.0, a 100% margin is exactly 100.0, and a parsed coordinate is
// the literal it was written as. These are equality assertions, not
// approximate comparisons: an epsilon would make each one WEAKER by accepting
// values it should reject.
#![allow(clippy::float_cmp)]

use super::*;
use crate::migrations;
use chrono::Datelike;

fn fresh() -> rusqlite::Connection {
    migrations::fresh_db()
}

fn seed_product(conn: &rusqlite::Connection, sku: &str) -> String {
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) \
         VALUES (?1, ?2, ?2, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, sku],
    )
    .unwrap();
    id
}

#[test]
fn record_product_search_writes_ledger_and_recomputes() {
    let conn = fresh();
    seed_product(&conn, "SKU-A");
    let store = Store::new(&conn);

    store.record_product_search("SKU-A").unwrap();

    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM product_activity WHERE sku = 'SKU-A' AND event_type = 'search'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "search event must write exactly one ledger row");

    let score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'SKU-A'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // Search weight (0.3) × smoothed search raw — with zero means the
    // smoothed value is 0, so the score reflects only the search signal.
    assert!(score > 0.0, "score must move after a search event");
}

#[test]
fn update_product_attributes_writes_edit_ledger_row() {
    let conn = fresh();
    seed_product(&conn, "SKU-B");
    let store = Store::new(&conn);

    store
        .update_product_attributes(
            "SKU-B",
            &crate::db::UpdateProductAttributes {
                cost_minor: Some(500),
                brand: Some(Some("Acme".into())),
                rack_location: None,
                notes: None,
                unit: None,
                is_active: None,
                default_supplier_id: None,
            },
        )
        .unwrap();

    let edits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM product_activity WHERE sku = 'SKU-B' AND event_type = 'edit'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        edits, 1,
        "product update must write an edit signal (ADR #37 D2)"
    );

    let cost: i64 = conn
        .query_row(
            "SELECT cost_minor FROM products WHERE sku = 'SKU-B'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cost, 500);
}

#[test]
fn full_pass_backfills_scores_from_sale_lines() {
    let conn = fresh();
    let pid = seed_product(&conn, "SKU-SOLD");
    // A completed sale with 4 units, plus a pending sale that must NOT
    // count (only completed sales feed the sales signal).
    // Use today's timestamp so the sales land inside the 90-day decay
    // window (a 2025 seed would be filtered out by the formula).
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(
        &format!(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('sale-1', 4000, 'USD', 1, 'completed', '{now}', '{now}'),
            ('sale-2', 3000, 'USD', 1, 'pending',   '{now}', '{now}');
             INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('sl-1', 'sale-1', 'SKU-SOLD', 4, 1000, 4000, 'USD', 1),
            ('sl-2', 'sale-2', 'SKU-SOLD', 3, 1000, 3000, 'USD', 1);"
        ),
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        params![pid, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'SKU-SOLD'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        score > 0.0,
        "sold product must get a positive score after backfill"
    );

    let pending_influence: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'SKU-SOLD'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    // Only completed sales feed the signal; the score must equal the
    // 4-unit backfill, not the 7-unit (pending-included) figure.
    // Breadth-scaled raw: 4 completed units across 1 distinct sale.
    let sales_raw = crate::popularity::decayed_sum(&[DayCount {
        days_ago: 0,
        count: 4,
    }]) * crate::popularity::breadth_factor(1);
    // The pending sale's 3 units must NOT inflate the signal: the score
    // can at most reflect the 4 completed units (smoothing toward the
    // catalog mean can only shrink it, never grow it past the raw).
    let seven_units = crate::popularity::decayed_sum(&[DayCount {
        days_ago: 0,
        count: 7,
    }]) * crate::popularity::breadth_factor(2);
    let score_raw_share = crate::popularity::WEIGHT_SALES * sales_raw;
    assert!(
        score_raw_share <= pending_influence + 1e-9
            && pending_influence < crate::popularity::WEIGHT_SALES * seven_units,
        "backfilled score must reflect completed sales only (pending excluded)"
    );
}

fn seed_category(conn: &rusqlite::Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) \
         VALUES (?1, ?2, '#06b6d4', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, name],
    )
    .unwrap();
}

/// Seed a product in a category with `units` sold today (completed sale).
fn seed_sold_in_category(
    conn: &rusqlite::Connection,
    sku: &str,
    category: Option<&str>,
    units: i64,
) {
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) \
         VALUES (?1, ?2, ?2, 1000, 'USD', ?3, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, sku, category],
    )
    .unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
         (?1, ?2, 'USD', 1, 'completed', ?3, ?3)",
        params![format!("sale-{sku}"), units * 1000, now],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         (?1, ?2, ?3, ?4, 1000, ?5, 'USD', 1)",
        params![format!("sl-{sku}"), format!("sale-{sku}"), sku, units, units * 1000],
    )
    .unwrap();
}

#[test]
fn full_pass_smooths_toward_category_mean_not_catalog_mean() {
    // A hot category (5 × 100 units) inflates the catalog mean to 63.125.
    // Global smoothing then pulls the LOWEST-evidence product up hardest
    // (closest to the inflated mean), inverting the ranking inside the
    // quiet category — the 1-unit seller would outrank the 2-unit seller.
    // Per-category means keep the ordering honest: 2 units beats 1 unit
    // within the quiet category.
    let conn = fresh();
    seed_category(&conn, "cat-hot", "Hot");
    seed_category(&conn, "cat-quiet", "Quiet");
    for i in 0..5 {
        seed_sold_in_category(&conn, &format!("HOT-{i}"), Some("cat-hot"), 100);
    }
    seed_sold_in_category(&conn, "QUIET-2", Some("cat-quiet"), 2);
    seed_sold_in_category(&conn, "QUIET-1", Some("cat-quiet"), 1);
    // An uncategorized product uses the global fallback.
    seed_sold_in_category(&conn, "NO-CAT", None, 2);

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let score = |sku: &str| -> f64 {
        conn.query_row(
            "SELECT popularity_score FROM products WHERE sku = ?1",
            params![sku],
            |r| r.get(0),
        )
        .unwrap()
    };
    let (two, one) = (score("QUIET-2"), score("QUIET-1"));
    assert!(
        two > one,
        "within the quiet category the 2-unit seller must outrank the \
         1-unit seller (two={two}, one={one})"
    );
    // Reference: the catalog-mean blend inverts that ordering — the
    // whole pathology per-category popularity fixes. The catalog mean is
    // the breadth-scaled average: 5×100, 2, 1, and 2 units, each sold in
    // one transaction → (5·100 + 2 + 1 + 2)·ln2 / 8.
    let catalog_mean = (5.0 * 100.0 + 2.0 + 1.0 + 2.0) * std::f64::consts::LN_2 / 8.0;
    let global_two = crate::popularity::compute_score(
        &[DayCount {
            days_ago: 0,
            count: 2,
        }],
        1,
        &[],
        &[],
        catalog_mean,
        0.0,
        0.0,
    );
    let global_one = crate::popularity::compute_score(
        &[DayCount {
            days_ago: 0,
            count: 1,
        }],
        1,
        &[],
        &[],
        catalog_mean,
        0.0,
        0.0,
    );
    assert!(
        global_one > global_two,
        "catalog-mean blend must invert the ordering (one={global_one}, two={global_two})"
    );
    // Uncategorized falls back to the global mean (identical inputs to
    // the catalog blend above).
    let no_cat = score("NO-CAT");
    assert!(
        (no_cat - global_two).abs() < 1e-9,
        "uncategorized must use the global mean, not the quiet category's \
         (no-cat={no_cat}, expected={global_two})"
    );
    // The hot category still ranks highest.
    let hot = score("HOT-0");
    assert!(hot > two, "hot category must still outrank the quiet one");
}

#[test]
fn single_sku_recompute_uses_cached_category_means() {
    let conn = fresh();
    seed_category(&conn, "cat-hot", "Hot");
    seed_category(&conn, "cat-quiet", "Quiet");
    for i in 0..5 {
        seed_sold_in_category(&conn, &format!("HOT-{i}"), Some("cat-hot"), 100);
    }
    seed_sold_in_category(&conn, "QUIET-1", Some("cat-quiet"), 2);

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let full_pass_score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // A later single-SKU recompute (e.g. after a search event) must
    // reproduce the same category-relative score via the JSON cache.
    store.recompute_popularity("QUIET-1").unwrap();
    let after: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (full_pass_score - after).abs() < 1e-9,
        "single-SKU recompute must reuse the category means \
         (full-pass={full_pass_score}, recomputed={after})"
    );
}

#[test]
fn a_db_failure_in_the_category_probe_does_not_score_against_the_global_mean() {
    let conn = fresh();
    seed_category(&conn, "cat-hot", "Hot");
    seed_category(&conn, "cat-quiet", "Quiet");
    for i in 0..5 {
        seed_sold_in_category(&conn, &format!("HOT-{i}"), Some("cat-hot"), 100);
    }
    seed_sold_in_category(&conn, "QUIET-1", Some("cat-quiet"), 2);

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let full_pass_score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // Pin the healthy path first: the category cache exists and a single-SKU
    // recompute reproduces the full-pass score. If the cache were absent the
    // fault test below would "pass" for the wrong reason (global mean either
    // way), so this guard makes the pin explicit.
    store.recompute_popularity("QUIET-1").unwrap();

    // Force a REAL fault in sku_means' category probe. Under the old
    // `.ok().flatten()` the failure collapsed to `None` — "this product has
    // no category" — so the SKU was silently scored against the GLOBAL mean
    // instead of its category's, and `recompute_popularity` reported success
    // with a different score. Renaming only the column the probe reads keeps
    // the failure the probe's own rather than a later statement's.
    conn.execute_batch("ALTER TABLE products RENAME COLUMN category_id TO category_id_hidden;")
        .unwrap();

    let err = store
        .recompute_popularity("QUIET-1")
        .expect_err("a DB failure must not silently score against the global mean");
    assert!(
        matches!(err, CoreError::Db(_)),
        "the category probe must surface the DB fault, got {err:?}"
    );

    // And the stored score must be untouched: the failed recompute must not
    // have written a global-mean score over the category-mean one.
    let after: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (full_pass_score - after).abs() < 1e-9,
        "the failed recompute must leave the category-mean score in place \
         (stored={after}, full-pass={full_pass_score})"
    );
}

#[test]
fn a_db_failure_reading_the_means_cache_does_not_score_against_zero_means() {
    let conn = fresh();
    seed_category(&conn, "cat-quiet", "Quiet");
    seed_sold_in_category(&conn, "QUIET-1", Some("cat-quiet"), 2);

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let full_pass_score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // Pin the healthy path first: with the cache intact the single-SKU
    // recompute reproduces the full-pass score, so a later mismatch is the
    // fault's doing rather than a pre-existing divergence.
    store.recompute_popularity("QUIET-1").unwrap();

    // Fault the settings read that supplies EVERY smoothing mean. Under the
    // current `.ok()` the failure collapses to `None`, which is
    // indistinguishable from "this cache key was never written": the SKU is
    // scored against 0.0 means — the fresh-DB path — and the recompute
    // reports `Ok(())`. Renaming only the column the read touches keeps the
    // failure the read's own rather than a later statement's.
    conn.execute_batch("ALTER TABLE settings RENAME COLUMN value TO value_hidden;")
        .unwrap();

    let err = store
        .recompute_popularity("QUIET-1")
        .expect_err("a settings-read fault must not silently score against zero means");
    assert!(
        matches!(err, CoreError::Db(_)),
        "the means-cache read must surface the DB fault, got {err:?}"
    );

    // And the stored score must be untouched: the failed recompute must not
    // have written a zero-mean score over the cached-mean one.
    let after: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'QUIET-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        (full_pass_score - after).abs() < 1e-9,
        "the failed recompute must leave the cached-mean score in place \
         (stored={after}, full-pass={full_pass_score})"
    );
}

#[test]
fn a_failed_full_pass_does_not_advance_the_means_cache() {
    // The full pass refreshes the cached smoothing means and the materialized
    // scores together — they are two views of one pass. Persisting the means
    // before the score write means a mid-pass failure leaves the cache ahead
    // of the catalog: every later single-SKU recompute would smooth against
    // means that no stored score was built from, until the next full pass
    // happens to succeed. AGENTS.md puts SQLite writes in one transaction;
    // this pass is the case that needs it.
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_category(&conn, "cat-b", "B");
    seed_sold_in_category(&conn, "A-1", Some("cat-a"), 2);
    seed_sold_in_category(&conn, "B-1", Some("cat-b"), 100);

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let mean_before: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'popularity.mean.sales'",
            [],
            |r| r.get(0),
        )
        .unwrap();

    // Change the catalog so the next pass WOULD cache a different mean.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
         ('s-late', 200000, 'USD', 1, 'completed', '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         ('sl-late', 's-late', 'A-1', 200, 1000, 200000, 'USD', 1);"
    ))
    .unwrap();

    // Make the score write fail and only the score write: a trigger on the
    // UPDATE the pass performs inside its transaction.
    conn.execute_batch(
        "CREATE TRIGGER fail_score_update BEFORE UPDATE ON products
         BEGIN SELECT RAISE(ABORT, 'score write blocked'); END;",
    )
    .unwrap();

    store
        .recompute_all_popularity()
        .expect_err("the blocked score write must fail the pass");

    let mean_after: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'popularity.mean.sales'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        mean_after, mean_before,
        "a failed pass must not persist means that no stored score was built from"
    );
}

#[test]
fn category_popularity_ranks_categories_and_top_products() {
    let conn = fresh();
    seed_category(&conn, "cat-hot", "Hot");
    seed_category(&conn, "cat-quiet", "Quiet");
    for (sku, cat, score) in [
        ("HOT-A", "cat-hot", 9.0),
        ("HOT-B", "cat-hot", 5.0),
        ("HOT-C", "cat-hot", 3.0),
        ("HOT-D", "cat-hot", 1.0),
        ("QUIET-1", "cat-quiet", 4.0),
        ("QUIET-2", "cat-quiet", 2.0),
        ("NO-CAT", "", 6.0),
    ] {
        let id = uuid::Uuid::now_v7().to_string();
        let cat = if cat.is_empty() { None } else { Some(cat) };
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
             popularity_score, created_at, updated_at) VALUES (?1, ?2, ?2, 1000, 'USD', \
             ?3, ?4, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku, cat, score],
        )
        .unwrap();
    }

    let store = Store::new(&conn);
    let rows = store.category_popularity(3).unwrap();

    // Catalog mean = (9+5+3+1+4+2+6)/7 = 4.2857…
    assert_eq!(rows.len(), 3, "hot, quiet, and the uncategorized bucket");

    let hot = rows.iter().find(|r| r.category_id == "cat-hot").unwrap();
    assert_eq!(hot.category_name.as_deref(), Some("Hot"));
    assert_eq!(hot.product_count, 4);
    assert!((hot.mean_score - 4.5).abs() < 1e-9);
    assert!((hot.catalog_ratio - 4.5 / (30.0 / 7.0)).abs() < 1e-9);
    // Top-3 limited to 3, ranked by score with SKU tiebreak.
    let top: Vec<(&str, i64, f64)> = hot
        .top_products
        .iter()
        .map(|t| (t.sku.as_str(), t.rank, t.percentile))
        .collect();
    assert_eq!(
        top,
        vec![
            ("HOT-A", 1, 1.0),
            ("HOT-B", 2, 2.0 / 3.0),
            ("HOT-C", 3, 1.0 / 3.0)
        ]
    );

    let uncat = rows.iter().find(|r| r.category_id.is_empty()).unwrap();
    assert_eq!(uncat.category_name, None);
    assert_eq!(uncat.product_count, 1);
    // Single-product category: percentile is 1.0 by definition.
    assert_eq!(uncat.top_products[0].percentile, 1.0);

    // Categories sort by mean score descending: hot (4.5) > uncat (6.0)?
    // No — the uncategorized bucket's mean is 6.0, so it ranks first.
    assert_eq!(rows[0].category_id, "");
    assert_eq!(rows[1].category_id, "cat-hot");
    assert_eq!(rows[2].category_id, "cat-quiet");
    assert!((rows[2].mean_score - 3.0).abs() < 1e-9);

    // top_per_category=1 keeps only the leader.
    let one = store.category_popularity(1).unwrap();
    let hot_one = one.iter().find(|r| r.category_id == "cat-hot").unwrap();
    assert_eq!(hot_one.top_products.len(), 1);
    assert_eq!(hot_one.top_products[0].sku, "HOT-A");
}

#[test]
fn category_popularity_trend_buckets_daily_and_scores() {
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_category(&conn, "cat-b", "B");
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let yesterday = chrono::Utc::now()
        .checked_sub_signed(chrono::Duration::days(1))
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(
        &format!(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) VALUES
            ('p-1', 'A-1', 'A one', 1000, 'USD', 'cat-a', '{now}', '{now}'),
            ('p-2', 'A-2', 'A two', 1000, 'USD', 'cat-a', '{now}', '{now}'),
            ('p-3', 'B-1', 'B one', 1000, 'USD', 'cat-b', '{now}', '{now}');
            INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('s1', 2000, 'USD', 1, 'completed', '{now}', '{now}'),
            ('s2', 1000, 'USD', 1, 'completed', '{yesterday}', '{yesterday}'),
            ('s3', 3000, 'USD', 1, 'completed', '{now}', '{now}');
            INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('sl1', 's1', 'A-1', 2, 1000, 2000, 'USD', 1),
            ('sl2', 's2', 'A-2', 1, 1000, 1000, 'USD', 1),
            ('sl3', 's3', 'B-1', 3, 1000, 3000, 'USD', 1);"
        ),
    )
    .unwrap();
    // Cache means via a full pass so single-point scores smooth
    // consistently with the rest of the system.
    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let today = chrono::Utc::now().date_naive().to_string();
    let yesterday_s = chrono::Utc::now()
        .checked_sub_signed(chrono::Duration::days(1))
        .unwrap()
        .date_naive()
        .to_string();
    let points = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();

    // Only (period, category) pairs with activity produce points:
    // cat-a sold both days, cat-b only today (uncategorized never sold).
    // Within a period, categories sort by mean-score rank (cat-b first).
    let keys: Vec<(&str, &str)> = points
        .iter()
        .map(|p| (p.period_start.as_str(), p.category_id.as_str()))
        .collect();
    assert_eq!(
        keys,
        vec![
            (yesterday_s.as_str(), "cat-a"),
            (today.as_str(), "cat-b"),
            (today.as_str(), "cat-a"),
        ]
    );

    let a_today = points
        .iter()
        .find(|p| p.period_start == today && p.category_id == "cat-a")
        .unwrap();
    assert_eq!(a_today.units_sold, 2);
    assert_eq!(a_today.distinct_transactions, 1);
    assert_eq!(a_today.searches, 0);
    assert_eq!(a_today.edits, 0);
    assert!(a_today.score > 0.0, "sales-driven period score must be > 0");

    let b_today = points
        .iter()
        .find(|p| p.period_start == today && p.category_id == "cat-b")
        .unwrap();
    assert!(b_today.score > a_today.score, "3 units must beat 2 units");
}

#[test]
fn category_popularity_trend_monthly_and_top_limit() {
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_category(&conn, "cat-b", "B");
    for (sku, cat, score) in [
        ("A-1", "cat-a", 8.0),
        ("A-2", "cat-a", 6.0),
        ("B-1", "cat-b", 2.0),
        ("C-1", "", 9.0),
    ] {
        let id = uuid::Uuid::now_v7().to_string();
        let cat = if cat.is_empty() { None } else { Some(cat) };
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
             popularity_score, created_at, updated_at) VALUES (?1, ?2, ?2, 1000, 'USD', \
             ?3, ?4, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku, cat, score],
        )
        .unwrap();
    }
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
         ('s1', 1000, 'USD', 1, 'completed', '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         ('sl1', 's1', 'A-1', 1, 1000, 1000, 'USD', 1);"
    ))
    .unwrap();

    let store = Store::new(&conn);
    let points = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "monthly", 2)
        .unwrap();

    // Top 2 categories by mean score: uncategorized (9.0) and cat-a
    // (7.0) — cat-b (2.0) is excluded. Only cat-a has a sales point.
    let cats: Vec<&str> = points.iter().map(|p| p.category_id.as_str()).collect();
    assert_eq!(cats, vec!["cat-a"], "only top categories appear");
    assert_eq!(
        points[0].period_start,
        chrono::Utc::now().date_naive().format("%Y-%m").to_string(),
        "monthly bucket is YYYY-MM"
    );
    assert_eq!(points[0].units_sold, 1);
}

#[test]
fn weekly_trend_buckets_a_sunday_with_the_week_it_starts() {
    // Weekly trend buckets are Sunday-start, so the Sunday at a week boundary
    // belongs to the week it OPENS, not to the one that just ended. The idiom
    // `'weekday 0', '-7 days'` puts the boundary day itself in the previous
    // week — the same defect `weekly_revenue` documents for its own
    // `'weekday 1', '-7 days'` form and fixes by shifting first
    // (`'-6 days', 'weekday 1'`). A Sunday sale is therefore reported a week
    // early, on its own week's chart, and the two implementations agree on the
    // wrong answer (the Postgres twin mirrors this idiom).
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) \
         VALUES (?1, 'A-1', 'A one', 1000, 'USD', 'cat-a', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
    // 2026-08-09 is a Sunday; 2026-08-10 is the Monday that follows it, so
    // both sales are inside the single week that Sunday opens.
    for (i, (day, units)) in [("2026-08-09", 3_i64), ("2026-08-10", 4)]
        .iter()
        .enumerate()
    {
        let ts = chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d")
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
             (?1, ?2, 'USD', 1, 'completed', ?3, ?3)",
            params![format!("sale-{i}"), units * 1000, ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
             (?1, ?2, 'A-1', ?3, 1000, ?4, 'USD', 1)",
            params![format!("sl-{i}"), format!("sale-{i}"), units, units * 1000],
        )
        .unwrap();
    }

    let store = Store::new(&conn);
    let points = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "weekly", 5)
        .unwrap();

    let keys: Vec<&str> = points.iter().map(|p| p.period_start.as_str()).collect();
    assert_eq!(
        keys,
        vec!["2026-08-09"],
        "the Sunday and the Monday after it are one week, labelled by its Sunday"
    );
    assert_eq!(points[0].units_sold, 7);
}

#[test]
fn category_forecast_projects_next_period_from_trend_series() {
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_category(&conn, "cat-b", "B");
    let mk = |sku: &str, cat: &str, days_ago: i64, units: i64| {
        let id = uuid::Uuid::now_v7().to_string();
        let ts = chrono::Utc::now()
            .checked_sub_signed(chrono::Duration::days(days_ago))
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) \
             VALUES (?1, ?2, ?2, 1000, 'USD', ?3, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku, cat],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
             (?1, ?2, 'USD', 1, 'completed', ?3, ?3)",
            params![format!("sale-{sku}"), units * 1000, ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
             (?1, ?2, ?3, ?4, 1000, ?5, 'USD', 1)",
            params![format!("sl-{sku}"), format!("sale-{sku}"), sku, units, units * 1000],
        )
        .unwrap();
    };
    // cat-a: 10 → 12 → 14 → 16 units over the last 4 days (slope 2).
    mk("A-0", "cat-a", 3, 10);
    mk("A-1", "cat-a", 2, 12);
    mk("A-2", "cat-a", 1, 14);
    mk("A-3", "cat-a", 0, 16);
    // cat-b: flat 5 units a day.
    mk("B-0", "cat-b", 3, 5);
    mk("B-1", "cat-b", 2, 5);
    mk("B-2", "cat-b", 1, 5);
    mk("B-3", "cat-b", 0, 5);

    let store = Store::new(&conn);
    let rows = store
        .category_forecast("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();

    let a = rows.iter().find(|r| r.category_id == "cat-a").unwrap();
    assert_eq!(a.forecast_units, 18, "10,12,14,16 → next = 18");
    assert!((a.trend_per_period - 2.0).abs() < 1e-9);
    assert!((a.recent_avg_units - 13.0).abs() < 1e-9);

    let b = rows.iter().find(|r| r.category_id == "cat-b").unwrap();
    assert_eq!(b.forecast_units, 5, "flat series → 5");
    assert_eq!(b.trend_per_period, 0.0);

    // Sorted by forecast descending: cat-a (18) before cat-b (5).
    assert_eq!(rows[0].category_id, "cat-a");
    assert_eq!(rows[1].category_id, "cat-b");
}

#[test]
fn category_forecast_monthly_series_projects_next_month() {
    // The forecast is reachable at every granularity the trend accepts:
    // the bridge's `validate_trend_args` admits `daily`/`weekly`/`monthly`
    // (`TREND_GRANULARITIES`) and `ui/src/api/reports.ts` types the arg the
    // same way, so a monthly series must project a next-month figure like
    // the others. The month keys come from the trend bucket — `YYYY-MM` for
    // monthly, not the `YYYY-MM-DD` the daily/weekly buckets emit — so the
    // series builder must understand both shapes.
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) \
         VALUES (?1, 'A-1', 'A one', 1000, 'USD', 'cat-a', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
    // 10 → 12 → 14 units in three consecutive months (slope 2/period).
    for (i, units) in [10_i64, 12, 14].iter().enumerate() {
        let ts = chrono::NaiveDate::from_ymd_opt(2026, 5 + i as u32, 15)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
             (?1, ?2, 'USD', 1, 'completed', ?3, ?3)",
            params![format!("sale-{i}"), units * 1000, ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
             (?1, ?2, 'A-1', ?3, 1000, ?4, 'USD', 1)",
            params![format!("sl-{i}"), format!("sale-{i}"), units, units * 1000],
        )
        .unwrap();
    }

    let store = Store::new(&conn);
    let rows = store
        .category_forecast("2000-01-01", "2099-12-31", "monthly", 5)
        .unwrap();

    assert_eq!(rows.len(), 1, "one category with sales history");
    let a = &rows[0];
    assert_eq!(a.category_id, "cat-a");
    assert_eq!(
        a.forecast_units, 16,
        "10 → 12 → 14 units per month must project 16 for the next month"
    );
    assert!((a.trend_per_period - 2.0).abs() < 1e-9);
    assert!((a.recent_avg_units - 12.0).abs() < 1e-9);
}

#[test]
fn category_forecast_daily_weekend_seasonality() {
    // Two flat weeks with a weekend boost: Mon–Fri 6, Sat–Sun 12. The
    // next-day projection must respect the target weekday (a Monday
    // stays weak, a Sunday stays strong) instead of the flat mean 8.
    let conn = fresh();
    seed_category(&conn, "cat-s", "S");
    let start = chrono::NaiveDate::from_ymd_opt(2026, 8, 3).unwrap(); // Monday
    for i in 0..14 {
        let d = start + chrono::Duration::days(i);
        let dow = d.weekday().num_days_from_monday();
        let units = if dow >= 5 { 12 } else { 6 };
        let id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, created_at, updated_at) \
             VALUES (?1, ?2, ?2, 1000, 'USD', 'cat-s', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, format!("S-{i}")],
        )
        .unwrap();
        let ts = d
            .and_hms_opt(12, 0, 0)
            .unwrap()
            .and_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
             (?1, ?2, 'USD', 1, 'completed', ?3, ?3)",
            params![format!("sale-S-{i}"), units * 1000, ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
             (?1, ?2, ?3, ?4, 1000, ?5, 'USD', 1)",
            params![format!("sl-S-{i}"), format!("sale-S-{i}"), format!("S-{i}"), units, units * 1000],
        )
        .unwrap();
    }

    let store = Store::new(&conn);
    let rows = store
        .category_forecast("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    // Last day is a Sunday (2026-08-16 + …): the next day is Monday.
    // Two flat weeks → slope 0, forecast = mean × index[Mon] = 6.
    let last = start + chrono::Duration::days(13); // Sunday
    let next = last + chrono::Duration::days(1); // Monday
    assert_eq!(
        next.weekday().num_days_from_monday(),
        0,
        "next day is Monday"
    );
    assert_eq!(row.forecast_units, 6, "Monday projection must stay weak");
    // (10×6 + 4×12) / 14 = 108/14 ≈ 7.714.
    assert!((row.recent_avg_units - 108.0 / 14.0).abs() < 1e-9);
}

#[test]
fn category_forecast_empty_catalog() {
    let conn = fresh();
    let store = Store::new(&conn);
    let rows = store
        .category_forecast("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();
    assert!(rows.is_empty());
}

#[test]
fn category_popularity_empty_catalog() {
    let conn = fresh();
    let store = Store::new(&conn);
    let rows = store.category_popularity(3).unwrap();
    assert!(rows.is_empty(), "no products → no category rows");
}

#[test]
fn breadth_weighting_ranks_spread_over_single_bulk_sale() {
    // Same volume (10 units), same day: 10 units in one sale vs 10 units
    // spread across 5 different customers. The spread seller must
    // outrank the bulk seller (ADR #37 D6 reach-over-bulk).
    let conn = fresh();
    for sku in ["BULK", "SPREAD"] {
        let id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) \
             VALUES (?1, ?2, ?2, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku],
        )
        .unwrap();
    }
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut batch = String::default();
    // BULK: one sale of 10 units.
    batch.push_str(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
         ('s-bulk', 10000, 'USD', 1, 'completed', '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         ('sl-bulk', 's-bulk', 'BULK', 10, 1000, 10000, 'USD', 1);"
    ));
    // SPREAD: five sales of 2 units each.
    for i in 0..5 {
        batch.push_str(&format!(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
             ('s-spread-{i}', 2000, 'USD', 1, 'completed', '{now}', '{now}');
             INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
             ('sl-spread-{i}', 's-spread-{i}', 'SPREAD', 2, 1000, 2000, 'USD', 1);"
        ));
    }
    conn.execute_batch(&batch).unwrap();

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let score = |sku: &str| -> f64 {
        conn.query_row(
            "SELECT popularity_score FROM products WHERE sku = ?1",
            params![sku],
            |r| r.get(0),
        )
        .unwrap()
    };
    let (spread, bulk) = (score("SPREAD"), score("BULK"));
    assert!(
        spread > bulk,
        "same volume across more customers must rank higher \
         (spread={spread}, bulk={bulk})"
    );
}

#[test]
fn full_pass_ranks_backfilled_edit_events_by_recency() {
    // Day-one upgrade: migration 134 seeded one synthetic edit event per
    // recently-touched product at its last update. With zero sales and
    // zero searches the full pass must rank the most-recently managed
    // product first, a product last touched 80 days ago below the
    // catalog mean (stale), and an untouched product exactly at it.
    let conn = fresh();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let ts = |days_ago: i64| {
        chrono::Utc::now()
            .checked_sub_signed(chrono::Duration::days(days_ago))
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    };
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p-a', 'SKU-A', 'Managed today',    1000, 'USD', '{now}', '{now}'),
            ('p-b', 'SKU-B', 'Touched 80d ago',  1000, 'USD', '{}', '{}'),
            ('p-c', 'SKU-C', 'Never touched',    1000, 'USD', '{}', '{}');",
        ts(400),
        ts(80),
        ts(400),
        ts(400),
    ))
    .unwrap();
    // The ledger rows migration 134 would have written.
    conn.execute_batch(&format!(
        "INSERT INTO product_activity (id, sku, event_type, created_at) VALUES
            ('backfill-edit-p-a', 'SKU-A', 'edit', '{now}'),
            ('backfill-edit-p-b', 'SKU-B', 'edit', '{}');",
        ts(80),
    ))
    .unwrap();

    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let score = |sku: &str| -> f64 {
        conn.query_row(
            "SELECT popularity_score FROM products WHERE sku = ?1",
            params![sku],
            |r| r.get(0),
        )
        .unwrap()
    };
    let (a, b, c) = (score("SKU-A"), score("SKU-B"), score("SKU-C"));
    assert!(
        a > c && c > b && a > 0.0,
        "day-one sort must rank recently-managed products first \
         (A={a}, C={c}, B={b})"
    );
}

#[test]
fn all_category_means_and_window_ranked_products_parity() {
    let conn = fresh();
    seed_category(&conn, "cat-1", "Cat One");
    seed_category(&conn, "cat-2", "Cat Two");

    let store = Store::new(&conn);
    // Fresh DB has no cached means
    let empty_means = store.all_category_means().unwrap();
    assert!(
        empty_means.is_empty(),
        "fresh store must have empty category means map"
    );

    // Seed products across cat-1, cat-2, and uncategorized
    for (sku, cat, score) in [
        ("C1-A", Some("cat-1"), 9.0),
        ("C1-B", Some("cat-1"), 7.0),
        ("C1-C", Some("cat-1"), 5.0),
        ("C2-A", Some("cat-2"), 8.0),
        ("UNC-A", None, 10.0),
    ] {
        let id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, category_id, popularity_score, price_minor, currency, created_at, updated_at) \
             VALUES (?1, ?2, ?2, ?3, ?4, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku, cat, score],
        )
        .unwrap();
    }

    // Full pass populates means cache and updates scores via hoisted prepared statement
    store.recompute_all_popularity().unwrap();
    let means = store.all_category_means().unwrap();
    assert!(means.contains_key("cat-1"));
    assert!(means.contains_key("cat-2"));
    assert!(
        means.contains_key(""),
        "uncategorized bucket must exist in means map"
    );

    // Test top_per_category = 0 returns categories with empty products
    let zero_top = store.category_popularity(0).unwrap();
    assert_eq!(zero_top.len(), 3);
    for row in &zero_top {
        assert!(
            row.top_products.is_empty(),
            "top_products must be empty when top_per_category is 0"
        );
    }

    // Test top_per_category = 2 returns at most 2 per category
    let top2 = store.category_popularity(2).unwrap();
    let cat1 = top2.iter().find(|r| r.category_id == "cat-1").unwrap();
    assert_eq!(cat1.product_count, 3);
    assert_eq!(cat1.top_products.len(), 2);
    assert_eq!(cat1.top_products[0].sku, "C1-A");
    assert_eq!(cat1.top_products[0].rank, 1);
    assert_eq!(cat1.top_products[1].sku, "C1-B");
    assert_eq!(cat1.top_products[1].rank, 2);

    let cat2 = top2.iter().find(|r| r.category_id == "cat-2").unwrap();
    assert_eq!(cat2.product_count, 1);
    assert_eq!(cat2.top_products.len(), 1);
    assert_eq!(cat2.top_products[0].sku, "C2-A");
    assert_eq!(cat2.top_products[0].percentile, 1.0);
}

/// O-H01: the batched pass must be INDISTINGUISHABLE from N single-SKU passes.
///
/// The refactor moved `complete_sale` from one `recompute_popularity` call per
/// sold line onto `recompute_popularity_batch`. That is only safe if the scores
/// it writes are byte-identical to the ones the old path produced, so this test
/// computes both ways and compares — including the three shapes that are easy to
/// get wrong in a rewrite:
///
///   * a SKU with NO sales rows (the empty-vector case, which must score against
///     the mean rather than being skipped),
///   * a DUPLICATE SKU on two lines (the cart may hold the same product twice),
///     and
///   * a mix of categorised and uncategorised products, because the means lookup
///     falls back from `get(cat)` to `get("")` and a batch that read the cache
///     once must still apply that per SKU.
#[test]
fn recompute_popularity_batch_matches_single_sku_recompute() {
    let conn = fresh();

    // SEED THE MEANS CACHE, and give products a real category. Without this the
    // test is VACUOUS: the first version passed even with the batch deliberately
    // mangled to ignore per-category means, because no means existed and BOTH
    // paths fell through to the same global fallback. A category whose means
    // differ sharply from the global ones is what makes the per-SKU lookup
    // observable, so the kill test can bite.
    conn.execute(
        "INSERT INTO categories (id, name) VALUES ('cat-1', 'Cat One')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, '2025-01-01T00:00:00.000Z')",
        params![
            "popularity.category_means",
            "{\"cat-1\":{\"sales\":50.0,\"search\":40.0,\"edits\":30.0},\"\":{\"sales\":1.0,\"search\":1.0,\"edits\":1.0}}"
        ],
    )
    .unwrap();

    // Two categorised products, one uncategorised, one never sold.
    seed_product(&conn, "SKU-A");
    seed_product(&conn, "SKU-B");
    seed_product(&conn, "SKU-C");
    seed_product(&conn, "SKU-NEVER-SOLD");
    // SKU-A and SKU-B sit in the sharply-different category; SKU-C stays NULL.
    conn.execute(
        "UPDATE products SET category_id = 'cat-1' WHERE sku IN ('SKU-A', 'SKU-B')",
        [],
    )
    .unwrap();
    for sku in ["SKU-A", "SKU-B"] {
        conn.execute(
            "INSERT INTO product_activity (id, sku, event_type) VALUES (?1, ?2, 'search')",
            params![uuid::Uuid::now_v7().to_string(), sku],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO product_activity (id, sku, event_type) VALUES (?1, 'SKU-A', 'edit')",
        params![uuid::Uuid::now_v7().to_string()],
    )
    .unwrap();

    let sold = [
        "SKU-A".to_string(),
        "SKU-B".to_string(),
        "SKU-A".to_string(), // duplicate line for the same product
        "SKU-C".to_string(),
        "SKU-NEVER-SOLD".to_string(),
    ];

    // Path 1 — the OLD shape: one call per line, duplicates included.
    let store = Store::new(&conn);
    for sku in &sold {
        store.recompute_popularity(sku).unwrap();
    }
    let per_sku: Vec<(String, f64)> = sold
        .iter()
        .map(String::as_str)
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|s| {
            let v: f64 = conn
                .query_row(
                    "SELECT popularity_score FROM products WHERE sku = ?1",
                    params![s],
                    |r| r.get(0),
                )
                .unwrap();
            (s.to_string(), v)
        })
        .collect();

    // Reset every score so path 2 starts from a clean slate rather than
    // comparing path 1 with itself.
    conn.execute("UPDATE products SET popularity_score = 0", [])
        .unwrap();

    // Path 2 — the NEW shape.
    store.recompute_popularity_batch(&sold).unwrap();
    let batched: Vec<(String, f64)> = per_sku
        .iter()
        .map(|(s, _)| {
            let v: f64 = conn
                .query_row(
                    "SELECT popularity_score FROM products WHERE sku = ?1",
                    params![s],
                    |r| r.get(0),
                )
                .unwrap();
            (s.clone(), v)
        })
        .collect();

    assert_eq!(
        per_sku, batched,
        "the batched pass must write exactly the scores the per-SKU path wrote",
    );
}

/// O-H01: an empty line set is a no-op, not an error and not a full-catalog pass.
#[test]
fn recompute_popularity_batch_with_empty_input_is_a_noop() {
    let conn = fresh();
    seed_product(&conn, "SKU-Z");
    let store = Store::new(&conn);
    store.recompute_popularity_batch(&[]).unwrap();
    let score: f64 = conn
        .query_row(
            "SELECT popularity_score FROM products WHERE sku = 'SKU-Z'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(score, 0.0, "an empty batch must not touch any row");
}

// ── Wave-2 coverage: popularity aggregation windows, empties, faults ──

fn wave2_score(conn: &rusqlite::Connection, sku: &str) -> f64 {
    conn.query_row(
        "SELECT popularity_score FROM products WHERE sku = ?1",
        params![sku],
        |r| r.get(0),
    )
    .unwrap()
}

fn wave2_activity(conn: &rusqlite::Connection, sku: &str, event_type: &str, count: i64) {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    for i in 0..count {
        conn.execute(
            "INSERT INTO product_activity (id, sku, event_type, created_at) \
             VALUES (?1, ?2, ?3, ?4)",
            params![format!("act-{sku}-{event_type}-{i}"), sku, event_type, now],
        )
        .unwrap();
    }
}

#[test]
fn trend_counts_search_and_edit_activity_and_excludes_non_top_categories() {
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_category(&conn, "cat-b", "B");
    seed_sold_in_category(&conn, "A-1", Some("cat-a"), 2);
    // cat-b has activity but no sales; its mean score ranks it below
    // cat-a once the full pass materializes scores.
    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
         created_at, updated_at) VALUES (?1, 'B-1', 'B-1', 1000, 'USD', 'cat-b', \
         '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
    wave2_activity(&conn, "A-1", "search", 2);
    wave2_activity(&conn, "A-1", "edit", 1);
    wave2_activity(&conn, "B-1", "search", 3);
    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();

    let points = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "daily", 2)
        .unwrap();
    let a = points.iter().find(|p| p.category_id == "cat-a").unwrap();
    assert_eq!(a.units_sold, 2);
    assert_eq!(a.distinct_transactions, 1);
    assert_eq!(a.searches, 2, "search activity must bucket into the trend");
    assert_eq!(a.edits, 1, "edit activity must not count as searches");
    // An activity-only category still produces a point with zero units.
    let b = points.iter().find(|p| p.category_id == "cat-b").unwrap();
    assert_eq!(b.units_sold, 0);
    assert_eq!(b.searches, 3);
    assert_eq!(b.edits, 0);

    // With room for one category, the non-top category's aggregated
    // point is dropped, not merged into the survivor.
    let top_one = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "daily", 1)
        .unwrap();
    assert_eq!(top_one.len(), 1);
    assert_eq!(top_one[0].category_id, "cat-a");
    assert_eq!(top_one[0].searches, 2);
    // top_categories is clamped to at least one, never an empty chart
    // for a caller that passes zero or a negative page size.
    for top in [0, -3] {
        let clamped = store
            .category_popularity_trend("2000-01-01", "2099-12-31", "daily", top)
            .unwrap();
        assert_eq!(clamped.len(), 1, "top_categories={top} must clamp to 1");
        assert_eq!(clamped[0].category_id, "cat-a");
    }
}

#[test]
fn trend_date_bounds_reversed_window_and_unknown_granularity() {
    let conn = fresh();
    seed_category(&conn, "cat-a", "A");
    seed_sold_in_category(&conn, "A-1", Some("cat-a"), 3);
    let store = Store::new(&conn);

    assert!(matches!(
        store.category_popularity_trend("2026/01/01", "2099-12-31", "daily", 5),
        Err(CoreError::Validation { field, .. }) if field == "start_date"
    ));
    assert!(matches!(
        store.category_popularity_trend("2000-01-01", "not-a-date", "daily", 5),
        Err(CoreError::Validation { field, .. }) if field == "end_date"
    ));
    assert!(matches!(
        store.category_forecast("2000-01-01", "2099-13-01", "daily", 5),
        Err(CoreError::Validation { field, .. }) if field == "end_date"
    ));
    // A reversed but well-formed window is empty, not an error.
    assert!(
        store
            .category_popularity_trend("2099-01-01", "2000-01-01", "daily", 5)
            .unwrap()
            .is_empty()
    );
    assert!(
        store
            .category_forecast("2099-01-01", "2000-01-01", "daily", 5)
            .unwrap()
            .is_empty()
    );
    // An unrecognized granularity falls back to daily buckets.
    let daily = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();
    let unknown = store
        .category_popularity_trend("2000-01-01", "2099-12-31", "hourly", 5)
        .unwrap();
    assert_eq!(unknown.len(), daily.len());
    assert_eq!(unknown[0].period_start, daily[0].period_start);
    assert_eq!(unknown[0].units_sold, 3);
}

#[test]
fn forecast_ties_sort_by_category_and_single_point_uses_its_average() {
    let conn = fresh();
    seed_category(&conn, "cat-b", "B");
    seed_category(&conn, "cat-a", "A");
    // Identical single-day history: equal forecasts must order by
    // category id so the chart order is deterministic.
    seed_sold_in_category(&conn, "B-1", Some("cat-b"), 5);
    seed_sold_in_category(&conn, "A-1", Some("cat-a"), 5);
    let rows = Store::new(&conn)
        .category_forecast("2000-01-01", "2099-12-31", "daily", 5)
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].forecast_units, 5);
    assert_eq!(rows[1].forecast_units, 5);
    assert_eq!(rows[0].category_id, "cat-a");
    assert_eq!(rows[1].category_id, "cat-b");
    assert!((rows[0].recent_avg_units - 5.0).abs() < 1e-9);
    assert_eq!(rows[0].trend_per_period, 0.0);
}

#[test]
fn days_ago_and_the_ninety_day_window_boundary() {
    let today = chrono::Utc::now().date_naive();
    assert_eq!(days_ago(&today.to_string()), 0);
    assert_eq!(
        days_ago(&(today + chrono::Duration::days(1)).to_string()),
        -1
    );
    assert_eq!(days_ago("not-a-date"), i64::MAX);
    assert_eq!(days_ago(""), i64::MAX);

    // Same units just inside vs just outside the 90-day window: the
    // inside sale scores, the outside sale contributes nothing.
    let conn = fresh();
    for (sku, age) in [("INSIDE", 89_i64), ("OUTSIDE", 91)] {
        seed_product(&conn, sku);
        let ts = chrono::Utc::now()
            .checked_sub_signed(chrono::Duration::days(age))
            .unwrap()
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, \
             created_at, updated_at) VALUES (?1, 10000, 'USD', 1, 'completed', ?2, ?2)",
            params![format!("sale-{sku}"), ts],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, \
             currency, line_position) VALUES (?1, ?2, ?3, 10, 1000, 10000, 'USD', 1)",
            params![format!("sl-{sku}"), format!("sale-{sku}"), sku],
        )
        .unwrap();
    }
    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let (inside, outside) = (wave2_score(&conn, "INSIDE"), wave2_score(&conn, "OUTSIDE"));
    assert!(
        inside > outside,
        "a sale inside the window must outscore the same sale outside it \
         (inside={inside}, outside={outside})"
    );
    // Single-SKU recompute agrees with the full pass at the boundary.
    store.recompute_popularity("OUTSIDE").unwrap();
    assert!((wave2_score(&conn, "OUTSIDE") - outside).abs() < 1e-9);
}

#[test]
fn means_cache_malformed_shapes_and_global_fallback() {
    let conn = fresh();
    let store = Store::new(&conn);
    let set_cache = |value: &str| {
        conn.execute(
            "INSERT INTO settings (key, value, updated_at) \
             VALUES ('popularity.category_means', ?1, '2025-01-01T00:00:00.000Z') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![value],
        )
        .unwrap();
    };
    // Absent, unparseable, and non-object caches all degrade to empty —
    // the cache is rebuilt by the next full pass, never a hard failure.
    assert!(store.all_category_means().unwrap().is_empty());
    assert_eq!(store.category_means("cat-a").unwrap(), None);
    set_cache("not json");
    assert!(store.all_category_means().unwrap().is_empty());
    set_cache("[1, 2]");
    assert!(store.all_category_means().unwrap().is_empty());
    assert_eq!(store.category_means("cat-a").unwrap(), None);
    // Missing fields inside an entry default to zero, and a category
    // with no entry of its own falls back to the global "" entry.
    set_cache("{\"\": {\"sales\": 2.0}}");
    assert_eq!(
        store.category_means("cat-unknown").unwrap(),
        Some((2.0, 0.0, 0.0))
    );
    // A cache with entries but no global entry gives an unknown
    // category no means (the caller then uses the legacy keys).
    set_cache("{\"cat-a\": {\"sales\": 3.0, \"search\": 4.0, \"edits\": 5.0}}");
    assert_eq!(
        store.category_means("cat-a").unwrap(),
        Some((3.0, 4.0, 5.0))
    );
    assert_eq!(store.category_means("cat-b").unwrap(), None);
    // Unparseable legacy means read as zero, not as an error.
    conn.execute(
        "INSERT INTO settings (key, value, updated_at) \
         VALUES ('popularity.mean.sales', 'junk', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    assert_eq!(store.read_mean("popularity.mean.sales").unwrap(), 0.0);
    assert_eq!(store.read_mean("popularity.mean.absent").unwrap(), 0.0);
}

#[test]
fn empty_catalog_full_pass_writes_zero_means() {
    let conn = fresh();
    let store = Store::new(&conn);
    store.recompute_all_popularity().unwrap();
    let means = store.all_category_means().unwrap();
    assert_eq!(means.len(), 1, "only the global entry exists");
    assert_eq!(means.get(""), Some(&(0.0, 0.0, 0.0)));
    for key in [
        "popularity.mean.sales",
        "popularity.mean.search",
        "popularity.mean.edits",
    ] {
        let value: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(value.parse::<f64>().unwrap(), 0.0, "{key} must cache zero");
    }
    assert!(store.category_popularity(3).unwrap().is_empty());
    assert!(
        store
            .category_popularity_trend("2000-01-01", "2099-12-31", "daily", 5)
            .unwrap()
            .is_empty()
    );
    // Unknown SKUs recompute to a no-op and create no product row.
    store.recompute_popularity("SKU-GHOST").unwrap();
    store
        .recompute_popularity_batch(&["SKU-GHOST".to_string()])
        .unwrap();
    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap();
    assert_eq!(products, 0);
}

#[test]
fn full_pass_search_signal_outranks_edit_signal() {
    let conn = fresh();
    for sku in ["SEARCHED", "EDITED", "QUIET"] {
        seed_product(&conn, sku);
    }
    wave2_activity(&conn, "SEARCHED", "search", 3);
    wave2_activity(&conn, "EDITED", "edit", 3);
    Store::new(&conn).recompute_all_popularity().unwrap();
    let (searched, edited, quiet) = (
        wave2_score(&conn, "SEARCHED"),
        wave2_score(&conn, "EDITED"),
        wave2_score(&conn, "QUIET"),
    );
    // Search weight (0.3) beats edit weight (0.1) at equal evidence, and
    // the quiet product sits at the smoothed catalog mean between them.
    assert!(
        searched > edited && edited > quiet && quiet > 0.0,
        "searched={searched}, edited={edited}, quiet={quiet}"
    );
    // Exact blend: each signal mean is 3 events / 3 products = 1, the
    // active component smooths to 1 + (3-1)*3/8 = 1.75, the inactive
    // one stays at its mean of 1.
    assert!((searched - (0.3 * 1.75 + 0.1)).abs() < 1e-9, "{searched}");
    assert!((edited - (0.3 + 0.1 * 1.75)).abs() < 1e-9, "{edited}");
    assert!((quiet - 0.4).abs() < 1e-9, "{quiet}");
}

#[test]
fn category_popularity_zero_scores_negative_top_and_tie_order() {
    let conn = fresh();
    seed_category(&conn, "cat-b", "B");
    seed_category(&conn, "cat-a", "A");
    for (sku, cat) in [("B-1", "cat-b"), ("A-1", "cat-a")] {
        let id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
             popularity_score, created_at, updated_at) VALUES (?1, ?2, ?2, 1000, \
             'USD', ?3, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            params![id, sku, cat],
        )
        .unwrap();
    }
    let store = Store::new(&conn);
    // A negative page size behaves like zero: standings without tops.
    // All-zero scores give a zero catalog ratio (no division by zero)
    // and mean ties order by category id.
    let rows = store.category_popularity(-1).unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].category_id, "cat-a");
    assert_eq!(rows[1].category_id, "cat-b");
    for row in &rows {
        assert_eq!(row.mean_score, 0.0);
        assert_eq!(row.catalog_ratio, 0.0);
        assert!(row.top_products.is_empty());
    }
}

#[test]
fn popularity_write_faults_roll_back_and_leave_scores_unchanged() {
    // Batch write fault: neither score moves.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        seed_product(&conn, "SKU-B");
        conn.execute(
            "UPDATE products SET popularity_score = CASE sku WHEN 'SKU-A' THEN 7 ELSE 8 END",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TRIGGER boom_score BEFORE UPDATE ON products \
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
        let store = Store::new(&conn);
        assert!(matches!(
            store.recompute_popularity_batch(&["SKU-A".to_string(), "SKU-B".to_string()]),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_score(&conn, "SKU-A"), 7.0);
        assert_eq!(wave2_score(&conn, "SKU-B"), 8.0);
        // Single-SKU write fault likewise leaves the stored score alone.
        assert!(matches!(
            store.recompute_popularity("SKU-A"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_score(&conn, "SKU-A"), 7.0);
        conn.execute_batch("DROP TRIGGER boom_score;").unwrap();
        store.recompute_popularity("SKU-A").unwrap();
        assert_ne!(wave2_score(&conn, "SKU-A"), 7.0);
    }
    // Recording a search against a broken ledger is a Db error and the
    // score is untouched.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        conn.execute(
            "UPDATE products SET popularity_score = 7 WHERE sku = 'SKU-A'",
            [],
        )
        .unwrap();
        conn.execute_batch("ALTER TABLE product_activity RENAME TO product_activity_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).record_product_search("SKU-A"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_score(&conn, "SKU-A"), 7.0);
    }
}

#[test]
fn popularity_read_faults_surface_as_db_errors() {
    // Sales ledger gone: single-SKU recompute fails, score unchanged.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        conn.execute(
            "UPDATE products SET popularity_score = 7 WHERE sku = 'SKU-A'",
            [],
        )
        .unwrap();
        conn.execute_batch("ALTER TABLE sale_lines RENAME TO sale_lines_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).recompute_popularity("SKU-A"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_score(&conn, "SKU-A"), 7.0);
        assert!(matches!(
            Store::new(&conn).recompute_all_popularity(),
            Err(CoreError::Db(_))
        ));
    }
    // Activity ledger gone: the full pass fails rather than scoring
    // every product as if it had no searches or edits.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        conn.execute_batch("ALTER TABLE product_activity RENAME TO product_activity_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).recompute_all_popularity(),
            Err(CoreError::Db(_))
        ));
        assert!(matches!(
            Store::new(&conn).recompute_popularity("SKU-A"),
            Err(CoreError::Db(_))
        ));
    }
    // Settings gone: the full pass cannot cache means, so it fails and
    // does not rewrite scores against means it could not persist.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        conn.execute(
            "UPDATE products SET popularity_score = 7 WHERE sku = 'SKU-A'",
            [],
        )
        .unwrap();
        conn.execute_batch("ALTER TABLE settings RENAME TO settings_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).recompute_all_popularity(),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_score(&conn, "SKU-A"), 7.0);
    }
    // Categories gone: standings fail as Db, not as an empty catalog.
    {
        let conn = fresh();
        seed_product(&conn, "SKU-A");
        conn.execute_batch("ALTER TABLE categories RENAME TO categories_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).category_popularity(3),
            Err(CoreError::Db(_))
        ));
    }
    // Products gone: the trend's top-category probe fails as Db.
    {
        let conn = fresh();
        conn.execute_batch("ALTER TABLE products RENAME TO products_moved;")
            .unwrap();
        assert!(matches!(
            Store::new(&conn).category_popularity_trend("2000-01-01", "2099-12-31", "daily", 5),
            Err(CoreError::Db(_))
        ));
    }
}

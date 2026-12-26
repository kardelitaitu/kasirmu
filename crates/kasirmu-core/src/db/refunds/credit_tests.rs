//! Refusal-path tests for the refund stock-credit helpers in `credit.rs`.
//!
//! `create_refund`'s own quantity/money guards mask most of these branches,
//! so they are exercised at the helper seam (the same shape the gift-card
//! in-transaction engine tests use): a malformed `deduction_locations`
//! record must refuse with a typed `Validation` and credit NO stock, never
//! fall back to caller-supplied identity or quantities. Every error case
//! rolls the transaction back exactly as `create_refund` would and asserts
//! the stock table is unchanged.

use super::*;
use crate::db::Store;
use crate::migrations;
use crate::{Money, Refund, RefundLine};
use rusqlite::Connection;

const DEFAULT_LOC: &str = "01926b3a-0000-7000-8000-000000000001";

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn usd(minor_units: i64) -> Money {
    Money {
        minor_units,
        currency: "USD".parse().unwrap(),
    }
}

fn refund_qty(qty: i64) -> Refund {
    Refund::new(
        "sale-1",
        usd(0),
        "credit test",
        "",
        "user-1",
        vec![RefundLine::new("sl-1", "COFFEE", qty, usd(350), usd(0))],
    )
}

fn seed_product(conn: &Connection, sku: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES (?1, ?2, ?2, 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![format!("p-{sku}"), sku],
    )
    .unwrap();
}

fn stock_at(conn: &Connection, sku: &str, location_id: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(qty, 0) FROM stock_summary
         WHERE item_id = (SELECT id FROM products WHERE sku = ?1)
         AND location_id = ?2",
        rusqlite::params![sku, location_id],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Run the deduction-locations credit the way `create_refund` does:
/// commit on success, roll the whole transaction back on refusal.
fn run_credit(conn: &Connection, refund: &Refund, json: &str) -> Result<(), CoreError> {
    let tx = conn.unchecked_transaction().unwrap();
    match Store::new(conn).credit_refund_from_deduction_locations(&tx, refund, json) {
        Ok(()) => {
            tx.commit().unwrap();
            Ok(())
        }
        Err(err) => {
            tx.rollback().unwrap();
            Err(err)
        }
    }
}

fn run_default(conn: &Connection, refund: &Refund) -> Result<(), CoreError> {
    let tx = conn.unchecked_transaction().unwrap();
    match Store::new(conn).credit_refund_to_default_location(&tx, refund) {
        Ok(()) => {
            tx.commit().unwrap();
            Ok(())
        }
        Err(err) => {
            tx.rollback().unwrap();
            Err(err)
        }
    }
}

fn assert_validation(err: CoreError, expected_field: &str) {
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, expected_field, "wrong field ({message})");
        }
        other => panic!("expected Validation[{expected_field}], got {other:?}"),
    }
}

/// A deduction record for `sl-1` / COFFEE with the given deductions JSON.
fn dl(deductions: &str) -> String {
    format!(r#"{{"lines":[{{"sale_line_id":"sl-1","sku":"COFFEE","deductions":{deductions}}}]}}"#)
}

/// Same, carrying recipe ingredients.
fn dl_with_ingredients(deductions: &str, ingredients: &str) -> String {
    format!(
        r#"{{"lines":[{{"sale_line_id":"sl-1","sku":"COFFEE","tracks_inventory":false,"deductions":{deductions},"ingredients":{ingredients}}}]}}"#
    )
}

fn seed_sale_and_line(conn: &Connection, sold_qty: i64, sku: &str) {
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sale-1', 700, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-1', '{sku}', {sold_qty}, 350, 700, 'USD', 1);"
    ))
    .unwrap();
}

/// Units a prior refund already credited against `sl-1` of `sale-1`.
fn seed_prior_refunded(conn: &Connection, qty: i64) {
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sale-1', 700, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('prior-1', 'sale-1', 0, 'USD', '', '', 'user-1', '2025-01-01T00:00:00.000Z');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('prior-rl-1', 'prior-1', 'sl-1', 'COFFEE', {qty}, 350, 0, 'USD', '2025-01-01T00:00:00.000Z');"
    ))
    .unwrap();
}

#[test]
fn credit_refuses_when_lines_is_not_an_array() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let err = run_credit(&conn, &refund_qty(1), r#"{"lines":{"sl-1":{}}}"#).unwrap_err();
    assert_validation(err, "deduction_locations.lines");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_when_deductions_is_not_an_array() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let err = run_credit(&conn, &refund_qty(1), &dl(r#"{"qty":2}"#)).unwrap_err();
    assert_validation(err, "deduction_locations.deductions");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_a_negative_deduction_qty() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let json = dl(&format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":-1}}]"#));
    let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
    assert_validation(err, "deduction_locations.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_when_deducted_qty_sum_overflows() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let json = dl(&format!(
        r#"[{{"location_id":"{DEFAULT_LOC}","qty":{}}},{{"location_id":"{DEFAULT_LOC}","qty":1}}]"#,
        i64::MAX
    ));
    let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
    assert_validation(err, "deduction_locations.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_of_a_non_positive_qty_credits_nothing() {
    for qty in [0, -3] {
        let conn = fresh();
        seed_product(&conn, "COFFEE");
        let json = dl(&format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#));
        run_credit(&conn, &refund_qty(qty), &json).unwrap();
        assert_eq!(
            stock_at(&conn, "COFFEE", DEFAULT_LOC),
            0,
            "qty {qty} must not credit stock"
        );
    }
}

#[test]
fn credit_refuses_qty_beyond_what_was_deducted() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let json = dl(&format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":1}}]"#));
    let err = run_credit(&conn, &refund_qty(2), &json).unwrap_err();
    assert_validation(err, "refund_line.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_when_cumulative_credit_overflows() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_prior_refunded(&conn, i64::MAX);
    let json = dl(&format!(
        r#"[{{"location_id":"{DEFAULT_LOC}","qty":{}}}]"#,
        i64::MAX
    ));
    let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
    assert_validation(err, "refund_line.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_an_ingredient_without_a_sku() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let json = dl_with_ingredients(
        &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#),
        &format!(
            r#"[{{"qty_per_unit":1,"deductions":[{{"location_id":"{DEFAULT_LOC}","qty":2}}]}}]"#
        ),
    );
    let err = run_credit(&conn, &refund_qty(2), &json).unwrap_err();
    assert_validation(err, "deduction_locations.ingredients.sku");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_a_non_positive_ingredient_qty_per_unit() {
    for qpu in [0, -2] {
        let conn = fresh();
        seed_product(&conn, "COFFEE");
        seed_product(&conn, "ING");
        let json = dl_with_ingredients(
            &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#),
            &format!(
                r#"[{{"sku":"ING","qty_per_unit":{qpu},"deductions":[{{"location_id":"{DEFAULT_LOC}","qty":2}}]}}]"#
            ),
        );
        let err = run_credit(&conn, &refund_qty(2), &json).unwrap_err();
        assert_validation(err, "deduction_locations.ingredients.qty_per_unit");
        assert_eq!(stock_at(&conn, "ING", DEFAULT_LOC), 0);
    }
}

#[test]
fn credit_refuses_when_ingredient_credit_qty_overflows() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_product(&conn, "ING");
    let json = dl_with_ingredients(
        &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":{}}}]"#, i64::MAX),
        &format!(
            r#"[{{"sku":"ING","qty_per_unit":2,"deductions":[{{"location_id":"{DEFAULT_LOC}","qty":1}}]}}]"#
        ),
    );
    let err = run_credit(&conn, &refund_qty(i64::MAX / 2 + 1), &json).unwrap_err();
    assert_validation(err, "qty");
    assert_eq!(stock_at(&conn, "ING", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_when_ingredient_skip_offset_overflows() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_product(&conn, "ING");
    seed_prior_refunded(&conn, i64::MAX / 2 + 1);
    let json = dl_with_ingredients(
        &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":{}}}]"#, i64::MAX),
        &format!(
            r#"[{{"sku":"ING","qty_per_unit":2,"deductions":[{{"location_id":"{DEFAULT_LOC}","qty":1}}]}}]"#
        ),
    );
    let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
    assert_validation(err, "qty");
    assert_eq!(stock_at(&conn, "ING", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_malformed_ingredient_deductions_on_a_full_refund() {
    // (ingredient deductions, expected field): missing location, missing
    // qty, and negative qty must each refuse before any stock moves.
    let cases: [(String, &str); 3] = [
        (r#"[{"qty":2}]"#.into(), "location_id"),
        (format!(r#"[{{"location_id":"{DEFAULT_LOC}"}}]"#), "qty"),
        (
            format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":-1}}]"#),
            "qty",
        ),
    ];
    for (ing_deductions, field) in cases {
        let conn = fresh();
        seed_product(&conn, "COFFEE");
        seed_product(&conn, "ING");
        let json = dl_with_ingredients(
            &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#),
            &format!(r#"[{{"sku":"ING","qty_per_unit":1,"deductions":{ing_deductions}}}]"#),
        );
        let err = run_credit(&conn, &refund_qty(2), &json).unwrap_err();
        assert_validation(err, field);
        assert_eq!(stock_at(&conn, "ING", DEFAULT_LOC), 0);
    }
}

#[test]
fn credit_refuses_malformed_ingredient_deductions_on_a_partial_refund() {
    let cases: [(String, &str); 3] = [
        (r#"[{"qty":2}]"#.into(), "location_id"),
        (format!(r#"[{{"location_id":"{DEFAULT_LOC}"}}]"#), "qty"),
        (
            format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":-1}}]"#),
            "qty",
        ),
    ];
    for (ing_deductions, field) in cases {
        let conn = fresh();
        seed_product(&conn, "COFFEE");
        seed_product(&conn, "ING");
        // Deduction total 2, refund 1: the reverse partial walk.
        let json = dl_with_ingredients(
            &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#),
            &format!(r#"[{{"sku":"ING","qty_per_unit":1,"deductions":{ing_deductions}}}]"#),
        );
        let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
        assert_validation(err, field);
        assert_eq!(stock_at(&conn, "ING", DEFAULT_LOC), 0);
    }
}

#[test]
fn credit_refuses_a_full_refund_deduction_without_a_location() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    let err = run_credit(&conn, &refund_qty(2), &dl(r#"[{"qty":2}]"#)).unwrap_err();
    assert_validation(err, "location_id");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_refuses_a_partial_refund_deduction_without_a_location() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    // Reverse walk meets the location-less (most recent) entry first.
    let json = dl(&format!(
        r#"[{{"location_id":"{DEFAULT_LOC}","qty":1}},{{"qty":2}}]"#
    ));
    let err = run_credit(&conn, &refund_qty(1), &json).unwrap_err();
    assert_validation(err, "location_id");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn credit_of_an_unknown_ingredient_rolls_back() {
    for qty in [2, 1] {
        // 2 = full walk, 1 = partial reverse walk; both must surface the
        // unknown product and credit nothing.
        let conn = fresh();
        seed_product(&conn, "COFFEE");
        let json = dl_with_ingredients(
            &format!(r#"[{{"location_id":"{DEFAULT_LOC}","qty":2}}]"#),
            &format!(
                r#"[{{"sku":"GHOST","qty_per_unit":1,"deductions":[{{"location_id":"{DEFAULT_LOC}","qty":2}}]}}]"#
            ),
        );
        let err = run_credit(&conn, &refund_qty(qty), &json).unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::NotFound {
                    entity: "product",
                    ..
                }
            ),
            "qty {qty}: expected NotFound product, got {err:?}"
        );
        assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
    }
}

#[test]
fn credit_of_an_unknown_dish_sku_rolls_back() {
    for qty in [2, 1] {
        let conn = fresh();
        let json = format!(
            r#"{{"lines":[{{"sale_line_id":"sl-1","sku":"GHOST","deductions":[{{"location_id":"{DEFAULT_LOC}","qty":2}}]}}]}}"#
        );
        let err = run_credit(&conn, &refund_qty(qty), &json).unwrap_err();
        assert!(
            matches!(
                err,
                CoreError::NotFound {
                    entity: "product",
                    ..
                }
            ),
            "qty {qty}: expected NotFound product, got {err:?}"
        );
    }
}

#[test]
fn default_location_credit_of_a_non_positive_qty_credits_nothing() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_sale_and_line(&conn, 2, "COFFEE");
    run_default(&conn, &refund_qty(0)).unwrap();
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn default_location_credit_refuses_beyond_the_sold_qty_cumulatively() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    // Prior refund already returned both sold units; one more must refuse
    // even though this legacy path has no deduction record to bound it.
    seed_prior_refunded(&conn, 2);
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-1', 'COFFEE', 2, 350, 700, 'USD', 1)",
        [],
    )
    .unwrap();
    let err = run_default(&conn, &refund_qty(1)).unwrap_err();
    assert_validation(err, "refund_line.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn default_location_credit_refuses_when_cumulative_credit_overflows() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_prior_refunded(&conn, i64::MAX);
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-1', 'COFFEE', ?1, 350, 700, 'USD', 1)",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    let err = run_default(&conn, &refund_qty(1)).unwrap_err();
    assert_validation(err, "refund_line.qty");
    assert_eq!(stock_at(&conn, "COFFEE", DEFAULT_LOC), 0);
}

#[test]
fn default_location_credit_of_an_unknown_recorded_sku_rolls_back() {
    let conn = fresh();
    seed_sale_and_line(&conn, 2, "GHOST");
    let err = run_default(&conn, &refund_qty(1)).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "product",
                ..
            }
        ),
        "expected NotFound product, got {err:?}"
    );
}

#[test]
fn default_location_audit_failure_rolls_the_credit_back() {
    let conn = fresh();
    seed_product(&conn, "COFFEE");
    seed_sale_and_line(&conn, 2, "COFFEE");
    // The legacy-fallback warning must join the audit chain; if that write
    // fails the stock credit must not survive on its own.
    conn.execute_batch(
        "CREATE TRIGGER fail_legacy_audit BEFORE INSERT ON audit_log
         WHEN NEW.action = 'sale.refund.legacy'
         BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
    )
    .unwrap();
    let err = run_default(&conn, &refund_qty(1)).unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected a Db error, got {err:?}"
    );
    assert_eq!(
        stock_at(&conn, "COFFEE", DEFAULT_LOC),
        0,
        "the credit must roll back with the failed audit write"
    );
}

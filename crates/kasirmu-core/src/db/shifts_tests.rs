// P2-5: `float_cmp` assertions on exact values the code produces by
// construction — a fully-attributed percentile is exactly 1.0, a zero trend
// is exactly 0.0, a 100% margin is exactly 100.0, and a parsed coordinate is
// the literal it was written as. These are equality assertions, not
// approximate comparisons: an epsilon would make each one WEAKER by accepting
// values it should reject.
#![allow(clippy::float_cmp)]

use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_user(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-staff', 'staff', 'Staff', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
            ('user-1', 'alice', 'hash', 'Alice', 'role-staff', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();
}

fn seed_inactive_user(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-inact', 'inactive_role', 'Inactive', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-inactive', 'inactive', 'hash', 'Inactive', 'role-inact', 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();
}

#[test]
fn open_shift_with_inactive_user_rejected() {
    let conn = fresh();
    seed_inactive_user(&conn);
    let s = store(&conn);
    let err = s.open_shift("user-inactive", None, 100).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
        "expected Validation error for inactive user, got: {err}"
    );
}

/// A read of the local `users` table that FAILS is not the same fact as an
/// empty `users` table. The empty table means "store-scoped DB, authorization
/// was upstream" (ADR #4/#35) and the local `is_active` guard is skipped; a
/// failed read means the guard could not be evaluated at all and the open must
/// be refused, not silently allowed. The pre-fix code collapsed both into
/// `false` via `.unwrap_or(false)`.
#[test]
fn open_shift_propagates_a_users_table_read_failure() {
    let conn = fresh();
    // Rename rather than DROP: a rename leaves the schema consistent for every
    // other table and still makes `SELECT ... FROM users` fail with
    // "no such table: users", which is the error path under test.
    conn.execute_batch("ALTER TABLE users RENAME TO users_away;")
        .unwrap();
    let s = store(&conn);
    let result = s.open_shift("user-ghost", None, 100);
    assert!(
        matches!(result, Err(CoreError::Db(_))),
        "a failed users read must fail the open, got: {result:?}"
    );
    let open_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM shifts WHERE user_id = 'user-ghost' AND status = 'open'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(open_rows, 0, "the refused open must leave no shift row");
}

#[test]
fn open_shift_duplicate_rejected() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    s.open_shift("user-1", None, 100).unwrap();
    let err = s.open_shift("user-1", None, 200).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
        "expected Validation error for duplicate shift, got: {err}"
    );
}

// ── COR-27: the partial unique index behind the invariant ────────────

/// COR-27's second half. The `open_shift` guard (COUNT-then-INSERT in one
/// `BEGIN IMMEDIATE`) serialises the FUNCTION's writers, but it cannot constrain
/// a writer that bypasses it. `20261011_open_shift_uniqueness.sql` backs it with
/// a partial unique index — `idx_shifts_open_per_user ON shifts(user_id) WHERE
/// status = 'open'` (`:92-94`) — which is what makes the invariant structural.
///
/// The stamp in `shifts.rs` asserted the opposite in as many words: *"still NO
/// partial unique index behind it (verified crates/kasirmu-core/migrations/20260813_init.sql:1259-1263 — only plain
/// indexes)"*. The check was real but its SCOPE was wrong: `init.sql` only holds
/// the baseline schema, while this index is added by a later migration file. The
/// conclusion was drawn from an incomplete referent set, which is the same error
/// the ledger has recorded for absence claims five times. This test measures the
/// fact against a migrated database instead of reading one file.
#[test]
fn a_partial_unique_index_guards_open_shifts() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    // The index exists, and it is partial on status = 'open'.
    let ddl: String = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_shifts_open_per_user'",
            [],
            |r| r.get(0),
        )
        .expect("the partial unique index must exist after migrations");
    assert!(ddl.contains("UNIQUE"), "it must be UNIQUE: {ddl}");
    assert!(ddl.contains("status = 'open'"), "and partial: {ddl}");

    // The real property: a DIRECT write that skips `open_shift` is refused.
    s.open_shift("user-1", None, 100).unwrap();
    let direct = conn.execute(
        "INSERT INTO shifts (id, user_id, opening_balance_minor, status, opened_at, created_at, updated_at)
         VALUES ('shift-bypass', 'user-1', 500, 'open', '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    );
    assert!(
        direct.is_err(),
        "a second OPEN shift for the same user must be refused by the index, \
         not merely by the function's guard"
    );

    // And the index is PARTIAL: a closed shift for the same user still inserts,
    // so a user accumulates as many closed shifts as they like.
    let closed = conn.execute(
        "INSERT INTO shifts (id, user_id, opening_balance_minor, status, opened_at, closed_at, created_at, updated_at)
         VALUES ('shift-old', 'user-1', 400, 'closed', '2024-12-31T00:00:00.000Z',
                 '2024-12-31T08:00:00.000Z', '2024-12-31T00:00:00.000Z', '2024-12-31T08:00:00.000Z')",
        [],
    );
    assert!(
        closed.is_ok(),
        "the index is partial — CLOSED shifts are outside it: {:?}",
        closed.err()
    );
}

#[test]
fn open_shift_succeeds_after_previous_closed() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift(&shift.id, 150, None).unwrap();

    // Should be allowed to open a new shift after the previous one is closed.
    let shift2 = s.open_shift("user-1", None, 200).unwrap();
    assert_eq!(shift2.opening_balance_minor, 200);
    assert!(shift2.is_open());
}

#[test]
fn open_shift_creates_open_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 500).unwrap();
    assert_eq!(shift.user_id, "user-1");
    assert_eq!(shift.opening_balance_minor, 500);
    assert!(shift.is_open());
    assert!(shift.terminal_id.is_none());
    assert!(!shift.id.is_empty());
    assert!(shift.opened_at.contains('T'));
}

#[test]
fn open_shift_with_terminal() {
    let conn = fresh();
    seed_user(&conn);
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, created_at, updated_at) VALUES
         ('term-1', 'Front Register', 'dev-001', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')"
    ).unwrap();
    let s = store(&conn);

    let shift = s.open_shift("user-1", Some("term-1"), 500).unwrap();
    assert_eq!(shift.terminal_id.as_deref(), Some("term-1"));
}

#[test]
fn open_shift_empty_user_rejected() {
    let conn = fresh();
    let err = store(&conn).open_shift("", None, 0).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "user_id"));
}

#[test]
fn open_shift_negative_balance_rejected() {
    let conn = fresh();
    seed_user(&conn);
    let err = store(&conn).open_shift("user-1", None, -1).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "opening_balance_minor"));
}

#[test]
fn close_shift_sets_closed_fields() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    let closed = s.close_shift(&shift.id, 500, Some("All good")).unwrap();

    assert!(closed.is_closed());
    assert!(closed.closed_at.is_some());
    assert_eq!(closed.closing_balance_minor, Some(500));
    assert_eq!(closed.notes, "All good");
}

#[test]
fn close_shift_calculates_cash_difference() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    // Open with 100, close with 150, no sales → expected = 100, diff = 50.
    let shift = s.open_shift("user-1", None, 100).unwrap();
    let closed = s.close_shift(&shift.id, 150, None).unwrap();

    assert_eq!(closed.expected_cash_minor, Some(100)); // opening + 0 cash sales
    assert_eq!(closed.cash_difference_minor, Some(50)); // 150 - 100
}

/// RED: expected_cash must subtract cash refunds. A $10 cash refund during
/// the shift takes $10 out of the drawer, so the expected cash should be
/// opening + cash_sales − cash_refunds − payouts. Without this the
/// expected_cash is overstated and the cash_difference hides a real shortage.
#[test]
fn close_shift_includes_cash_refunds_in_expected_cash() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let usd: crate::Currency = "USD".parse().unwrap();
    let money = |minor: i64| crate::Money {
        minor_units: minor,
        currency: usd,
    };

    // Open with $100 (10000 minor), then a $10 (1000 minor) cash refund
    // occurs.
    let shift = s.open_shift("user-1", None, 10000).unwrap();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, product_type)
         VALUES ('p-sku', 'SKU', 'Sku', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            created_at, updated_at, user_id, version)
         VALUES ('refund-sale-1', 1000, 'USD', 1, 'completed', 'cash',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'user-1', 1);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'refund-sale-1', 'SKU', 1, 1000, 1000, 'USD', 1);"
    )
    .unwrap();
    s.create_refund(&crate::Refund::new(
        "refund-sale-1",
        money(1000),
        "refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            "sl-1",
            "SKU",
            1,
            money(1000),
            money(1000),
        )],
    ))
    .unwrap();

    // Close with $90 (9000). Drawer: 10000 opening − 1000 refund = 9000.
    // Expected cash = 10000 − 1000 = 9000, diff = 9000 − 9000 = 0.
    let closed = s.close_shift(&shift.id, 9000, None).unwrap();
    assert_eq!(
        closed.expected_cash_minor,
        Some(9000),
        "expected_cash must include cash refunds (10000 opening − 1000 refund = 9000)"
    );
    assert_eq!(
        closed.cash_difference_minor,
        Some(0),
        "drawer equals expected (9000 − 9000 = 0)"
    );
}

#[test]
fn close_shift_already_closed_rejected() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift(&shift.id, 200, None).unwrap();

    let err = s.close_shift(&shift.id, 300, None).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn close_shift_not_found() {
    let conn = fresh();
    let err = store(&conn)
        .close_shift("nonexistent", 100, None)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "shift"));
}

#[test]
fn get_active_shift_returns_none_when_no_open_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let active = s.get_active_shift("user-1").unwrap();
    assert!(active.is_none());
}

#[test]
fn get_active_shift_returns_open_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    let active = s.get_active_shift("user-1").unwrap().unwrap();
    assert_eq!(active.id, shift.id);
    assert!(active.is_open());
}

#[test]
fn get_active_shift_returns_none_after_close() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift(&shift.id, 200, None).unwrap();

    let active = s.get_active_shift("user-1").unwrap();
    assert!(active.is_none(), "no open shift after close");
}

#[test]
fn list_shifts_ordered_by_opened_at_desc() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let s1 = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift(&s1.id, 150, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    let s2 = s.open_shift("user-1", None, 200).unwrap();

    let shifts = s.list_shifts().unwrap();
    assert_eq!(shifts.len(), 2);
    assert_eq!(shifts[0].id, s2.id, "most recent first");
    assert_eq!(shifts[1].id, s1.id);
}

#[test]
fn list_shifts_empty_db() {
    let conn = fresh();
    let shifts = store(&conn).list_shifts().unwrap();
    assert!(shifts.is_empty());
}

#[test]
fn get_shift_found() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 500).unwrap();
    let loaded = s.get_shift(&shift.id).unwrap().unwrap();
    assert_eq!(loaded.id, shift.id);
    assert_eq!(loaded.opening_balance_minor, 500);
}

#[test]
fn get_shift_not_found() {
    let conn = fresh();
    let shift = store(&conn).get_shift("nonexistent").unwrap();
    assert!(shift.is_none());
}

// ── Shift report tests ───────────────────────────────────────

#[test]
fn get_shift_report_not_found() {
    let conn = fresh();
    let err = store(&conn).get_shift_report("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "shift"));
}

#[test]
fn get_shift_report_with_payouts() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Add a cash payout.
    s.create_cash_payout(&shift.id, 300, "safe drop").unwrap();

    // Insert a cash sale.
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-p1', 'user-1', 'completed', 500, 'cash', 'USD', 1, '{now}', '{now}');"
    )).unwrap();

    // Close the shift.
    let closed = s.close_shift(&shift.id, 500, None).unwrap();

    // Expected cash = opening(200) + cash_sales(500) - payouts(300) = 400
    assert_eq!(closed.expected_cash_minor, Some(400));
    assert_eq!(closed.total_payouts_minor, 300);
    assert_eq!(closed.cash_difference_minor, Some(100)); // 500 - 400

    let report = s.get_shift_report(&shift.id).unwrap();
    assert_eq!(report.cash_payouts.len(), 1);
    assert_eq!(report.cash_payouts[0].amount_minor, 300);
}

#[test]
fn get_shift_report_with_sales() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Insert sales with different payment methods.
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-c1', 'user-1', 'completed', 500, 'cash', 'USD', 1, '{now}', '{now}'),
         ('sale-c2', 'user-1', 'completed', 300, 'card', 'USD', 1, '{now}', '{now}'),
         ('sale-c3', 'user-1', 'completed', 200, 'ewallet', 'USD', 1, '{now}', '{now}'),
         ('sale-v1', 'user-1', 'voided', 100, 'cash', 'USD', 1, '{now}', '{now}');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
         ('pmt-1', 'sale-c1', 'cash', 500, 'USD', '{now}'),
         ('pmt-2', 'sale-c2', 'card', 300, 'USD', '{now}'),
         ('pmt-3', 'sale-c3', 'ewallet', 200, 'USD', '{now}');"
    )).unwrap();

    // Close the shift so totals are stored.
    s.close_shift(&shift.id, 800, None).unwrap();

    let report = s.get_shift_report(&shift.id).unwrap();

    // Verify the shift identity is included.
    assert_eq!(report.shift.id, shift.id);
    assert_eq!(report.shift.total_sales_minor, 1000);

    // Payment breakdown from payments table.
    assert_eq!(report.payment_breakdown.len(), 3);
    assert_eq!(report.payment_breakdown[0].method, "cash");
    assert_eq!(report.payment_breakdown[0].count, 1);
    assert_eq!(report.payment_breakdown[0].total_minor, 500);
    assert_eq!(report.payment_breakdown[1].method, "card");
    assert_eq!(report.payment_breakdown[2].method, "ewallet");

    // Counts.
    assert_eq!(report.sale_count, 3, "completed sales");
    assert_eq!(report.void_count, 1, "voided sales");
    assert_eq!(report.refund_count, 0, "no refunds");

    // Hourly breakdown should have the sales grouped by hour.
    assert!(
        !report.hourly_breakdown.is_empty(),
        "should have hourly data"
    );
    let total_from_hours: i64 = report.hourly_breakdown.iter().map(|h| h.total_minor).sum();
    assert_eq!(total_from_hours, 1000, "hourly totals match sales");

    // Gross profit: no sale lines were inserted, so COGS is 0 and the
    // profit equals the completed-sale revenue (1000).
    assert_eq!(report.cogs_minor, 0);
    assert_eq!(report.gross_profit_minor, 1000);
    assert_eq!(report.gross_margin_percent, 100.0);
}

#[test]
fn get_shift_report_gross_profit_from_product_costs() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Two products with known costs; a completed sale of 2× STEAK
    // (2500 − 800) and a voided sale that must NOT contribute COGS.
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, cost_minor, created_at, updated_at) VALUES
         ('p-1', 'STEAK', 'Steak', 2500, 'USD', 800, '{now}', '{now}'),
         ('p-2', 'SODA',  'Soda',  300,  'USD', 100, '{now}', '{now}');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-g1', 'user-1', 'completed', 5000, 'cash', 'USD', 1, '{now}', '{now}'),
         ('sale-g2', 'user-1', 'completed', 900,  'card', 'USD', 1, '{now}', '{now}'),
         ('sale-g3', 'user-1', 'voided',    500,  'cash', 'USD', 1, '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         ('sl-1', 'sale-g1', 'STEAK', 2, 2500, 5000, 'USD', 1),
         ('sl-2', 'sale-g2', 'SODA',  3, 300,  900,  'USD', 1),
         ('sl-3', 'sale-g3', 'STEAK', 1, 2500, 2500, 'USD', 1);"
    ))
    .unwrap();

    s.close_shift(&shift.id, 800, None).unwrap();
    let report = s.get_shift_report(&shift.id).unwrap();

    // Revenue = completed sales only: 5000 + 900 = 5900.
    // COGS = (800 × 2) + (100 × 3) = 1900 (the voided line is excluded).
    // Gross profit = 5900 − 1900 = 4000 (~67.8% margin).
    assert_eq!(report.sale_count, 2);
    assert_eq!(report.cogs_minor, 1900);
    assert_eq!(report.gross_profit_minor, 4000);
    let expected_margin = 4000.0 / 5900.0 * 100.0;
    assert!(
        (report.gross_margin_percent - expected_margin).abs() < 1e-9,
        "margin was {}",
        report.gross_margin_percent
    );
}

#[test]
fn get_shift_report_nets_refunded_cost_and_revenue_out_of_profit() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, cost_minor, created_at, updated_at) VALUES
         ('p-1', 'HAT', 'Hat', 1000, 'USD', 400, '{now}', '{now}');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-r1', 'user-1', 'completed', 4000, 'cash', 'USD', 1, '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, cost_minor) VALUES
         ('sl-r1', 'sale-r1', 'HAT', 4, 1000, 4000, 'USD', 1, 400);"
    ))
    .unwrap();
    // One of the four units comes back. Total stays 0 so the refund is the
    // only variable: profit must drop by the unit's REVENUE + COST.
    conn.execute_batch(&format!(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('rf-1', 'sale-r1', 1000, 'USD', '', '', 'user-1', '{now}');
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('rfl-1', 'rf-1', 'sl-r1', 'HAT', 1, 1000, 1000, 'USD', '{now}');"
    ))
    .unwrap();

    s.close_shift(&shift.id, 800, None).unwrap();
    let report = s.get_shift_report(&shift.id).unwrap();

    // Revenue 4000 - refund 1000 = 3000 net. COGS 1600 - 400 = 1200.
    // Profit = 3000 - 1200 = 1800. Gross revenue minus un-netted COGS
    // would have said 2400.
    assert_eq!(report.cogs_minor, 1200);
    assert_eq!(report.gross_profit_minor, 1800);
    let expected = 1800.0 / 3000.0 * 100.0;
    assert!(
        (report.gross_margin_percent - expected).abs() < 1e-9,
        "margin was {}",
        report.gross_margin_percent
    );
}
#[test]
fn get_shift_report_open_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    // Open a shift but don't close it.
    let shift = s.open_shift("user-1", None, 100).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-1', 'user-1', 'completed', 250, 'cash', 'USD', 1, '{now}', '{now}');"
    )).unwrap();

    // Report should still work for an open shift (uses current time as end).
    let report = s.get_shift_report(&shift.id).unwrap();
    assert_eq!(report.shift.status, "open");
    assert!(report.shift.closed_at.is_none());
    assert_eq!(report.sale_count, 1);
    assert_eq!(
        report.payment_breakdown.len(),
        0,
        "no payments table entries"
    );
}

#[test]
fn close_shift_atomic_within_transaction() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Insert a cash sale and a payout.
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-tx', 'user-1', 'completed', 1000, 'cash', 'USD', 1, '{now}', '{now}');"
    )).unwrap();
    s.create_cash_payout(&shift.id, 300, "safe drop").unwrap();

    // Close the shift — should see both the sale and the payout.
    let closed = s.close_shift(&shift.id, 1000, None).unwrap();

    // expected_cash = opening(200) + cash_sales(1000) - payouts(300) = 900
    assert_eq!(closed.expected_cash_minor, Some(900));
    assert_eq!(closed.cash_difference_minor, Some(100)); // 1000 - 900
    assert_eq!(closed.total_cash_minor, 1000);
    assert_eq!(closed.total_payouts_minor, 300);
}

/// RED: a SPLIT-TENDER sale's cash leg is invisible to the drawer because
/// `close_shift` reads `sales.payment_method` (stamped `split`) instead of the
/// `payments` table where each tender is recorded with its real method.
///
/// The shift REPORT already reads `payments` (`get_shift_report`), so the close
/// and the report disagree by construction - the exact defect review 8.4 names.
/// A $10 cash + $10 card sale must put $10 in expected cash, not $0.
#[test]
fn close_shift_sees_the_cash_leg_of_a_split_tender() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    // Open with $100 (10000 minor).
    let shift = s.open_shift("user-1", None, 10000).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // A $20 sale paid $10 cash + $10 card. The sale carries the `split` stamp
    // and the real tenders live in `payments`, exactly as checkout writes them.
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-split', 'user-1', 'completed', 2000, 'split', 'USD', 1, '{now}', '{now}');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
         ('pay-cash', 'sale-split', 'cash', 1000, 'USD', '{now}'),
         ('pay-card', 'sale-split', 'card', 1000, 'USD', '{now}');"
    ))
    .unwrap();

    // Drawer holds opening 10000 + 1000 cash = 11000; close at 11000 is even.
    let closed = s.close_shift(&shift.id, 11000, None).unwrap();
    assert_eq!(
        closed.total_cash_minor, 1000,
        "the cash leg of a split tender must count as cash"
    );
    assert_eq!(
        closed.expected_cash_minor,
        Some(11000),
        "expected_cash must see the cash leg of a split tender (10000 opening + 1000 cash)"
    );
    assert_eq!(
        closed.cash_difference_minor,
        Some(0),
        "the drawer matches once the split's cash leg is counted"
    );
}

/// The invariant behind C16: the closed shift and the shift REPORT must agree
/// on the cash total. The report already summed `payments.amount_minor` by
/// method; the close did not, so the two told different stories about the same
/// split tender. This pins them together so a future change to either end
/// cannot silently re-open the gap.
#[test]
fn close_shift_and_report_agree_on_cash_for_a_split_tender() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 10000).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-split', 'user-1', 'completed', 2000, 'split', 'USD', 1, '{now}', '{now}');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
         ('pay-cash', 'sale-split', 'cash', 1000, 'USD', '{now}'),
         ('pay-card', 'sale-split', 'card', 1000, 'USD', '{now}');"
    ))
    .unwrap();

    // The report is readable while the shift is still open.
    let report = s.get_shift_report(&shift.id).unwrap();
    let report_cash: i64 = report
        .payment_breakdown
        .iter()
        .filter(|b| b.method == "cash")
        .map(|b| b.total_minor)
        .sum();
    assert_eq!(report_cash, 1000, "the report counts the split's cash leg");

    let closed = s.close_shift(&shift.id, 11000, None).unwrap();
    assert_eq!(
        closed.total_cash_minor, report_cash,
        "close and report must agree on cash: the close used to say 0 here"
    );
}

#[test]
fn close_shift_includes_receivable_collections_cash_in_expected_cash() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 10000).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let rec_id = uuid::Uuid::now_v7().to_string();
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-1', 'Alice', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('{rec_id}', 'default', 'cust-1', 'pos', 'INV-REC', 5000, 5000, 'USD', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, recorded_by, note)
         VALUES ('pay-rec-1', 'default', '{rec_id}', 5000, 'USD', 'cash', '{now}', 'user-1', 'Kasbon payment');"
    ))
    .unwrap();

    let closed = s.close_shift(&shift.id, 15000, None).unwrap();
    assert_eq!(
        closed.expected_cash_minor,
        Some(15000),
        "expected cash must include kasbon cash collected during shift"
    );
    assert_eq!(closed.cash_difference_minor, Some(0));
}

/// RED: a failure while summing kasbon cash must fail the close, not read as
/// zero. `SUM` over an aggregate always returns exactly one row, so
/// `QueryReturnedNoRows` cannot be a legitimate answer here -- but the
/// `.unwrap_or(0)` that used to sit on this read turned every other failure
/// into "no kasbon cash was collected". The close then persisted an
/// `expected_cash_minor` short by exactly the amount the cashier took in,
/// permanently, because the same statement closes the shift.
#[test]
fn close_shift_fails_closed_when_receivable_cash_is_unreadable() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 10000).unwrap();
    conn.execute_batch("ALTER TABLE receivable_payments RENAME TO receivable_payments_unreadable;")
        .unwrap();

    let err = s
        .close_shift(&shift.id, 10000, None)
        .expect_err("unreadable kasbon ledger must not close the shift at zero");
    assert!(
        err.to_string().contains("receivable_payments"),
        "the error must name the unreadable table, got: {err}"
    );

    let status: String = conn
        .query_row(
            "SELECT status FROM shifts WHERE id = ?1",
            [&shift.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "open", "a failed close must leave the shift open");
}

/// RED: a refund belongs to the shift of the person who PROCESSED it, not to
/// the shift of whoever sold the original sale. `close_shift` joins refunds to
/// sales on the SALE's `user_id` and ignores `refunds.processed_by`, so a refund
/// handled the next day by another cashier belongs to no shift at all -- silently,
/// and it is typed by the original sale's tender rather than the refund's own.
///
/// Review 8.4. Here user-1 sells for cash on shift A; on shift B user-2 refunds
/// it in cash. Shift A's drawer must be UNTOUCHED by that refund, and shift B's
/// drawer must show the cash leaving.
#[test]
fn close_shift_attributes_a_refund_to_the_shift_that_processed_it() {
    let conn = fresh();
    seed_user(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
         ('user-2', 'bob', 'hash', 'Bob', 'role-staff', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    )
    .unwrap();
    let s = store(&conn);
    let usd: crate::Currency = "USD".parse().unwrap();
    let money = |minor: i64| crate::Money {
        minor_units: minor,
        currency: usd,
    };

    // The original $10 cash sale, made by user-1.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, product_type)
         VALUES ('p-sku', 'SKU', 'Sku', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            created_at, updated_at, user_id, version)
         VALUES ('sale-ref', 1000, 'USD', 1, 'completed', 'cash',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'user-1', 1);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-ref', 'SKU', 1, 1000, 1000, 'USD', 1);"
    )
    .unwrap();

    // Shift A is user-1's, opened and STILL OPEN, with no refund in it yet.
    let shift_a = s.open_shift("user-1", None, 5000).unwrap();

    // Shift B is user-2's, opened later; user-2 processes the cash refund.
    let shift_b = s.open_shift("user-2", None, 5000).unwrap();
    s.create_refund(&crate::Refund::new(
        "sale-ref",
        money(1000),
        "refund",
        "",
        "user-2",
        vec![crate::RefundLine::new(
            "sl-1",
            "SKU",
            1,
            money(1000),
            money(1000),
        )],
    ))
    .unwrap();

    // Close A first: user-1's drawer never saw that refund, so expected cash is
    // just the opening balance -- 5000, diff 0 against a 5000 count.
    let closed_a = s.close_shift(&shift_a.id, 5000, None).unwrap();
    assert_eq!(
        closed_a.expected_cash_minor,
        Some(5000),
        "a refund processed on ANOTHER shift must not touch this shift's drawer"
    );
    assert_eq!(
        closed_a.total_refunds_minor, 0,
        "user-2's refund does not belong to user-1's shift"
    );

    // Close B: user-2's drawer must show the cash refund leaving it.
    let closed_b = s.close_shift(&shift_b.id, 4000, None).unwrap();
    assert_eq!(
        closed_b.total_refunds_minor, 1000,
        "the refund belongs to the shift of the user who processed it"
    );
    assert_eq!(
        closed_b.expected_cash_minor,
        Some(4000),
        "expected cash must subtract the cash refund this shift processed"
    );
}

/// RED: `get_shift_report.refund_count` must attribute a refund to the shift of
/// the user who PROCESSED it, exactly as `close_shift.total_refunds_minor` does.
/// The close path was fixed to join on `refunds.processed_by` (review 8.4), but
/// the report's count still joined on the ORIGINAL sale's `s.user_id` — so the
/// two surfaces of one shift disagreed: the seller's report claimed a refund
/// whose cash never left their drawer, and the processor's report, the one whose
/// drawer actually lost the cash, counted zero.
///
/// Same shape as `close_shift_attributes_a_refund_to_the_shift_that_processed_it`
/// above: user-1 sells for cash, user-2 processes the refund on their own shift.
#[test]
fn get_shift_report_refund_count_attributes_to_the_processor() {
    let conn = fresh();
    seed_user(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
         ('user-2', 'bob', 'hash', 'Bob', 'role-staff', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    )
    .unwrap();
    let s = store(&conn);
    let usd: crate::Currency = "USD".parse().unwrap();
    let money = |minor: i64| crate::Money {
        minor_units: minor,
        currency: usd,
    };

    // The original $10 cash sale, made by user-1.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, product_type)
         VALUES ('p-sku', 'SKU', 'Sku', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            created_at, updated_at, user_id, version)
         VALUES ('sale-ref', 1000, 'USD', 1, 'completed', 'cash',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'user-1', 1);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-ref', 'SKU', 1, 1000, 1000, 'USD', 1);"
    )
    .unwrap();

    // Shift A is user-1's (the seller); shift B is user-2's (the processor).
    let shift_a = s.open_shift("user-1", None, 5000).unwrap();
    let shift_b = s.open_shift("user-2", None, 5000).unwrap();
    s.create_refund(&crate::Refund::new(
        "sale-ref",
        money(1000),
        "refund",
        "",
        "user-2",
        vec![crate::RefundLine::new(
            "sl-1",
            "SKU",
            1,
            money(1000),
            money(1000),
        )],
    ))
    .unwrap();

    let report_a = s.get_shift_report(&shift_a.id).unwrap();
    assert_eq!(
        report_a.refund_count, 0,
        "user-2's refund must not appear on the SELLER's shift report"
    );

    let report_b = s.get_shift_report(&shift_b.id).unwrap();
    assert_eq!(
        report_b.refund_count, 1,
        "the refund belongs to the report of the user who processed it"
    );
}

#[test]
fn get_shift_report_empty_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();

    let report = s.get_shift_report(&shift.id).unwrap();
    assert_eq!(report.sale_count, 0);
    assert_eq!(report.void_count, 0);
    assert_eq!(report.refund_count, 0);
    assert!(report.payment_breakdown.is_empty());
    assert!(report.hourly_breakdown.is_empty());
}

// ── C18 / P1.3: the duplicate check and the INSERT are one decision ──

/// A migrated file-backed database, so two connections see the same rows
/// (an in-memory database is private per connection, which is exactly what a
/// race test cannot use).
fn fresh_file(dir: &std::path::Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("kasir.db");
    let mut file_conn = Connection::open(&path).unwrap();
    {
        let template = migrations::fresh_db();
        let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
        backup
            .run_to_completion(10, std::time::Duration::from_millis(0), None)
            .unwrap();
    }
    file_conn
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    file_conn
        .pragma_update(None, "busy_timeout", "5000")
        .unwrap();
    file_conn
}

/// The invariant this slice exists for: a terminal that already hosts an open
/// shift cannot host a second one, and the refused open leaves no row.
#[test]
fn open_shift_second_open_on_same_terminal_refused() {
    let conn = fresh();
    seed_user(&conn);
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, created_at, updated_at) VALUES
         ('term-1', 'Front Register', 'dev-001', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
    )
    .unwrap();
    let s = store(&conn);

    let first = s.open_shift("user-1", Some("term-1"), 100).unwrap();

    let err = s.open_shift("user-1", Some("term-1"), 200).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
        "expected Validation error for a second open on the same terminal, got: {err}"
    );

    // The refused open left no row: the terminal still has exactly one open
    // shift, and it is the first one.
    let open_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM shifts WHERE terminal_id = 'term-1' AND status = 'open'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(open_rows, 1, "the refused open must not leave a shift row");
    assert_eq!(s.get_active_shift("user-1").unwrap().unwrap().id, first.id);
}

/// A failed open (here: a deactivated user) must leave no shift row at all —
/// the row and its opening float are written together or not at all.
#[test]
fn open_shift_failed_open_leaves_no_row() {
    let conn = fresh();
    seed_inactive_user(&conn);
    let s = store(&conn);

    let err = s.open_shift("user-inactive", None, 100).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "user_id"));

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM shifts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused open must leave no shift row");
}

/// Two opens for the same user, forced rather than hoped for.
///
/// Connection B stages the rival open — an uncommitted `shifts` row — under a
/// write lock it holds until its own timer releases it. A (the second open for
/// that user) runs on the main thread the instant B announces the lock, so its
/// duplicate check lands inside B's window.
///
/// Without a transaction around the check, A reads the still-empty duplicate
/// count (a WAL reader does not block on a writer), blocks on B's lock at the
/// INSERT, and then inserts once B commits — two open shifts for one user.
/// With `BEGIN IMMEDIATE` A takes the write lock before the check, waits for B,
/// and then refuses.
#[test]
fn open_shift_race_cannot_create_a_second_open_shift() {
    // The guard owns the directory and deletes it on drop.
    let scratch = kasirmu_test_support::ScratchDir::new("shift-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    {
        let conn = fresh_file(dir);
        seed_user(&conn);
    }

    // B holds the write lock until A's busy handler reports A is BLOCKED on it —
    // no timer (O-T15).
    //
    // The 300 ms sleep this replaces was a bet on wall-clock behaviour: a host
    // that descheduled A past B's commit turned the intended "A waits on B's
    // lock" into "A ran afterwards", and the test's own outcome silently differed.
    // The property being pinned is that A's `BEGIN IMMEDIATE` must contend with
    // B's lock BEFORE its duplicate check, so the check runs against B's
    // committed row — A blocking on that lock is exactly that event, and A's busy
    // handler can report it from inside the call. The wait is bounded (5 s,
    // matching A's busy_timeout) so a regression that takes no write lock FAILS
    // here instead of hanging.
    static A_IS_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    static A_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
        std::sync::Mutex::new(None);
    fn note_a_is_waiting(_attempts: i32) -> bool {
        if !A_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
            && let Some(tx) = A_WAITING_TX.lock().unwrap().as_ref()
        {
            let _ = tx.send(());
        }
        true
    }

    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            tx.execute(
                "INSERT INTO shifts (id, user_id, opening_balance_minor, opened_at, created_at, updated_at, status)
                 VALUES ('rival', 'user-1', 100, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'open')",
                [],
            )
            .unwrap();
            locked_tx.send(()).unwrap();
            // Release on A's report (or on the bound, in which case A's outcome
            // is classified below rather than the test hanging).
            let _ = a_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
        })
    };
    locked_rx.recv().unwrap();

    // A is the losing second open. It runs on the main thread so its write
    // lock request lands inside B's window instead of after B's commit.
    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    // rusqlite's `busy_handler` takes a function POINTER, so the handler cannot
    // capture the sender: it reports through a `static` mailbox instead.
    A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
    conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
    let outcome = Store::new(&conn_a).open_shift("user-1", None, 200);
    rival.join().unwrap();

    assert!(
        A_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing open must have BLOCKED on B's write lock before its duplicate \
         check; it never entered the race window"
    );

    let err = outcome.expect_err("a second open shift for the same user must be refused");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
        "expected Validation error for the losing open, got: {err}"
    );

    let check: Connection = Connection::open(&db_path).unwrap();
    let open_rows: i64 = check
        .query_row(
            "SELECT COUNT(*) FROM shifts WHERE user_id = 'user-1' AND status = 'open'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        open_rows, 1,
        "the losing open must not leave a second open shift"
    );
}

/// A counted drawer cannot be negative, and `open_shift` has said so since it was
/// written (`opening_balance_minor` ≥ 0). `close_shift` accepted any i64, so a
/// negative count — a keypad slip, a corrupt payload — was persisted as the
/// shift's `closing_balance_minor` AND produced a `cash_difference_minor` that
/// accounting had no way to read as a mistake. The two doors take the same
/// physical quantity and must agree on what is not a quantity.
#[test]
fn close_shift_refuses_a_negative_counted_balance() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let shift = s.open_shift("user-1", Some("term-1"), 50_000).unwrap();

    let err = s
        .close_shift(&shift.id, -100, None)
        .expect_err("negative count refused");

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "closing_balance_minor"),
        other => panic!("expected Validation{{field: closing_balance_minor}}, got {other:?}"),
    }

    // The shift must still be open: a refused close cannot half-apply.
    let after = s.get_shift(&shift.id).unwrap().expect("shift row");
    assert!(!after.is_closed(), "the refused close left the shift open");
    assert_eq!(after.closing_balance_minor, None, "no balance was written");
}

/// SHIFT-EXPECTED-CASH-OVERFLOW-01: `close_shift` computed
/// `opening + total_cash + receivable_cash - cash_refunds - total_payouts` with bare
/// operators. `opening_balance_minor` is caller-supplied and only checked for
/// non-negativity, so `i64::MAX` as the opening float plus a single cash sale
/// wrapped the expected cash NEGATIVE — and the drawer then reported a phantom
/// shortage/overage instead of refusing. COR-29 already ruled bare `+` on an
/// unbounded IPC input a bug in this same table family.
#[test]
fn close_shift_refuses_an_expected_cash_that_would_overflow() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    // Legacy row written directly: open_shift now caps the opening count
    // at MAX_MINOR_UNITS (Wave 7), so an i64::MAX float can only arrive
    // from a pre-ceiling/synced row — the fold must still refuse.
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "INSERT INTO shifts (id, user_id, terminal_id, opening_balance_minor, opened_at, created_at, updated_at, status)
         VALUES (?1, ?2, NULL, ?3, ?4, ?4, ?4, ?5)",
        params!["shift-overflow", "user-1", i64::MAX, now, "open"],
    )
    .unwrap();
    let shift = s.get_shift("shift-overflow").unwrap().expect("shift row");
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-overflow', 'user-1', 'completed', 1000, 'cash', 'USD', 1, '{now}', '{now}');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
         ('pay-overflow', 'sale-overflow', 'cash', 1000, 'USD', '{now}');"
    ))
    .unwrap();

    let err = s
        .close_shift(&shift.id, 1000, None)
        .expect_err("expected cash must not wrap; it must refuse");
    assert!(
        err.to_string().contains("expected cash"),
        "the refusal must name the expected cash, got: {err}"
    );
    // And the shift must still be open, with nothing persisted.
    let state: String = conn
        .query_row(
            "SELECT status FROM shifts WHERE id = ?1",
            [&shift.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(state, "open", "a refused close must not close the shift");
}

/// Closing a drawer is the first event a cash investigation reads, and the
/// `shifts` table carries no `closed_by` column — so without an audit row
/// nothing records who closed it, while voids, refunds and write-offs all log.
#[test]
fn close_shift_records_count_and_variance_in_the_audit_chain() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let shift = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift_with_actor(&shift.id, 150, Some("till 2"), "user-3")
        .unwrap();

    let (details, hash, actor): (String, String, String) = conn
        .query_row(
            "SELECT details, hash, user_id FROM audit_log
             WHERE action = 'shift.close' AND target_id = ?1",
            params![shift.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("a close must leave an audit row");
    assert_eq!(actor, "user-3");
    assert!(!hash.is_empty(), "the row must be chained");
    assert!(
        details.contains("\"cash_difference_minor\":50"),
        "got {details}"
    );
    assert!(
        details.contains("\"expected_cash_minor\":100"),
        "got {details}"
    );
    assert!(details.contains("till 2"), "got {details}");
}

/// A store database can hold products of two tenants, and `products` is unique
/// on `(tenant_id, sku)` -- so one SKU can have two rows. A legacy sale line
/// (written before `sale_lines.product_id` existed) has no product id to join
/// on, and the COGS fallback must therefore pick ONE deterministic row. Before
/// the deterministic `MIN(p2.id)` subquery the join matched BOTH rows and the
/// shift's COGS was counted twice (the same defect shape the reports family
/// fixed, pinned here for the shift report).
#[test]
fn get_shift_report_does_not_double_count_a_line_whose_sku_exists_twice() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 200).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, cost_minor, tenant_id, created_at, updated_at) VALUES
         ('a-dup', 'DUP', 'Dup A', 500, 'USD', 400, 'tenant-a', '{now}', '{now}'),
         ('z-dup', 'DUP', 'Dup B', 500, 'USD', 900, 'tenant-b', '{now}', '{now}');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at) VALUES
         ('sale-dup', 'user-1', 'completed', 1000, 'cash', 'USD', 1, '{now}', '{now}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
         ('sl-dup', 'sale-dup', 'DUP', 2, 500, 1000, 'USD', 1);"
    ))
    .unwrap();

    s.close_shift(&shift.id, 800, None).unwrap();
    let report = s.get_shift_report(&shift.id).unwrap();

    // ONE row's cost, never both: 400 x 2 = 800 (the a-dup row wins by id).
    // A double-matching join would have summed 400 + 900 = 1300 per unit.
    assert_eq!(report.cogs_minor, 800);
    assert_eq!(report.gross_profit_minor, 200);
}

/// RED: the drawer expectation a screen shows must be the one the close stores.
///
/// `SHIFT-EXPECTED-CASH-MISSING-TERMS-01`. The close modal on the shift-management
/// screen derived its 'Expected in
/// drawer' figure as opening + cash sales − payouts, while `close_shift` uses FIVE
/// terms: opening + cash tenders + cash collected against receivables (kasbon) −
/// cash refunds − payouts. On a normal shift with a kasbon collection and a cash
/// refund the two figures differ in BOTH directions, so the cashier counted the
/// drawer against a number that could not be right and reported a phantom overage.
///
/// This pins the preview to the close: same terms, same total, and the preview
/// itself writes nothing.
#[test]
fn expected_cash_preview_matches_the_figure_the_close_stores() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 10000).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // A 5 000 cash sale INSIDE the shift window, plus the line a refund can hang off.
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, product_type)
         VALUES ('p-sku', 'SKU', 'Sku', 5000, 'USD', '{now}', '{now}', 'retail');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            created_at, updated_at, user_id, version)
         VALUES ('sale-cash', 5000, 'USD', 1, 'completed', 'cash', '{now}', '{now}', 'user-1', 1);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'sale-cash', 'SKU', 1, 5000, 5000, 'USD', 1);"
    ))
    .unwrap();

    // 1 000 of that sale refunded in cash, by this cashier, inside the window.
    s.create_refund(&crate::Refund::new(
        "sale-cash",
        crate::Money {
            minor_units: 1000,
            currency: "USD".parse().unwrap(),
        },
        "refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            "sl-1",
            "SKU",
            1,
            crate::Money {
                minor_units: 1000,
                currency: "USD".parse().unwrap(),
            },
            crate::Money {
                minor_units: 1000,
                currency: "USD".parse().unwrap(),
            },
        )],
    ))
    .unwrap();

    // 5 000 of kasbon (piutang) collected in cash — money in the drawer with no sale.
    let rec_id = uuid::Uuid::now_v7().to_string();
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES ('cust-1', 'Alice', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('{rec_id}', 'default', 'cust-1', 'pos', 'INV-REC', 5000, 5000, 'USD', 'paid', '', '{now}', '{now}');
         INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, recorded_by, note)
         VALUES ('pay-rec-1', 'default', '{rec_id}', 5000, 'USD', 'cash', '{now}', 'user-1', 'Kasbon payment');"
    ))
    .unwrap();

    // A 2 000 safe drop leaves the drawer.
    s.create_cash_payout(&shift.id, 2000, "bank drop").unwrap();

    // opening 10 000 + cash 5 000 + kasbon 5 000 − refund 1 000 − payout 2 000 = 17 000.
    let preview = s
        .expected_cash_for_shift(&shift.id)
        .expect("an open shift must be previewable");
    assert_eq!(preview.opening_balance_minor, 10000);
    assert_eq!(preview.total_cash_minor, 5000, "cash tenders in the window");
    assert_eq!(
        preview.receivable_cash_minor, 5000,
        "kasbon cash is a term the screen used to omit"
    );
    assert_eq!(
        preview.cash_refunds_minor, 1000,
        "cash refunds are a term the screen used to omit"
    );
    assert_eq!(preview.total_payouts_minor, 2000);
    assert_eq!(
        preview.expected_cash_minor, 17000,
        "opening + cash + kasbon − refunds − payouts"
    );

    // A preview is a READ: it must not close or otherwise move the shift.
    let status: String = conn
        .query_row(
            "SELECT status FROM shifts WHERE id = ?1",
            [&shift.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "open", "previewing must not close the shift");

    // And the close must store EXACTLY the figure that was previewed.
    let closed = s.close_shift(&shift.id, 17000, None).unwrap();
    assert_eq!(
        closed.expected_cash_minor,
        Some(preview.expected_cash_minor),
        "the preview and the stored expectation must be one number"
    );
    assert_eq!(closed.cash_difference_minor, Some(0));
}

/// A closed shift's expectation is final, so it is refused rather than re-derived
/// over a window that has since widened.
#[test]
fn expected_cash_preview_refuses_a_closed_shift() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);

    let shift = s.open_shift("user-1", None, 100).unwrap();
    s.close_shift(&shift.id, 100, None).unwrap();

    let err = s
        .expected_cash_for_shift(&shift.id)
        .expect_err("a closed shift has no preview");
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "status"),
        "got {err:?}"
    );
}

#[test]
fn expected_cash_preview_reports_a_missing_shift() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .expected_cash_for_shift("not-a-shift")
        .expect_err("no shift, no expectation");
    assert!(matches!(err, CoreError::NotFound { .. }), "got {err:?}");
}

#[test]
fn money_bounds_shift_report_overflow_refused_not_wrapped() {
    // Net revenue i64::MAX minus a negative COGS overflows i64; the
    // report must refuse rather than wrap gross profit negative.
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let shift = s.open_shift("user-1", None, 100).unwrap();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    conn.execute(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, created_at, updated_at)
         VALUES ('sale-huge', 'user-1', 'completed', ?1, 'cash', 'USD', 1, ?2, ?2)",
        rusqlite::params![i64::MAX, now],
    )
    .unwrap();
    // Negative snapshot cost (no CHECK on cost_minor): gross profit is
    // net (i64::MAX) minus cogs (-5), which overflows.
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, cost_minor)
         VALUES ('sl-huge', 'sale-huge', 'X', 1, ?1, ?1, 'USD', 1, -5)",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    assert!(s.get_shift_report(&shift.id).is_err());
}

// MONEY-BOUNDS (Wave 7): the counted drawer figures are capped at
// MAX_MINOR_UNITS at both doors. There is no denomination-count API in
// core — opening/closing are single counted amounts — so the ceiling
// applies to those counts, and the expected-cash fold over them stays
// checked (pinned by close_shift_refuses_an_expected_cash_that_would_overflow).
#[test]
fn money_ceiling_open_shift_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let max = foundation::money::MAX_MINOR_UNITS;

    let err = s.open_shift("user-1", None, max + 1).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "opening_balance_minor");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM shifts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused open must leave no shift row");

    let shift = s.open_shift("user-1", None, max).unwrap();
    assert_eq!(shift.opening_balance_minor, max);
}

#[test]
fn money_ceiling_close_shift_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    let max = foundation::money::MAX_MINOR_UNITS;
    let shift = s.open_shift("user-1", None, 0).unwrap();

    let err = s.close_shift(&shift.id, max + 1, None).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "closing_balance_minor");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }
    let after = s.get_shift(&shift.id).unwrap().expect("shift row");
    assert!(!after.is_closed(), "the refused close left the shift open");
    assert_eq!(after.closing_balance_minor, None);

    let closed = s.close_shift(&shift.id, max, None).unwrap();
    assert_eq!(closed.closing_balance_minor, Some(max));
    assert_eq!(closed.cash_difference_minor, Some(max));
}

#[test]
fn open_shift_refuses_inexact_user_and_terminal_identities() {
    // Shift::new already refuses a padded/blank/garbled user or terminal;
    // the store door must not diverge by trimming the user into the row
    // it almost names while storing the terminal verbatim.
    let conn = fresh();
    seed_user(&conn);
    let s = store(&conn);
    for bad in [" user-1", "user-1 ", "user 1", "user\u{1}1", "   "] {
        let err = s.open_shift(bad, None, 0).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
            "user_id {bad:?} must be refused by name, got {err:?}"
        );
    }
    for bad in ["", "   ", " term-1", "term-1 ", "term 1", "term\u{1}1"] {
        let err = s.open_shift("user-1", Some(bad), 0).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "terminal_id"),
            "terminal_id {bad:?} must be refused by name, got {err:?}"
        );
    }
    let open: i64 = conn
        .query_row("SELECT COUNT(*) FROM shifts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(open, 0, "refused opens must write no shift row");
}

/// A stored `is_active` outside {0, 1} is inactive to every
/// exact-match liveness gate, so it must not open a shift either:
/// reading any nonzero as active here let an account the login and
/// authorization doors refuse start a cash shift.
#[test]
fn open_shift_with_non_boolean_is_active_rejected() {
    let conn = fresh();
    seed_user(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact gate still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute("UPDATE users SET is_active = 2 WHERE id = 'user-1'", [])
        .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let err = store(&conn).open_shift("user-1", None, 100).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "user_id"),
        "expected Validation error for non-boolean is_active, got: {err}"
    );
}

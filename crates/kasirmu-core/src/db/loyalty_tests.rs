use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_customer(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO customers (id, name, notes, created_at, updated_at)
         VALUES (?1, ?2, '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, name],
    )
    .unwrap();
}

fn seed_sale(conn: &Connection, id: &str) {
    seed_sale_for_customer(conn, id, None, 0);
}

fn seed_sale_for_customer(
    conn: &Connection,
    id: &str,
    customer_id: Option<&str>,
    total_minor: i64,
) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, ?2, 'USD', 0, 'completed', ?3, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', ?2, 0)",
        params![id, total_minor, customer_id],
    )
    .unwrap();
}

#[test]
fn get_or_create_creates_account() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    assert_eq!(account.customer_id, "cust-1");
    assert_eq!(account.points, 0);
    assert_eq!(account.lifetime_points, 0);
    assert_eq!(account.tier_id.as_deref(), Some("tier-bronze"));
}

#[test]
fn get_or_create_returns_existing() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    let a1 = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    let a2 = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    assert_eq!(a1.id, a2.id);
}

#[test]
fn earn_points_creates_transaction() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let txn = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();
    assert_eq!(txn.txn_type, "earn");
    assert_eq!(txn.points, 100); // 1000 * 10 / 100 * 1.0

    let details = store(&conn).get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(details.account.points, 100);
    assert_eq!(details.account.lifetime_points, 100);
}

#[test]
fn earn_points_is_idempotent_for_replayed_sale() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let first = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();
    let second = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();

    assert_eq!(first.id, second.id);
    let details = store(&conn).get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(details.account.points, first.points);
    assert_eq!(details.account.lifetime_points, first.points);
    assert_eq!(details.recent_transactions.len(), 1);
}

#[test]
fn a_replayed_earn_with_a_different_total_is_refused() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let first = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();

    // The sale row is the truth for the earn basis (EAR-01). A retry that
    // claims a different total is a caller bug, and answering it with the
    // earlier award would hide which number actually reached the ladder.
    let err = store(&conn)
        .earn_points("cust-1", "sale-1", 9999)
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "total_minor");
            assert!(
                message.contains("9999") && message.contains("1000"),
                "{message}"
            );
        }
        other => panic!("expected a Validation error, got {other:?}"),
    }

    // The identical retry stays idempotent.
    let second = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();
    assert_eq!(first.id, second.id);
    assert_eq!(first.points, second.points);
}

#[test]
fn update_tier_rejects_invalid_values() {
    let conn = fresh();
    let s = store(&conn);

    for (field, args) in [
        ("name", ("", 0, 10, 1_000_000, "#ffffff")),
        ("min_points", ("Bronze", -1, 10, 1_000_000, "#ffffff")),
        ("points_per_unit", ("Bronze", 0, 0, 1_000_000, "#ffffff")),
        (
            "earn_multiplier_millionths",
            ("Bronze", 0, 10, 0, "#ffffff"),
        ),
        ("colour", ("Bronze", 0, 10, 1_000_000, "not-a-colour")),
    ] {
        let err = s
            .update_tier("tier-bronze", args.0, args.1, args.2, args.3, args.4)
            .unwrap_err();
        assert!(matches!(err, CoreError::Validation { field: actual, .. } if actual == field));
    }
}

#[test]
fn earn_points_with_silver_multiplier() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    // Create account first, then bump to Silver (1.25x multiplier).
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    conn.execute(
        "UPDATE loyalty_accounts SET tier_id = 'tier-silver' WHERE customer_id = 'cust-1'",
        [],
    )
    .unwrap();

    let txn = store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();
    // 1000 * 10 / 100 * 1.25 = 125
    assert_eq!(txn.points, 125);
}

#[test]
fn redeem_points_deducts_and_returns_value() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 1000);
    store(&conn).earn_points("cust-1", "sale-1", 5000).unwrap();

    let (txn, discount) = store(&conn).redeem_points("cust-1", 200, "sale-2").unwrap();
    assert_eq!(txn.points, -200);
    assert_eq!(discount, 200); // 200 points = 200 minor units
    // The seeded sale is USD (exp 2): 200 minor units render as a decimal.
    assert_eq!(txn.description, "Redeemed 200 points for 2.00 discount");

    let details = store(&conn).get_loyalty_account("cust-1").unwrap().unwrap();
    // 5000 * 10 / 100 * 1.0 = 500 earned - 200 redeemed = 300
    assert_eq!(details.account.points, 300);
}

#[test]
fn redeem_points_note_uses_sale_currency_exponent() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
    // IDR sale (exp 0): the minor unit IS the Rupiah, so the discount
    // stays raw in the description.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-idr', 10000, 'IDR', 0, 'completed', 'cust-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 10000, 0)",
        [],
    )
    .unwrap();
    store(&conn)
        .earn_points("cust-1", "sale-earn", 5000)
        .unwrap();

    let (txn, discount) = store(&conn)
        .redeem_points("cust-1", 500, "sale-idr")
        .unwrap();
    assert_eq!(discount, 500);
    assert_eq!(txn.description, "Redeemed 500 points for 500 discount");

    // The DB-stored row (written inside the transaction) formats the same way.
    let details = store(&conn).get_loyalty_account("cust-1").unwrap().unwrap();
    let stored = details
        .recent_transactions
        .iter()
        .find(|t| t.txn_type == "redeem")
        .unwrap();
    assert_eq!(stored.description, "Redeemed 500 points for 500 discount");
}

#[test]
fn redeem_points_retry_returns_original_transaction_after_balance_changes() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-redeem", Some("cust-1"), 1000);
    store(&conn)
        .earn_points("cust-1", "sale-earn", 5000)
        .unwrap();

    let first = store(&conn)
        .redeem_points("cust-1", 200, "sale-redeem")
        .unwrap();
    let retry = store(&conn)
        .redeem_points("cust-1", 200, "sale-redeem")
        .unwrap();

    assert_eq!(first.0.id, retry.0.id);
    assert_eq!(first.1, retry.1);
    assert_eq!(
        store(&conn)
            .get_loyalty_account("cust-1")
            .unwrap()
            .unwrap()
            .account
            .points,
        300
    );
}

#[test]
fn redeem_points_rejects_customer_mismatch_and_over_discount() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_customer(&conn, "cust-2", "Bob");
    seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-other", Some("cust-2"), 1000);
    seed_sale_for_customer(&conn, "sale-small", Some("cust-1"), 50);
    store(&conn)
        .earn_points("cust-1", "sale-earn", 5000)
        .unwrap();

    let mismatch = store(&conn)
        .redeem_points("cust-1", 100, "sale-other")
        .unwrap_err();
    assert!(matches!(
        mismatch,
        CoreError::Validation {
            field: "sale_id",
            ..
        }
    ));

    let over_discount = store(&conn)
        .redeem_points("cust-1", 100, "sale-small")
        .unwrap_err();
    assert!(matches!(
        over_discount,
        CoreError::Validation {
            field: "points",
            ..
        }
    ));
}

#[test]
fn redeem_points_insufficient() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    let err = store(&conn)
        .redeem_points("cust-1", 100, "sale-1")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "points"));
}

#[test]
fn list_tiers_returns_seeded() {
    let conn = fresh();
    let tiers = store(&conn).list_tiers().unwrap();
    assert_eq!(tiers.len(), 4);
    assert_eq!(tiers[0].name, "Bronze");
    assert_eq!(tiers[1].name, "Silver");
    assert_eq!(tiers[2].name, "Gold");
    assert_eq!(tiers[3].name, "Platinum");
}

#[test]
fn update_tier_modifies_fields() {
    let conn = fresh();
    let updated = store(&conn)
        .update_tier("tier-bronze", "Bronze Updated", 0, 15, 1_500_000, "#ff0000")
        .unwrap();
    assert_eq!(updated.name, "Bronze Updated");
    assert_eq!(updated.points_per_unit, 15);
    assert_eq!(updated.earn_multiplier_millionths, 1_500_000);
}

#[test]
fn get_points_value_converts_correctly() {
    let conn = fresh();
    assert_eq!(store(&conn).get_points_value(100).unwrap(), 100);
    assert_eq!(store(&conn).get_points_value(50).unwrap(), 50);
    assert_eq!(store(&conn).get_points_value(0).unwrap(), 0);
    assert!(matches!(
        store(&conn).get_points_value(-1),
        Err(CoreError::Validation {
            field: "points",
            ..
        })
    ));
}

#[test]
fn customer_not_found_returns_error() {
    let conn = fresh();
    let err = store(&conn)
        .get_or_create_loyalty_account("nonexistent")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "customer"));
}

// ── Additional edge-case tests ─────────────────────────────────

#[test]
fn list_loyalty_accounts_ordered_by_points() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_customer(&conn, "cust-2", "Bob");
    seed_customer(&conn, "cust-3", "Charlie");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-2"), 10000);

    let s = store(&conn);
    // Create accounts
    s.get_or_create_loyalty_account("cust-1").unwrap();
    s.get_or_create_loyalty_account("cust-2").unwrap();
    s.get_or_create_loyalty_account("cust-3").unwrap();

    // Earn different point amounts
    s.earn_points("cust-1", "sale-1", 5000).unwrap(); // 500 points
    s.earn_points("cust-2", "sale-2", 10000).unwrap(); // 1000 points

    let accounts = s.list_loyalty_accounts().unwrap();
    assert_eq!(accounts.len(), 3);
    // ORDER BY lifetime_points DESC: cust-2 (1000) first, cust-1 (500) second, cust-3 (0) third
    assert_eq!(accounts[0].account.customer_id, "cust-2");
    assert_eq!(accounts[1].account.customer_id, "cust-1");
    assert_eq!(accounts[2].account.customer_id, "cust-3");
}

#[test]
fn list_loyalty_accounts_empty() {
    let conn = fresh();
    // Seed a customer but don't create any loyalty accounts
    seed_customer(&conn, "cust-1", "Alice");
    let accounts = store(&conn).list_loyalty_accounts().unwrap();
    assert!(accounts.is_empty());
}

#[test]
fn list_loyalty_accounts_excludes_erased_customers() {
    let conn = fresh();
    seed_customer(&conn, "cust-active", "Alice");
    seed_customer(&conn, "cust-erased", "Bob");
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-active").unwrap();
    s.get_or_create_loyalty_account("cust-erased").unwrap();
    s.erase_customer("cust-erased").unwrap();

    let accounts = s.list_loyalty_accounts().unwrap();

    assert_eq!(
        accounts
            .iter()
            .map(|entry| entry.account.customer_id.as_str())
            .collect::<Vec<_>>(),
        vec!["cust-active"],
        "management listing must hide erased customer tombstones"
    );
}

#[test]
fn earn_points_validation_zero_total() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 0);
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    // total_minor = 0 → 0 points → Validation error
    let err = store(&conn).earn_points("cust-1", "sale-1", 0).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "total_minor"));
}

#[test]
fn earn_points_small_total_rounds_to_one() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 9);
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    // total_minor = 9 → base = 90 → 90.0 / 100.0 * 1.0 = 0.9 → rounds to 1
    // With the fix for integer truncation, fractional cents are preserved
    let txn = store(&conn).earn_points("cust-1", "sale-1", 9).unwrap();
    assert_eq!(
        txn.points, 1,
        "9 cents with 10 pts/unit should round 0.9 → 1"
    );
}

#[test]
fn earn_points_tiny_total_rounds_to_zero() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 4);
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    // total_minor = 4 → base = 40 → 40.0 / 100.0 * 1.0 = 0.4 → rounds to 0 → err
    let err = store(&conn).earn_points("cust-1", "sale-1", 4).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "total_minor"));
}

#[test]
fn earn_points_no_integer_truncation_for_sub_dollar_amounts() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 155);
    store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    // total_minor = 155 ($1.55), points_per_unit = 10, multiplier 1.0 (1_000_000)
    // Correct math: 155 * 10 / 100 = 15.5 → round → 16
    // Integer-division bug: 155 * 10 / 100 = 15 (truncated) → 15
    let txn = store(&conn).earn_points("cust-1", "sale-1", 155).unwrap();
    assert_eq!(
        txn.points, 16,
        "$1.55 with 10 pts/unit should earn 16 pts (rounded from 15.5), \
         not {} from integer truncation",
        txn.points
    );

    // Verify account balance matches
    let details = store(&conn).get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(details.account.points, 16);
    assert_eq!(details.account.lifetime_points, 16);
}

#[test]
fn earn_points_multiple_sub_dollar_amounts_stack_correctly() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 155);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 249);
    seed_sale_for_customer(&conn, "sale-3", Some("cust-1"), 99);
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();

    // Three sub-dollar purchases that should round correctly
    // $1.55 → 16 pts, $2.49 → 25 pts, $0.99 → 10 pts
    s.earn_points("cust-1", "sale-1", 155).unwrap();
    s.earn_points("cust-1", "sale-2", 249).unwrap();
    s.earn_points("cust-1", "sale-3", 99).unwrap();

    // Expected: 16 + 25 + 10 = 51 (with correct float division)
    // Bug: 15 + 24 + 9 = 48 (with integer truncation before f64 cast)
    let details = s.get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(
        details.account.points, 51,
        "accumulated points from 155+249+99 should be 51, got {}",
        details.account.points
    );
    assert_eq!(
        details.account.lifetime_points, 51,
        "lifetime_points should also be 51, got {}",
        details.account.lifetime_points
    );
}

#[test]
fn redeem_points_zero_returns_validation_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 1000);
    store(&conn).earn_points("cust-1", "sale-1", 5000).unwrap();

    let err = store(&conn)
        .redeem_points("cust-1", 0, "sale-2")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "points"));
}

#[test]
fn redeem_points_negative_returns_validation_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 1000);
    store(&conn).earn_points("cust-1", "sale-1", 5000).unwrap();

    let err = store(&conn)
        .redeem_points("cust-1", -50, "sale-2")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "points"));
}

#[test]
fn redeem_points_no_account_returns_not_found() {
    let conn = fresh();
    seed_sale(&conn, "sale-1");
    let err = store(&conn)
        .redeem_points("nonexistent", 100, "sale-1")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "loyalty_account"));
}

#[test]
fn update_tier_not_found() {
    let conn = fresh();
    let err = store(&conn)
        .update_tier("nonexistent", "No Tier", 0, 10, 1_000_000, "#000")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "loyalty_tier"));
}

#[test]
fn earn_points_updates_tier_automatically() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 2000);
    seed_sale(&conn, "sale-2");

    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();

    // Earn enough points to reach Silver tier (min_points = 200 for Silver)
    // 2000 * 10 / 100 * 1.0 = 200 points → should auto-upgrade to Silver
    s.earn_points("cust-1", "sale-1", 2000).unwrap();

    let details = s.get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(details.account.tier_id.as_deref(), Some("tier-silver"));
    assert!(details.tier.is_some());
    assert_eq!(details.tier.as_ref().unwrap().name, "Silver");
}

#[test]
fn earn_points_multiple_stacked() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 2000);
    seed_sale_for_customer(&conn, "sale-3", Some("cust-1"), 3000);

    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();

    // sale-1: Bronze 1.0x → 1000*10/100=100 points. Upgrades to Silver.
    // sale-2: Silver 1.25x → 2000*10/100*1.25=250 points. Total: 350.
    // sale-3: Silver 1.25x → 3000*10/100*1.25=375 points. Total: 725.
    s.earn_points("cust-1", "sale-1", 1000).unwrap();
    s.earn_points("cust-1", "sale-2", 2000).unwrap();
    s.earn_points("cust-1", "sale-3", 3000).unwrap();

    let details = s.get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(details.account.points, 725);
    assert_eq!(details.account.lifetime_points, 725);
    // Should have 3 recent transactions
    assert_eq!(details.recent_transactions.len(), 3);
}

// ── LOY-02 (migration 128): unique earn/redeem projection index ──

/// The audit's LOY-02 recommendation: enforce idempotency at the
/// database layer with a unique projection key (account_id, sale_id,
/// txn_type) so a CONCURRENT replay — both callers passing the
/// application-layer lookup, then both inserting — can never
/// double-award. `earn_points`/`redeem_points` recover from the
/// resulting ConstraintViolation by returning the winning row, but that
/// recovery depends on the index existing. Pin: a second row for the
/// same projection must be rejected by the database.
#[test]
fn duplicate_earn_projection_row_is_rejected_by_database() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale(&conn, "sale-1");
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    // The winning concurrent replay row is already in the ledger.
    conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-win', ?1, 'sale-1', 100, 'earn', 'winning row', '2025-01-01T00:00:00.000Z')",
        params![account.id],
    )
    .unwrap();

    // A losing concurrent replay must hit the unique projection index
    // instead of double-awarding the same sale.
    let duplicate = conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-lose', ?1, 'sale-1', 100, 'earn', 'losing row', '2025-01-01T00:00:00.000Z')",
        params![account.id],
    );
    assert!(
        matches!(
            &duplicate,
            Err(rusqlite::Error::SqliteFailure(code, _))
                if code.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "duplicate (account_id, sale_id, 'earn') row must be rejected by the unique \
         projection index, got: {duplicate:?}"
    );
}

/// The same projection must also hold for redemptions: one 'redeem'
/// row per (account, sale). A retried checkout must not double-deduct.
#[test]
fn duplicate_redeem_projection_row_is_rejected_by_database() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();
    conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-win', ?1, 'sale-1', -100, 'redeem', 'winning row', '2025-01-01T00:00:00.000Z')",
        params![account.id],
    )
    .unwrap();

    let duplicate = conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-lose', ?1, 'sale-1', -100, 'redeem', 'losing row', '2025-01-01T00:00:00.000Z')",
        params![account.id],
    );
    assert!(
        matches!(
            &duplicate,
            Err(rusqlite::Error::SqliteFailure(code, _))
                if code.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "duplicate (account_id, sale_id, 'redeem') row must be rejected, got: {duplicate:?}"
    );
}

/// A sale may legitimately carry BOTH an earn and a redeem row — the
/// projection key is (account, sale, TYPE), so the index must not
/// collapse different transaction types for the same sale.
#[test]
fn earn_and_redeem_for_same_sale_are_distinct_projections() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 5000);
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-earn', ?1, 'sale-1', 500, 'earn', 'earned', '2025-01-01T00:00:00.000Z')",
        params![account.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
         VALUES ('txn-redeem', ?1, 'sale-1', -100, 'redeem', 'redeemed', '2025-01-02T00:00:00.000Z')",
        params![account.id],
    )
    .unwrap();
}

/// adjust/expire rows have no sale binding (NULL sale_id). SQLite unique
/// indexes treat NULLs as distinct, so multiple sale-less rows for the
/// same account must stay insertable — the projection index must not
/// over-constrain them.
#[test]
fn sale_less_transaction_rows_are_not_projection_constrained() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    let account = store(&conn)
        .get_or_create_loyalty_account("cust-1")
        .unwrap();

    for i in 0..2 {
        let id = format!("txn-adjust-{i}");
        conn.execute(
            "INSERT INTO loyalty_transactions (id, account_id, sale_id, points, txn_type, description, created_at)
             VALUES (?1, ?2, NULL, -10, 'adjust', 'manual adjustment', '2025-01-01T00:00:00.000Z')",
            params![id, account.id],
        )
        .unwrap_or_else(|e| panic!("sale-less adjust row {i} must insert: {e}"));
    }
}

// ── LOY-06: finalize_sale awards loyalty points atomically ─────────────

fn seed_pending_sale(
    conn: &Connection,
    id: &str,
    customer_id: Option<&str>,
    total_minor: i64,
    base_total_minor: Option<i64>,
) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor,
                            base_total_minor)
         VALUES (?1, ?2, 'USD', 0, 'pending', ?3, '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z', ?2, 0, ?4)",
        params![id, total_minor, customer_id, base_total_minor],
    )
    .unwrap();
}

fn earn_points_for(conn: &Connection, sale_id: &str) -> Option<i64> {
    conn.query_row(
        "SELECT points FROM loyalty_transactions WHERE sale_id = ?1 AND txn_type = 'earn'",
        params![sale_id],
        |r| r.get(0),
    )
    .ok()
}

#[test]
fn finalize_sale_awards_points_to_customer_sale() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_pending_sale(&conn, "sale-1", Some("cust-1"), 700, None);

    store(&conn).finalize_sale("sale-1").unwrap();

    // Bronze default: points_per_unit = 10, multiplier 1.0 → 700*10/100 = 70.
    assert_eq!(
        earn_points_for(&conn, "sale-1"),
        Some(70),
        "finalizing a customer sale must award tier points"
    );
    let projected: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        projected, 70,
        "customers.loyalty_points projection must update"
    );
}

#[test]
fn finalize_sale_awards_on_base_total_when_converted() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    // Multi-currency charge: customer paid 115500 IDR-minor for a 700
    // USD-minor sale. Points must follow the BASE total, not the charge
    // amount — otherwise the charge currency silently multiplies rewards.
    seed_pending_sale(&conn, "sale-1", Some("cust-1"), 115_500, Some(700));

    store(&conn).finalize_sale("sale-1").unwrap();

    assert_eq!(
        earn_points_for(&conn, "sale-1"),
        Some(70),
        "earn must use base_total_minor when present (currency-naive formula guard)"
    );
}

#[test]
fn finalize_sale_without_customer_awards_nothing() {
    let conn = fresh();
    seed_pending_sale(&conn, "sale-1", None, 700, None);

    store(&conn).finalize_sale("sale-1").unwrap();

    assert_eq!(earn_points_for(&conn, "sale-1"), None);
}

#[test]
fn finalize_sale_zero_total_completes_without_award() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_pending_sale(&conn, "sale-1", Some("cust-1"), 0, None);

    store(&conn).finalize_sale("sale-1").unwrap();

    // Too-small-to-earn is expected, not an error: the sale must still be
    // completed and no ledger row written.
    let status: String = conn
        .query_row("SELECT status FROM sales WHERE id = 'sale-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(status, "completed");
    assert_eq!(earn_points_for(&conn, "sale-1"), None);
}

#[test]
fn finalize_replay_awards_once() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_pending_sale(&conn, "sale-1", Some("cust-1"), 700, None);

    let s = store(&conn);
    s.finalize_sale("sale-1").unwrap();
    s.finalize_sale("sale-1").unwrap();

    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_transactions WHERE sale_id = 'sale-1' AND txn_type = 'earn'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "replayed finalize must not double-award");
}

// ── LOY-03: proportional refund reversal ───────────────────────
//
// LOY-06 made completion award points atomically; refunds must
// claw back their proportional share in the same DB tx, or every
// refund silently leaks points.

fn acct_state(conn: &Connection, customer_id: &str) -> (i64, i64, String) {
    conn.query_row(
        "SELECT points, lifetime_points, COALESCE(tier_id, '')
         FROM loyalty_accounts WHERE customer_id = ?1",
        params![customer_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn seed_earned_sale(conn: &Connection, sale_total: i64) {
    seed_customer(conn, "cust-1", "Alice");
    seed_sale_for_customer(conn, "sale-1", Some("cust-1"), sale_total);
    store(conn)
        .earn_points("cust-1", "sale-1", sale_total)
        .unwrap();
}

#[test]
fn refund_reversal_deducts_proportionally() {
    let conn = fresh();
    // Bronze: 10 pts / 100 minor → 10000 earns 1000.
    seed_earned_sale(&conn, 10000);
    let txn = reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000)
        .unwrap()
        .expect("30% refund reverses 30% of the award");
    assert_eq!(txn.points, -300);
    assert_eq!(txn.txn_type, "refund_reversal");
    assert_eq!(acct_state(&conn, "cust-1").0, 700);
    assert_eq!(acct_state(&conn, "cust-1").1, 700);
    let projection: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projection, 700);
}

#[test]
fn refund_reversal_is_idempotent_per_refund() {
    let conn = fresh();
    seed_earned_sale(&conn, 10000);
    assert!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000)
            .unwrap()
            .is_some()
    );
    // Replay of the SAME refund id (retry after a crash) must not deduct twice.
    assert!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000)
            .unwrap()
            .is_none()
    );
    assert_eq!(acct_state(&conn, "cust-1").0, 700);
}

#[test]
fn refund_reversal_cumulative_capped_at_award() {
    let conn = fresh();
    seed_earned_sale(&conn, 10000); // 1000 pts awarded
    // Production callers record the refund row first; the cumulative
    // rounding reads SUM(refunds), so the fixture does the same.
    let record = |id: &str, amount: i64| {
        conn.execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at) \
             VALUES (?1, 'sale-1', ?2, 'USD', 'r', '', 'user-1', '2026-01-01T00:00:00.000Z')",
            params![id, amount],
        )
        .unwrap();
    };
    record("ref-1", 6000);
    let t1 = reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 6000, 10000)
        .unwrap()
        .unwrap();
    assert_eq!(t1.points, -600);
    // Second 60% refund: only 400 headroom remains under the award.
    record("ref-2", 6000);
    let t2 = reverse_loyalty_on_refund(&conn, "sale-1", "ref-2", 6000, 10000)
        .unwrap()
        .unwrap();
    assert_eq!(t2.points, -400);
    // Nothing left to reverse.
    record("ref-3", 1000);
    assert!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-3", 1000, 10000)
            .unwrap()
            .is_none()
    );
    assert_eq!(acct_state(&conn, "cust-1").0, 0);
}

#[test]
fn refund_reversal_without_earn_is_noop() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 10000);
    // Legacy sale that never earned (LOY-06 rollout boundary).
    assert!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 5000, 10000)
            .unwrap()
            .is_none()
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn refund_reversal_floors_balance_at_zero() {
    let conn = fresh();
    seed_earned_sale(&conn, 10000); // 1000 pts
    // Customer spent points meanwhile: balance 200, lifetime 1000.
    conn.execute(
        "UPDATE loyalty_accounts SET points = 200 WHERE customer_id = 'cust-1'",
        [],
    )
    .unwrap();
    let txn = reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 10000, 10000)
        .unwrap()
        .unwrap();
    assert_eq!(txn.points, -1000, "ledger records the full reversal");
    let (points, lifetime, _) = acct_state(&conn, "cust-1");
    assert_eq!(points, 0, "balance floors at zero, never negative");
    assert_eq!(lifetime, 0);
}

#[test]
fn refund_reversal_demotes_tier_when_lifetime_drops() {
    let conn = fresh();
    seed_earned_sale(&conn, 10000); // lifetime 1000 → Gold (min 500)
    assert_eq!(acct_state(&conn, "cust-1").2, "tier-gold");
    reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 10000, 10000).unwrap();
    assert_eq!(
        acct_state(&conn, "cust-1").2,
        "tier-bronze",
        "lifetime back to 0 → tier recomputed down"
    );
}

// ── LOYALTY-01: fixed-point multiplier, exact points ──────────────────

#[test]
fn compute_points_exact_half_up_boundaries() {
    // The $22.50 case: 22.5 × 1.4 = 31.5 exact → 32. The old float path
    // computed 31.499999999999996 → 31 (scan-verified: 585 such bases ≤ 2M
    // for multiplier 1.4, all rounding DOWNWARD).
    assert_eq!(compute_points(2250, 1_400_000), 32);
    // Further scan-verified flip bases: exact 59.5 → 60, exact 115.5 → 116.
    assert_eq!(compute_points(4250, 1_400_000), 60);
    assert_eq!(compute_points(8250, 1_400_000), 116);
    // base=250: exact 3.5 → 4. (The old float happened to be right here —
    // the product snapped back to exactly 3.5 — pin it so it stays right.)
    assert_eq!(compute_points(250, 1_400_000), 4);
    // The pre-existing $1.55 boundary (155 × 10 = 1550; 15.5 → 16).
    assert_eq!(compute_points(1550, 1_000_000), 16);
    // Non-boundary rounding: 123.45 → 123, 123.5 → 124, 123.6 → 124.
    assert_eq!(compute_points(12345, 1_000_000), 123);
    assert_eq!(compute_points(12350, 1_000_000), 124);
    assert_eq!(compute_points(12360, 1_000_000), 124);
    // 1.25× (seeded Silver): 4.4 × 1.25 = 5.5 → 6.
    assert_eq!(compute_points(440, 1_250_000), 6);
    // Zero and identity.
    assert_eq!(compute_points(0, 1_400_000), 0);
    assert_eq!(compute_points(99, 1_000_000), 1); // 0.99 → 1
    assert_eq!(compute_points(49, 1_000_000), 0); // 0.49 → 0
}

#[test]
fn compute_points_extremes_do_not_overflow() {
    // i128 intermediate: i64::MAX × 1.0 stays in i64 range.
    assert_eq!(compute_points(i64::MAX, 1_000_000), i64::MAX / 100);
    // Absurd multiplier: result saturates instead of wrapping.
    assert_eq!(compute_points(i64::MAX, i64::MAX), i64::MAX);
    // Negative base (defensive — sale totals are non-negative): half-up
    // toward +∞, the house convention. -3.5 → -3.
    assert_eq!(compute_points(-250, 1_400_000), -3);
}

#[test]
fn earn_points_22_50_at_1_4x_tier_earns_32() {
    // The real-world repro, end to end through the DB path: Gold-style
    // tier "1 point per dollar, 1.4× bonus", $22.50 sale.
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 2250);
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();
    s.update_tier("tier-bronze", "Bronze", 0, 1, 1_400_000, "#cd7f32")
        .unwrap();
    let txn = s.earn_points("cust-1", "sale-1", 2250).unwrap();
    assert_eq!(
        txn.points, 32,
        "22.5 × 1.4 = 31.5 → half-up 32; the old f64 path earned 31"
    );
}

#[test]
fn a_db_failure_in_the_tier_formula_probe_is_not_a_silent_default_rate() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();

    // Force a REAL fault in the tier-formula probe. Under the old
    // `.ok()` the failure collapsed to `None`, and `None` was answered with
    // the hardcoded `unwrap_or((10, 1_000_000))` -- a rate the operator never
    // configured, on the ladder whose whole purpose is that the tier decides
    // the rate. A silent wrong rate is worse than a loud failure: the sale IS
    // awarded, and the mistake is only discoverable by reconciling points.
    //
    // The fault is injected by renaming ONLY the column the probe reads: a
    // whole-table rename would also break the later tier-recompute subquery
    // (`UPDATE loyalty_accounts ... SELECT id FROM loyalty_tiers`) and the
    // function would fail for the wrong reason -- a test that passes without
    // pinning the probe at all.
    conn.execute_batch(
        "ALTER TABLE loyalty_tiers RENAME COLUMN earn_multiplier_millionths TO earn_multiplier_millionths_hidden;",
    )
    .unwrap();

    let err = s
        .earn_points("cust-1", "sale-1", 1000)
        .expect_err("a DB failure must not award at a hardcoded default rate");
    assert!(
        matches!(err, CoreError::Db(_)),
        "the tier-formula probe must surface the DB fault, got {err:?}"
    );
}

#[test]
fn a_db_failure_in_the_customer_probe_is_not_reported_as_not_found() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let s = store(&conn);

    // Same forced-fault idiom. `.unwrap_or(false)` made "the customers table
    // could not be queried" answer `NotFound` -- "this customer does not
    // exist" while the row was present and the database was failing.
    conn.execute_batch("ALTER TABLE customers RENAME TO customers_hidden;")
        .unwrap();

    // Both doors carry the same probe.
    let earn_err = s
        .earn_points("cust-1", "sale-1", 1000)
        .expect_err("a DB failure must not read as 'no such customer'");
    assert!(
        matches!(earn_err, CoreError::Db(_)),
        "earn_points: the customer probe must surface the DB fault, got {earn_err:?}"
    );
    let goc_err = s
        .get_or_create_loyalty_account("cust-1")
        .expect_err("a DB failure must not read as 'no such customer'");
    assert!(
        matches!(goc_err, CoreError::Db(_)),
        "get_or_create_loyalty_account: the customer probe must surface the DB fault, got {goc_err:?}"
    );
}

#[test]
fn reverse_loyalty_on_refund_propagates_db_error_when_reading_earn_row() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-1").unwrap();
    let txn = s.earn_points("cust-1", "sale-1", 1000).unwrap();
    assert!(txn.points > 0);

    // Corrupt the points column in loyalty_transactions with a blob to trip FromSqlConversionFailure
    conn.execute(
        "UPDATE loyalty_transactions SET points = X'FFFF' WHERE id = ?1",
        params![txn.id],
    )
    .unwrap();

    let err = reverse_loyalty_on_refund(&conn, "sale-1", "refund-1", 1000, 1000)
        .expect_err("database error reading earn transaction must propagate, not return Ok(None)");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

/// The replay key `(account, sale, 'redeem')` is single-use: the partial
/// unique index makes a second INSERT impossible, yet the pre-INSERT lookup
/// used to return the earlier transaction whatever amount the caller asked
/// for. A retry asking for 300 after 200 points had been burned got `Ok`
/// with the 200-point transaction — the redemption the caller requested never
/// happened and nothing said so. Same defect class as
/// `GIFT-CARD-REDEEM-AMOUNT-REPLAY-01` (fixed the same day on the gift-card
/// path); this pins the loyalty twin so the two value-loss paths refuse
/// alike. An EXACT replay must stay idempotent — it is the retry the guard
/// exists to make safe.
#[test]
fn a_second_redemption_of_a_different_amount_on_the_same_sale_is_refused() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-redeem", Some("cust-1"), 1000);
    store(&conn)
        .earn_points("cust-1", "sale-earn", 5000)
        .unwrap();

    let first = store(&conn)
        .redeem_points("cust-1", 200, "sale-redeem")
        .unwrap();
    assert_eq!(first.1, 200);

    let err = store(&conn)
        .redeem_points("cust-1", 300, "sale-redeem")
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "points", "the conflict names the requested amount");
            assert!(
                message.contains("already redeemed 200"),
                "message must name the existing amount: {message}"
            );
            assert!(
                message.contains("300"),
                "message must name the requested amount: {message}"
            );
        }
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(
        store(&conn)
            .get_loyalty_account("cust-1")
            .unwrap()
            .unwrap()
            .account
            .points,
        300,
        "the refused replay must not burn points"
    );

    // An exact replay is still idempotent: same transaction, same discount.
    let retry = store(&conn)
        .redeem_points("cust-1", 200, "sale-redeem")
        .unwrap();
    assert_eq!(retry.0.id, first.0.id);
    assert_eq!(retry.1, 200);
}

#[test]
fn earn_points_believes_the_sale_row_not_the_caller_total() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_customer(&conn, "cust-2", "Bob");
    seed_sale_for_customer(&conn, "sale-cheap", Some("cust-1"), 100);
    seed_sale_for_customer(&conn, "sale-big", Some("cust-1"), 100_000);
    seed_sale_for_customer(&conn, "sale-pending", Some("cust-1"), 500);
    seed_sale_for_customer(&conn, "sale-other", Some("cust-2"), 500);
    conn.execute(
        "UPDATE sales SET status = 'pending' WHERE id = 'sale-pending'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    // A caller naming a 1.00 sale while passing 100_000 used to earn 10,000
    // redeemable points (measured 2026-12-22, EAR-01) because the total was
    // taken from the caller. The sale row is the only accepted basis.
    let err = s.earn_points("cust-1", "sale-cheap", 100_000).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "total_minor");
            assert!(
                message.contains("100000") && message.contains("100"),
                "{message}"
            );
        }
        other => panic!("expected a Validation error, got {other:?}"),
    }
    let points_after_refusal = s
        .get_loyalty_account("cust-1")
        .unwrap()
        .map_or(0, |details| details.account.points);
    assert_eq!(
        points_after_refusal, 0,
        "the refused mint must not credit points"
    );

    // A completed sale with a matching total still earns.
    let txn = s.earn_points("cust-1", "sale-cheap", 100).unwrap();
    assert_eq!(txn.points, 10);

    // An unknown sale is NotFound, a pending sale is refused, and another
    // customer's sale is refused — the three ways the row can disagree.
    assert!(matches!(
        s.earn_points("cust-1", "sale-missing", 500),
        Err(CoreError::NotFound { entity, .. }) if entity == "sale"
    ));
    assert!(matches!(
        s.earn_points("cust-1", "sale-pending", 500),
        Err(CoreError::Validation { field, .. }) if field == "sale_id"
    ));
    assert!(matches!(
        s.earn_points("cust-1", "sale-other", 500),
        Err(CoreError::Validation { field, .. }) if field == "customer_id"
    ));

    // And the big sale is not redeemable for more than its own total once
    // minted correctly: 100_000 total earns 10_000 points.
    let big = s.earn_points("cust-1", "sale-big", 100_000).unwrap();
    assert_eq!(big.points, 10_000);
}

/// A reversal is TWO writes: the ledger row (the replay token) and the
/// account update (the effect). The refund path treats a reversal failure as
/// non-fatal and commits the surrounding transaction, so a token written
/// before a failed effect survived the failure — the ledger claimed the points
/// back, the balance did not move, and the deterministic
/// `loyalty-reversal-{refund_id}` id then swallowed every retry as a replay
/// (measured 2026-12-22, LOYALTY-REVERSAL-ORPHAN-TOKEN-01). A savepoint makes
/// the pair atomic inside the caller's transaction: no effect → no token, and
/// a repaired retry still applies.
#[test]
fn a_failed_reversal_leaves_no_token_and_does_not_poison_the_retry() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    store(&conn).earn_points("cust-1", "sale-1", 1000).unwrap();
    conn.execute(
        "CREATE TRIGGER boom BEFORE UPDATE ON loyalty_accounts BEGIN SELECT RAISE(ABORT, 'boom'); END",
        [],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let failed =
        super::super::loyalty::reverse_loyalty_on_refund(&tx, "sale-1", "refund-1", 1000, 1000);
    assert!(
        failed.is_err(),
        "the aborted update must surface as an error"
    );
    tx.commit().unwrap();

    let tokens: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_transactions WHERE txn_type = 'refund_reversal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tokens, 0, "no effect must mean no replay token");
    assert_eq!(
        store(&conn)
            .get_loyalty_account("cust-1")
            .unwrap()
            .unwrap()
            .account
            .points,
        100,
        "the balance is untouched by the failed reversal"
    );

    // The retry after the blocker clears is NOT eaten as a replay.
    conn.execute("DROP TRIGGER boom", []).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let applied =
        super::super::loyalty::reverse_loyalty_on_refund(&tx, "sale-1", "refund-1", 1000, 1000)
            .unwrap();
    tx.commit().unwrap();
    assert!(applied.is_some(), "the repaired reversal must apply");
    assert_eq!(
        store(&conn)
            .get_loyalty_account("cust-1")
            .unwrap()
            .unwrap()
            .account
            .points,
        0,
        "the reversal deducted the award"
    );

    // A genuine replay of the same refund id still returns Ok(None).
    let tx = conn.unchecked_transaction().unwrap();
    let replay =
        super::super::loyalty::reverse_loyalty_on_refund(&tx, "sale-1", "refund-1", 1000, 1000)
            .unwrap();
    tx.commit().unwrap();
    assert!(replay.is_none(), "an exact replay must not deduct twice");
}

/// Both settle a captured pending sale; only the checkout door logged
/// `sale.completed`. A finalize that stays silent makes the audit trail depend
/// on which door happened to settle the sale.
#[test]
fn finalize_sale_records_sale_completed_once() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_pending_sale(&conn, "sale-1", Some("cust-1"), 700, None);
    let s = store(&conn);

    s.finalize_sale("sale-1").unwrap();
    let (details, count): (String, i64) = conn
        .query_row(
            "SELECT details,
                    (SELECT COUNT(*) FROM audit_log
                      WHERE action = 'sale.completed' AND target_id = 'sale-1')
             FROM audit_log
             WHERE action = 'sale.completed' AND target_id = 'sale-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("finalizing a pending sale must leave a sale.completed row");
    assert_eq!(count, 1);
    assert!(details.contains("\"path\":\"finalize\""), "got {details}");
    assert!(details.contains("\"total_minor\":700"), "got {details}");

    // Idempotent: a second finalize changes nothing and must not add a row.
    s.finalize_sale("sale-1").unwrap();
    let after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log
             WHERE action = 'sale.completed' AND target_id = 'sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after, 1, "a retry must not duplicate the audit row");
}

#[test]
fn a_tier_read_fault_is_not_reported_as_a_missing_tier() {
    // LOYALTY-READ-FAULT-AS-NOTFOUND-01. `update_tier` probed the tier with
    // `.unwrap_or(false)` on the raw `query_row`, so EVERY error — a missing
    // table, a renamed column, a corrupt file — became "tier not found".
    // `NotFound` is `CoreErrorKind::NotFound` on the wire, and a client that
    // reads it as "gone" may recreate the row, masking storage breakage behind
    // a successful-looking repair. Its two siblings in this module already draw
    // the line correctly with `.optional()?` (loyalty.rs:137, :698): only
    // `QueryReturnedNoRows` means absence.
    let conn = migrations::fresh_db();
    // The baseline seeds `tier-bronze`; the probe below only needs it to exist.
    let store = Store::new(&conn);
    conn.execute_batch("ALTER TABLE loyalty_tiers RENAME TO loyalty_tiers_moved;")
        .unwrap();

    match store.update_tier("tier-bronze", "Bronze", 0, 10, 1_000_000, "#000") {
        Err(CoreError::Db(_)) => {}
        Err(other) => panic!("a read fault must stay a storage error, got {other:?}"),
        Ok(tier) => panic!("a read fault must not succeed: {tier:?}"),
    }
}

#[test]
fn refund_reversal_rounds_cumulatively_so_a_full_refund_reverses_exactly() {
    // MONEY-COMPOSITION-01: per-refund half-up rounding undershoots.
    // Award 3 points on a 30-minor sale; refunds of 3 + 3 + 24 are the
    // whole sale, but round(3*3/30)=0, round(3*3/30)=0 and
    // round(3*24/30)=2 reverse only 2 of the 3 points. Rounding the
    // CUMULATIVE refunded share and deducting the delta reverses 0+1+2.
    let conn = fresh();
    seed_earned_sale(&conn, 30);
    assert_eq!(acct_state(&conn, "cust-1").0, 3);
    for (id, amount) in [("ref-a", 3), ("ref-b", 3), ("ref-c", 24)] {
        conn.execute(
            "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at) \
             VALUES (?1, 'sale-1', ?2, 'USD', 'r', '', 'user-1', '2026-01-01T00:00:00.000Z')",
            params![id, amount],
        )
        .unwrap();
        reverse_loyalty_on_refund(&conn, "sale-1", id, amount, 30).unwrap();
    }
    assert_eq!(
        acct_state(&conn, "cust-1").0,
        0,
        "a full refund in pieces must reverse the whole award"
    );
    assert_eq!(acct_state(&conn, "cust-1").1, 0);
}

// ── Wave-2 coverage: loyalty boundaries, refusals and fault paths ──

fn wave2_txn_count(conn: &Connection, txn_type: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM loyalty_transactions WHERE txn_type = ?1",
        params![txn_type],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn tier_boundaries_missing_account_and_null_tier_details() {
    let conn = fresh();
    let s = store(&conn);
    // No account yet is absence, not an error.
    assert!(s.get_loyalty_account("cust-none").unwrap().is_none());

    // Crossing the Silver threshold exactly: 99 lifetime points is one
    // short, the next single point lands on the boundary and promotes.
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-99", Some("cust-1"), 990);
    seed_sale_for_customer(&conn, "sale-1pt", Some("cust-1"), 10);
    assert_eq!(s.earn_points("cust-1", "sale-99", 990).unwrap().points, 99);
    let below = s.get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(below.account.tier_id.as_deref(), Some("tier-bronze"));
    assert_eq!(
        below.next_tier.as_ref().map(|t| t.id.as_str()),
        Some("tier-silver")
    );
    assert_eq!(below.points_to_next_tier, 1);
    assert_eq!(s.earn_points("cust-1", "sale-1pt", 10).unwrap().points, 1);
    let at = s.get_loyalty_account("cust-1").unwrap().unwrap();
    assert_eq!(at.account.lifetime_points, 100);
    assert_eq!(at.account.tier_id.as_deref(), Some("tier-silver"));
    assert_eq!(
        at.next_tier.as_ref().map(|t| t.id.as_str()),
        Some("tier-gold")
    );
    assert_eq!(at.points_to_next_tier, 400);

    // A NULL tier (legacy/imported row) above the top threshold: no tier,
    // no next tier, and zero points to a next tier that does not exist —
    // in both the single-account and list views.
    seed_customer(&conn, "cust-top", "Top");
    s.get_or_create_loyalty_account("cust-top").unwrap();
    conn.execute(
        "UPDATE loyalty_accounts SET tier_id = NULL, points = 10, \
         lifetime_points = 2500 WHERE customer_id = 'cust-top'",
        [],
    )
    .unwrap();
    let top = s.get_loyalty_account("cust-top").unwrap().unwrap();
    assert!(top.tier.is_none());
    assert!(top.next_tier.is_none());
    assert_eq!(top.points_to_next_tier, 0);
    let listed = s.list_loyalty_accounts().unwrap();
    let listed_top = listed
        .iter()
        .find(|d| d.account.customer_id == "cust-top")
        .unwrap();
    assert!(listed_top.tier.is_none());
    assert!(listed_top.next_tier.is_none());
    assert_eq!(listed_top.points_to_next_tier, 0);
    // Lifetime ordering puts the 2500-point account first.
    assert_eq!(listed[0].account.customer_id, "cust-top");
}

#[test]
fn redeem_refusals_leave_balance_and_ledger_unchanged() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
    seed_sale_for_customer(&conn, "sale-pending", Some("cust-1"), 500);
    seed_sale_for_customer(&conn, "sale-negative", Some("cust-1"), -500);
    seed_sale_for_customer(&conn, "sale-exact", Some("cust-1"), 500);
    conn.execute(
        "UPDATE sales SET status = 'pending' WHERE id = 'sale-pending'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    s.earn_points("cust-1", "sale-earn", 5000).unwrap(); // 500 points

    assert!(matches!(
        s.redeem_points("cust-1", 100, "sale-missing"),
        Err(CoreError::NotFound { entity, .. }) if entity == "sale"
    ));
    assert!(matches!(
        s.redeem_points("cust-1", 100, "sale-pending"),
        Err(CoreError::Validation { field, .. }) if field == "sale_id"
    ));
    assert!(matches!(
        s.redeem_points("cust-1", 100, "sale-negative"),
        Err(CoreError::Validation { field, .. }) if field == "sale_id"
    ));
    // Every refusal above is side-effect free: balance, projection and
    // ledger are exactly as the earn left them.
    assert_eq!(acct_state(&conn, "cust-1").0, 500);
    assert_eq!(wave2_txn_count(&conn, "redeem"), 0);
    let projection: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projection, 500);

    // The exact boundary is allowed: discount == sale total, in minor
    // units, draining the balance to zero.
    let (txn, discount_minor) = s.redeem_points("cust-1", 500, "sale-exact").unwrap();
    assert_eq!(discount_minor, 500);
    assert_eq!(txn.points, -500);
    assert_eq!(acct_state(&conn, "cust-1").0, 0);
}

#[test]
fn earn_fallback_rate_for_null_and_dangling_tier_and_unknown_customer() {
    let conn = fresh();
    let s = store(&conn);
    for (cust, sale) in [("cust-null", "sale-null"), ("cust-ghost", "sale-ghost")] {
        seed_customer(&conn, cust, cust);
        seed_sale_for_customer(&conn, sale, Some(cust), 1000);
        s.get_or_create_loyalty_account(cust).unwrap();
    }
    conn.execute(
        "UPDATE loyalty_accounts SET tier_id = NULL WHERE customer_id = 'cust-null'",
        [],
    )
    .unwrap();
    // A dangling tier id can only arrive via an import that bypassed FK
    // enforcement; simulate exactly that, then restore enforcement.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "UPDATE loyalty_accounts SET tier_id = 'tier-ghost' WHERE customer_id = 'cust-ghost'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();

    // Both fall back to the documented default rate (10 per unit, 1.0x):
    // a 1000-minor sale earns 100 points, never a tier rate nobody set.
    assert_eq!(
        s.earn_points("cust-null", "sale-null", 1000)
            .unwrap()
            .points,
        100
    );
    assert_eq!(
        s.earn_points("cust-ghost", "sale-ghost", 1000)
            .unwrap()
            .points,
        100
    );

    // The connection-bound core refuses an unknown customer and creates
    // no account for them.
    assert!(matches!(
        earn_points_with_conn(&conn, "cust-absent", "sale-x", 1000),
        Err(CoreError::NotFound { entity, .. }) if entity == "customer"
    ));
    let accounts: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_accounts WHERE customer_id = 'cust-absent'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(accounts, 0);
}

#[test]
fn compute_points_negative_overflow_saturates_down_not_up() {
    // Saturation must keep the sign: a hugely negative product saturating
    // to i64::MAX would turn a negative earn basis into the largest
    // possible award (earn_points_with_conn only refuses points <= 0).
    assert_eq!(compute_points(i64::MIN, i64::MAX), i64::MIN);
    assert_eq!(compute_points(i64::MAX, -i64::MAX), i64::MIN);
    assert_eq!(compute_points(-1000, 1_000_000), -10);
    // Points-to-minor is 1:1, so the largest balance converts exactly.
    let conn = fresh();
    assert_eq!(store(&conn).get_points_value(i64::MAX).unwrap(), i64::MAX);
}

#[test]
fn corrupt_loyalty_rows_surface_as_db_errors_without_side_effects() {
    // Account row with a blob where points belong.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        store(&conn)
            .get_or_create_loyalty_account("cust-1")
            .unwrap();
        conn.execute(
            "UPDATE loyalty_accounts SET points = X'FFFF' WHERE customer_id = 'cust-1'",
            [],
        )
        .unwrap();
        assert!(matches!(
            store(&conn).get_loyalty_account("cust-1"),
            Err(CoreError::Db(_))
        ));
        assert!(matches!(
            store(&conn).list_loyalty_accounts(),
            Err(CoreError::Db(_))
        ));
    }
    // Earn ledger row corrupt: a replayed earn must fail loudly, not
    // re-award or report the sale as unrewarded.
    {
        let conn = fresh();
        seed_earned_sale(&conn, 1000); // 100 points
        conn.execute(
            "UPDATE loyalty_transactions SET points = X'FFFF' WHERE txn_type = 'earn'",
            [],
        )
        .unwrap();
        assert!(matches!(
            store(&conn).earn_points("cust-1", "sale-1", 1000),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 100);
        assert_eq!(wave2_txn_count(&conn, "earn"), 1);
    }
    // Redeem ledger row corrupt: the idempotency lookup must not read it
    // as "no prior redemption" and burn the points a second time.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
        seed_sale_for_customer(&conn, "sale-redeem", Some("cust-1"), 1000);
        let s = store(&conn);
        s.earn_points("cust-1", "sale-earn", 5000).unwrap();
        s.redeem_points("cust-1", 200, "sale-redeem").unwrap();
        conn.execute(
            "UPDATE loyalty_transactions SET points = X'FFFF' WHERE txn_type = 'redeem'",
            [],
        )
        .unwrap();
        assert!(matches!(
            s.redeem_points("cust-1", 200, "sale-redeem"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 300);
    }
    // Sale row corrupt on both doors: a storage fault, not NotFound and
    // not a validation refusal.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
        store(&conn)
            .get_or_create_loyalty_account("cust-1")
            .unwrap();
        conn.execute(
            "UPDATE sales SET total_minor = X'FFFF' WHERE id = 'sale-1'",
            [],
        )
        .unwrap();
        assert!(matches!(
            store(&conn).earn_points("cust-1", "sale-1", 1000),
            Err(CoreError::Db(_))
        ));
        assert!(matches!(
            store(&conn).redeem_points("cust-1", 10, "sale-1"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 0);
        assert_eq!(wave2_txn_count(&conn, "earn"), 0);
        assert_eq!(wave2_txn_count(&conn, "redeem"), 0);
    }
}

#[test]
fn earn_insert_fault_and_constraint_race_roll_back() {
    // Generic insert fault: the wrapper transaction rolls the whole earn
    // back (account creation included) and a retry succeeds cleanly.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
        conn.execute_batch(
            "CREATE TRIGGER boom_earn BEFORE INSERT ON loyalty_transactions \
             WHEN NEW.txn_type = 'earn' \
             BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        )
        .unwrap();
        assert!(matches!(
            store(&conn).earn_points("cust-1", "sale-1", 1000),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_txn_count(&conn, "earn"), 0);
        conn.execute_batch("DROP TRIGGER boom_earn;").unwrap();
        assert_eq!(
            store(&conn)
                .earn_points("cust-1", "sale-1", 1000)
                .unwrap()
                .points,
            100
        );
        assert_eq!(acct_state(&conn, "cust-1").0, 100);
    }
    // Constraint race: a winning earn row for the same (account, sale)
    // appears between the replay check and the insert. On this
    // connection the winner is part of the failed statement and rolls
    // back with it, so there is no visible winner to return: the fault
    // surfaces as Db, nothing is awarded, and a retry succeeds. (A
    // winner committed by another connection is returned instead —
    // that branch needs two connections to observe.)
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
        conn.execute_batch(
            "CREATE TRIGGER winner_earn BEFORE INSERT ON loyalty_transactions \
             WHEN NEW.txn_type = 'earn' \
             BEGIN \
               INSERT INTO loyalty_transactions \
                 (id, account_id, sale_id, points, txn_type, description, created_at) \
               VALUES ('txn-winner', NEW.account_id, NEW.sale_id, 100, 'earn', \
                       'winning row', NEW.created_at); \
             END;",
        )
        .unwrap();
        assert!(matches!(
            store(&conn).earn_points("cust-1", "sale-1", 1000),
            Err(CoreError::Db(_))
        ));
        assert_eq!(wave2_txn_count(&conn, "earn"), 0);
        conn.execute_batch("DROP TRIGGER winner_earn;").unwrap();
        assert_eq!(
            store(&conn)
                .earn_points("cust-1", "sale-1", 1000)
                .unwrap()
                .points,
            100
        );
        assert_eq!(wave2_txn_count(&conn, "earn"), 1);
    }
}

#[test]
fn redeem_constraint_and_balance_races_roll_back_cleanly() {
    // A redeem row appearing mid-insert trips the unique projection
    // index; because that row is inside this transaction it rolls back
    // with it, so there is no visible winner to return and the fault
    // must surface as Db — never as a phantom successful redemption.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
        seed_sale_for_customer(&conn, "sale-redeem", Some("cust-1"), 1000);
        let s = store(&conn);
        s.earn_points("cust-1", "sale-earn", 5000).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER winner_redeem BEFORE INSERT ON loyalty_transactions \
             WHEN NEW.txn_type = 'redeem' \
             BEGIN \
               INSERT INTO loyalty_transactions \
                 (id, account_id, sale_id, points, txn_type, description, created_at) \
               VALUES ('txn-winner', NEW.account_id, NEW.sale_id, -200, 'redeem', \
                       'winning row', NEW.created_at); \
             END;",
        )
        .unwrap();
        assert!(matches!(
            s.redeem_points("cust-1", 200, "sale-redeem"),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 500);
        assert_eq!(wave2_txn_count(&conn, "redeem"), 0);
        conn.execute_batch("DROP TRIGGER winner_redeem;").unwrap();
        assert_eq!(
            s.redeem_points("cust-1", 200, "sale-redeem").unwrap().1,
            200
        );
        assert_eq!(acct_state(&conn, "cust-1").0, 300);
    }
    // Balance drained between the pre-check and the guarded UPDATE: the
    // UPDATE matches no row, the redemption is refused as insufficient,
    // and the rollback restores both balance and ledger.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        seed_sale_for_customer(&conn, "sale-earn", Some("cust-1"), 5000);
        seed_sale_for_customer(&conn, "sale-redeem", Some("cust-1"), 1000);
        let s = store(&conn);
        s.earn_points("cust-1", "sale-earn", 5000).unwrap();
        conn.execute_batch(
            "CREATE TRIGGER drain BEFORE INSERT ON loyalty_transactions \
             WHEN NEW.txn_type = 'redeem' \
             BEGIN UPDATE loyalty_accounts SET points = 0; END;",
        )
        .unwrap();
        assert!(matches!(
            s.redeem_points("cust-1", 200, "sale-redeem"),
            Err(CoreError::Validation { field, .. }) if field == "points"
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 500);
        assert_eq!(wave2_txn_count(&conn, "redeem"), 0);
    }
}

#[test]
fn reversal_faults_leave_no_token_and_retry_applies() {
    // Insert fault, projection fault, and a replay token appearing
    // mid-insert: each must leave balance and ledger untouched so the
    // same refund can be retried once the fault clears.
    for trigger in [
        "CREATE TRIGGER boom_rev BEFORE INSERT ON loyalty_transactions \
         WHEN NEW.txn_type = 'refund_reversal' \
         BEGIN SELECT RAISE(ABORT, 'boom'); END;",
        "CREATE TRIGGER boom_rev BEFORE UPDATE ON customers \
         BEGIN SELECT RAISE(ABORT, 'boom'); END;",
    ] {
        let conn = fresh();
        seed_earned_sale(&conn, 10000); // 1000 points
        conn.execute_batch(trigger).unwrap();
        assert!(matches!(
            reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 1000);
        assert_eq!(wave2_txn_count(&conn, "refund_reversal"), 0);
        conn.execute_batch("DROP TRIGGER boom_rev;").unwrap();
        let txn = reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000)
            .unwrap()
            .unwrap();
        assert_eq!(txn.points, -300);
        assert_eq!(acct_state(&conn, "cust-1").0, 700);
    }
    // The deterministic token row appears between the checks and the
    // insert. On this connection it is part of the failed statement
    // and rolls back with it, so the replay probe finds no token and
    // the constraint surfaces as Db — with no deduction and no token
    // left behind, so a later genuine call still applies. (A token
    // committed by another connection reads as a replay: Ok(None).)
    let conn = fresh();
    seed_earned_sale(&conn, 10000);
    conn.execute_batch(
        "CREATE TRIGGER replay_rev BEFORE INSERT ON loyalty_transactions \
         WHEN NEW.txn_type = 'refund_reversal' \
         BEGIN \
           INSERT INTO loyalty_transactions \
             (id, account_id, sale_id, points, txn_type, description, created_at) \
           VALUES (NEW.id, NEW.account_id, NEW.sale_id, NEW.points, \
                   'refund_reversal', 'concurrent replay', NEW.created_at); \
         END;",
    )
    .unwrap();
    assert!(matches!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000),
        Err(CoreError::Db(_))
    ));
    assert_eq!(acct_state(&conn, "cust-1").0, 1000);
    assert_eq!(wave2_txn_count(&conn, "refund_reversal"), 0);
    conn.execute_batch("DROP TRIGGER replay_rev;").unwrap();
    assert!(
        reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000)
            .unwrap()
            .is_some()
    );
    assert_eq!(acct_state(&conn, "cust-1").0, 700);
}

#[test]
fn reversal_over_refund_caps_at_award_and_non_replay_constraint_is_refused() {
    // Over-refund of a maximal award: the cumulative share caps at
    // the sale total (foundation::loyalty_reversal_delta), so the
    // reversal deducts exactly the award -- never a doubled or
    // wrapped deduction -- and the balance floors at zero.
    {
        let conn = fresh();
        seed_earned_sale(&conn, 10000);
        conn.execute(
            "UPDATE loyalty_transactions SET points = ?1 WHERE txn_type = 'earn'",
            params![i64::MAX],
        )
        .unwrap();
        conn.execute(
            "UPDATE loyalty_accounts SET points = 1000, lifetime_points = 1000",
            [],
        )
        .unwrap();
        let txn = reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 20000, 10000)
            .unwrap()
            .unwrap();
        assert_eq!(txn.points, -i64::MAX);
        assert_eq!(acct_state(&conn, "cust-1").0, 0);
        assert_eq!(wave2_txn_count(&conn, "refund_reversal"), 1);
    }
    // A constraint failure that is NOT this refund's replay token (the
    // earn row points at a vanished account) surfaces as Db, not as a
    // silent Ok(None) that would swallow the reversal forever.
    {
        let conn = fresh();
        seed_earned_sale(&conn, 10000);
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        conn.execute(
            "UPDATE loyalty_transactions SET account_id = 'ghost-account' \
             WHERE txn_type = 'earn'",
            [],
        )
        .unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        assert!(matches!(
            reverse_loyalty_on_refund(&conn, "sale-1", "ref-1", 3000, 10000),
            Err(CoreError::Db(_))
        ));
        assert_eq!(acct_state(&conn, "cust-1").0, 1000);
        assert_eq!(wave2_txn_count(&conn, "refund_reversal"), 0);
    }
}

#[test]
fn loyalty_read_faults_and_vanishing_account_are_not_absence() {
    // Account inserted then vanished before the read-back: Internal,
    // not NotFound, and no account remains.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        conn.execute_batch(
            "CREATE TRIGGER vanish AFTER INSERT ON loyalty_accounts \
             BEGIN DELETE FROM loyalty_accounts WHERE id = NEW.id; END;",
        )
        .unwrap();
        assert!(matches!(
            store(&conn).get_or_create_loyalty_account("cust-1"),
            Err(CoreError::Internal(_))
        ));
        conn.execute_batch("DROP TRIGGER vanish;").unwrap();
        assert!(store(&conn).get_or_create_loyalty_account("cust-1").is_ok());
    }
    // Ledger table gone: detail and list reads fail as Db.
    {
        let conn = fresh();
        seed_customer(&conn, "cust-1", "Alice");
        store(&conn)
            .get_or_create_loyalty_account("cust-1")
            .unwrap();
        conn.execute_batch(
            "ALTER TABLE loyalty_transactions RENAME TO loyalty_transactions_moved;",
        )
        .unwrap();
        assert!(matches!(
            store(&conn).get_loyalty_account("cust-1"),
            Err(CoreError::Db(_))
        ));
        assert!(matches!(
            store(&conn).list_loyalty_accounts(),
            Err(CoreError::Db(_))
        ));
    }
    // Accounts table gone: list fails as Db, not as an empty list.
    {
        let conn = fresh();
        conn.execute_batch("ALTER TABLE loyalty_accounts RENAME TO loyalty_accounts_moved;")
            .unwrap();
        assert!(matches!(
            store(&conn).list_loyalty_accounts(),
            Err(CoreError::Db(_))
        ));
    }
}

#[test]
fn update_tier_threshold_and_colour_boundaries_leave_tier_unchanged() {
    let conn = fresh();
    let s = store(&conn);
    // Duplicate threshold (Silver onto Bronze's zero).
    assert!(matches!(
        s.update_tier("tier-silver", "Silver", 0, 10, 1_250_000, "#c0c0c0"),
        Err(CoreError::Validation { field, .. }) if field == "min_points"
    ));
    // Removing the only zero threshold (Bronze up to 10, unique but
    // leaving no tier a new account can start in).
    assert!(matches!(
        s.update_tier("tier-bronze", "Bronze", 10, 10, 1_000_000, "#cd7f32"),
        Err(CoreError::Validation { field, .. }) if field == "min_points"
    ));
    // Colour shape: non-hex digit, too long, missing '#'.
    for colour in ["#12345g", "#1234567", "123456", "#12345"] {
        assert!(
            matches!(
                s.update_tier("tier-bronze", "Bronze", 0, 10, 1_000_000, colour),
                Err(CoreError::Validation { field, .. }) if field == "colour"
            ),
            "colour {colour:?} must be refused"
        );
    }
    // Whitespace-only name is empty after trimming.
    assert!(matches!(
        s.update_tier("tier-bronze", "   ", 0, 10, 1_000_000, "#cd7f32"),
        Err(CoreError::Validation { field, .. }) if field == "name"
    ));
    // Nothing above landed.
    let tiers = s.list_tiers().unwrap();
    assert_eq!(tiers[0].name, "Bronze");
    assert_eq!(tiers[0].min_points, 0);
    assert_eq!(tiers[0].colour, "#cd7f32");
    assert_eq!(tiers[1].min_points, 100);
    // Keeping the zero threshold while editing other fields is fine.
    let updated = s
        .update_tier("tier-bronze", "Bronze", 0, 12, 1_000_000, "#AABBCC")
        .unwrap();
    assert_eq!(updated.points_per_unit, 12);
    assert_eq!(updated.colour, "#AABBCC");
}

#[test]
fn blank_customer_id_never_resolves_stored_blank_keyed_account() {
    let conn = fresh();
    for (customer, account, points) in [
        ("", "acct-blank", 700),
        ("   ", "acct-space", 800),
        ("cust-real", "acct-real", 900),
    ] {
        seed_customer(&conn, customer, "Seeded");
        conn.execute(
            "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
             VALUES (?1, ?2, ?3, ?3, NULL)",
            params![account, customer, points],
        )
        .unwrap();
    }
    let s = store(&conn);
    assert!(
        s.get_loyalty_account("").unwrap().is_none(),
        "blank id resolved a stored account"
    );
    assert!(
        s.get_loyalty_account("   ").unwrap().is_none(),
        "whitespace id resolved a stored account"
    );
    assert!(matches!(
        s.redeem_points("", 100, "sale-blank"),
        Err(CoreError::NotFound { entity, .. }) if entity == "loyalty_account"
    ));
    let real = s.get_loyalty_account("cust-real").unwrap().unwrap();
    assert_eq!(real.account.id, "acct-real");
    assert_eq!(real.account.points, 900);
    assert!(
        s.get_loyalty_account(" cust-real ").unwrap().is_none(),
        "lookup must stay exact-match"
    );
}

#[test]
fn stored_negative_points_never_project_or_swallow_an_earn() {
    let conn = fresh();
    seed_customer(&conn, "cust-neg", "Negative");
    seed_customer(&conn, "cust-min", "Minimum");
    for (account, customer, points, lifetime) in [
        ("acct-neg", "cust-neg", -500, -500),
        ("acct-min", "cust-min", i64::MIN, i64::MIN),
    ] {
        conn.execute(
            "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
             VALUES (?1, ?2, ?3, ?4, NULL)",
            params![account, customer, points, lifetime],
        )
        .unwrap();
    }
    conn.execute(
        "UPDATE customers SET loyalty_points = -500 WHERE id = 'cust-neg'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    // A stored negative is corrupt stored value (every writer floors at
    // zero): it must project as zero spendable, never as a negative
    // balance, and tier math must not overflow on an extreme lifetime.
    let details = s.get_loyalty_account("cust-neg").unwrap().unwrap();
    assert_eq!(details.account.points, 0);
    assert_eq!(details.account.lifetime_points, 0);
    assert!(details.points_to_next_tier >= 0);
    let extreme = s.get_loyalty_account("cust-min").unwrap().unwrap();
    assert_eq!(extreme.account.points, 0);
    assert_eq!(extreme.account.lifetime_points, 0);
    assert!(extreme.points_to_next_tier >= 0);
    assert!(
        s.list_loyalty_accounts()
            .unwrap()
            .iter()
            .all(|a| a.account.points >= 0 && a.account.lifetime_points >= 0),
        "list projection carried a negative balance"
    );
    // Spending from a negative balance stays refused.
    seed_sale_for_customer(&conn, "sale-neg", Some("cust-neg"), 1000);
    assert!(matches!(
        s.redeem_points("cust-neg", 1, "sale-neg"),
        Err(CoreError::Validation { field, .. }) if field == "points"
    ));
    // Earning must credit in full, not be swallowed offsetting the
    // corrupt negative, and the CRM projection follows the floored sum.
    let txn = s.earn_points("cust-neg", "sale-neg", 1000).unwrap();
    assert_eq!(txn.points, 100);
    let after = s.get_loyalty_account("cust-neg").unwrap().unwrap();
    assert_eq!(after.account.points, 100);
    assert_eq!(after.account.lifetime_points, 100);
    let projected: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-neg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projected, 100);
}

#[test]
fn blank_customer_id_never_creates_or_earns_into_a_loyalty_account() {
    let conn = fresh();
    seed_customer(&conn, "", "Blank");
    seed_customer(&conn, "   ", "Spaces");
    seed_sale_for_customer(&conn, "sale-blank-earn", Some(""), 1000);
    let s = store(&conn);
    for blank in ["", "   "] {
        assert!(
            matches!(
                s.get_or_create_loyalty_account(blank),
                Err(CoreError::NotFound { entity, .. }) if entity == "customer"
            ),
            "blank get_or_create must refuse as no customer"
        );
    }
    assert!(matches!(
        s.earn_points("", "sale-blank-earn", 1000),
        Err(CoreError::NotFound { entity, .. }) if entity == "customer"
    ));
    let accounts: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_accounts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(accounts, 0, "blank identity created a loyalty account");
    let txns: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(txns, 0, "blank identity earned points");
}

/// Erasure forfeits the points balance (owner ruling 2026-12-26). Earning
/// after erasure — a sale finalized late, or the standalone earn door on a
/// pre-erasure sale that never awarded — must not mint a fresh redeemable
/// balance onto the tombstone: that resurrects exactly what erasure took,
/// as stored value anyone holding the customer id could then redeem.
#[test]
fn earn_points_refuses_an_erased_customer() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    let s = store(&conn);
    s.erase_customer("cust-1").unwrap();

    let err = s.earn_points("cust-1", "sale-1", 1000).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "customer_id"),
        "earning for an erased customer is a typed refusal: {err:?}"
    );
    let accounts: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_accounts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(accounts, 0, "erased earn created a loyalty account");
    let txns: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(txns, 0, "erased earn wrote a loyalty transaction");
    let projected: i64 = conn
        .query_row(
            "SELECT loyalty_points FROM customers WHERE id = 'cust-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(projected, 0, "tombstone carries a points balance");
}

/// Erasure forfeits the balance; get-or-create must not resurrect a
/// loyalty account on the tombstone (fresh row when none existed, or
/// the forfeited account handed back as usable when one did).
#[test]
fn get_or_create_refuses_an_erased_customer() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_customer(&conn, "cust-2", "Bob");
    let s = store(&conn);
    s.get_or_create_loyalty_account("cust-2").unwrap();
    s.erase_customer("cust-1").unwrap();
    s.erase_customer("cust-2").unwrap();
    for id in ["cust-1", "cust-2"] {
        let err = s.get_or_create_loyalty_account(id).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "customer_id"),
            "get-or-create for erased {id} is a typed refusal: {err:?}"
        );
    }
    let accounts: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_accounts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(accounts, 1, "erased get-or-create minted an account");
}

/// Erasure forfeits the balance, so redeeming for an erased customer must
/// refuse outright — including the idempotent replay of a pre-erasure
/// redemption, which otherwise hands the discount value back out as if
/// the forfeited points were still spendable.
#[test]
fn redeem_points_refuses_an_erased_customer() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_sale_for_customer(&conn, "sale-1", Some("cust-1"), 1000);
    seed_sale_for_customer(&conn, "sale-2", Some("cust-1"), 1000);
    let s = store(&conn);
    s.earn_points("cust-1", "sale-1", 1000).unwrap();
    s.redeem_points("cust-1", 50, "sale-1").unwrap();
    s.erase_customer("cust-1").unwrap();
    for sale in ["sale-1", "sale-2"] {
        let err = s.redeem_points("cust-1", 50, sale).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "customer_id"),
            "redeem for erased customer on {sale} is a typed refusal: {err:?}"
        );
    }
    let redeems: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_transactions WHERE txn_type = 'redeem'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(redeems, 1, "erased redeem wrote a second redemption");
}

//! Unit tests for the shortfall-resolved settlement door (complete_sale_with_resolved_shortfalls).
//!
//! In-transaction audit row coverage (PCI 10.2.1): the audit row is
//! written at the outbox seat, inside the settlement transaction, so it
//! commits or rolls back with the sale, and AuditLogHandler's
//! has_audit_row_for probe keeps the post-commit handler from doubling it.

use super::*;
use crate::migrations;
use crate::{Cart, CartLine, Sku};
use rusqlite::Connection;

fn fresh() -> Connection {
    // `seed_provisioned_baseline` is required, not optional polish: every caller in
    // this file passes `None` for `workspace_instance_id`, which the door turns into
    // the literal `"default"`, and `resolve_primary_location` now PROPAGATES a
    // missing instance instead of falling back to the canonical default. Without
    // this seed the door refuses with `NotFound { entity: "workspace_instance",
    // id: "default" }` before it ever reaches the logic under test.
    //
    // The gap was invisible while that fallback existed — the same one-branch gap
    // that hid the tier-3 swallows one commit earlier — so the seed is also what
    // makes these tests exercise the REAL resolve path rather than a degraded one.
    // Same shape as `inventory_seam_tests.rs:6-11`, which seeded it from the start.
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    // Plus a workspace instance whose id is literally `default`, because that is
    // what `complete_sale_with_resolved_shortfalls` is called with here (`None`
    // becomes this literal, `sales_lifecycle.rs:225`). `seed_provisioned_baseline`
    // seeds `default-restaurant-pos` and friends but NOT a bare `default`, so
    // without this row the resolve fails — which is exactly what the door used to
    // hide by falling back to the canonical default location.
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name, status, last_accessed_at) \
         VALUES ('default', 'store-pos', 'default', 'Default', 'active', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .expect("seed the literal 'default' workspace instance these tests resolve");
    conn
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn audit_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap()
}

fn sale_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap()
}

/// Seed a stocked retail product at the canonical default location, so the
/// door's Phase-1 stock check passes without shortfalls.
/// A file-backed migrated DB, for the two-connection race below.
///
/// Mirrors `gift_cards_tests::fresh_file`: the in-memory `fresh()` cannot be
/// opened twice, and a race needs two real connections on one file.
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

fn seed_stocked_product(conn: &Connection, sku: &str) {
    let product_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, ?2, 1000, 'USD', 'retail')",
        rusqlite::params![product_id, sku],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![
            product_id,
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID
        ],
    )
    .unwrap();
}

fn single_line_sale(sku: &str, actor: Option<&str>) -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), 1, price(1000)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.user_id = actor.map(std::string::ToString::to_string);
    sale
}

fn tender(amount_minor: i64) -> Vec<crate::PaymentSplitArg> {
    vec![crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }]
}

/// Two halves with the SAME idempotency key: the second payments insert
/// always collides with idx_payments_idempotency_key, which fails the whole
/// transaction AFTER the audit seat - the rollback property, testable
/// because the seat precedes the payment inserts.
fn tender_with_colliding_keys(total: i64) -> Vec<crate::PaymentSplitArg> {
    let half = total / 2;
    let mk = |amount_minor: i64| crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: Some("dup-key".into()),
    };
    vec![mk(half), mk(total - half)]
}

// ── NEGATIVE-CHARGE-UNDERCHARGE-01 on the shortfall door ────────

/// The shortfall-resolution door inserts the sale row directly, so round
/// 67's shared guard is the ONLY thing between a negative surcharge and a
/// stored total below what was granted. This door had no negative-charge
/// test; checkout door did (`sales_checkout_tests.rs:1037`).
#[test]
fn shortfall_door_refuses_a_negative_tip_before_any_write() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-NEG-TIP");
    let mut sale = single_line_sale("SF-NEG-TIP", Some("cashier-2"));
    sale.tip_minor = -500;

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .unwrap_err();

    assert!(
        err.to_string().contains("tip must be non-negative"),
        "the guard must name the field, got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0, "nothing may be written");
    assert_eq!(audit_count(&conn), 0);
}

/// Same door, the service-charge half of the guard.
#[test]
fn shortfall_door_refuses_a_negative_service_charge() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-NEG-SVC");
    let mut sale = single_line_sale("SF-NEG-SVC", Some("cashier-2"));
    sale.service_charge_minor = -300;

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .unwrap_err();

    assert!(
        err.to_string()
            .contains("service charge must be non-negative"),
        "the guard must name the field, got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0);
}

/// The guard is a sign check, not a surcharge ban: a positive tip settles and
/// is stored.
#[test]
fn shortfall_door_still_settles_a_positive_tip() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-POS-TIP");
    let mut sale = single_line_sale("SF-POS-TIP", Some("cashier-2"));
    sale.tip_minor = 250;
    let total = sale.total.minor_units + 250;

    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(total),
        "cashier-2",
        None,
        &[],
        &[],
    )
    .unwrap();

    let stored: i64 = conn
        .query_row(
            "SELECT tip_minor FROM sales WHERE id = ?1",
            [&sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 250, "the granted tip must be frozen on the row");
}

// ── In-transaction audit row (door seat) ────────────────────────

/// HEAD-failure: FAILS AGAINST HEAD. Before this change this door wrote no
/// audit row (the handler wrote it later, off-transaction), so the
/// audit_count assertion sees 0 at HEAD and 1 here.
#[test]
fn shortfall_settlement_writes_one_audit_row_with_real_actor() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SHORTFALL-SKU");
    let sale = single_line_sale("SHORTFALL-SKU", Some("cashier-2"));

    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(1000),
        "cashier-2",
        None,
        &[],
        &[],
    )
    .unwrap();

    assert_eq!(audit_count(&conn), 2);
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    let sale_entry = entries
        .iter()
        .find(|e| e.action == "sale.completed")
        .unwrap();
    assert_eq!(sale_entry.action, "sale.completed");
    // PCI 10.2.1: the REAL actor, not the handler's empty string.
    assert_eq!(sale_entry.user_id, "cashier-2");
    assert_eq!(sale_entry.target_type.as_deref(), Some("sale"));
    assert_eq!(sale_entry.target_id.as_deref(), Some(sale.id.as_str()));
    assert_eq!(sale_entry.outcome, "success");
    assert!(entries.iter().any(|e| e.action == "stock.adjust"));
}

/// HEAD-failure: explicitly NOT a HEAD-failure - passes at HEAD trivially
/// (HEAD wrote no audit row). Guards the rollback property of the
/// shortfall door's audit seat, mirroring the checkout door.
#[test]
fn shortfall_settlement_rollback_leaves_no_audit_row() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-ROLLBACK-SKU");
    let sale = single_line_sale("SF-ROLLBACK-SKU", Some("cashier-2"));

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender_with_colliding_keys(1000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .unwrap_err();

    assert!(err.to_string().contains("idempotency_key"));
    assert_eq!(audit_count(&conn), 0);
    assert_eq!(sale_count(&conn), 0);
}

// ── C4 S2: the void and payment producers (transactional outbox) ──

fn queue_rows(conn: &Connection, action: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE action = ?1",
        rusqlite::params![action],
        |r| r.get(0),
    )
    .unwrap()
}

/// A committed void must leave EXACTLY ONE `void_sale` queue row carrying the
/// sale id the pull-side arm compare-and-sets on. Nothing in production
/// enqueued this action before: a void made on one terminal never reached the
/// others.
#[test]
fn void_sale_writes_one_void_outbox_row() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("VOID-OUTBOX"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, crate::SaleStatus::Active)
        .unwrap();

    s.void_sale(&sale.id, "user-2", "customer request").unwrap();

    assert_eq!(queue_rows(&conn, "void_sale"), 1);
    let (payload, tenant, priority): (String, String, i32) = conn
        .query_row(
            "SELECT payload, tenant_id, priority FROM offline_queue WHERE action = 'void_sale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(priority, 0, "Critical");
    assert_eq!(tenant, "default", "tenant read from the sale row");
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["sale_id"], serde_json::json!(sale.id));
    assert!(v.get("origin").is_none());
}

/// A void that LOSES the compare-and-set must write no queue row: the CAS
/// branch rolls back before the outbox seat. A completed sale is the case the
/// status graph forbids - pushing a void for it would void a paid sale on
/// every other terminal.
#[test]
fn refused_void_writes_no_outbox_row() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("VOID-REFUSED"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, crate::SaleStatus::Active)
        .unwrap();
    s.update_sale_status(&sale.id, crate::SaleStatus::Completed)
        .unwrap();

    let err = s.void_sale(&sale.id, "user-2", "too late").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
    assert_eq!(
        queue_rows(&conn, "void_sale"),
        0,
        "a refused void must leave no outbox row"
    );
}

/// A split settlement must write ONE `payment.recorded` row PER SPLIT, each
/// carrying the payment id and its idempotency key when present - the two
/// identities the pull-side arm probes.
#[test]
fn split_settlement_writes_one_payment_outbox_row_per_split() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "PAY-OUTBOX");
    let mut sale = single_line_sale("PAY-OUTBOX", Some("cashier-3"));
    sale.total = price(1000);

    let splits = vec![
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 400,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: Some("idem-cash".into()),
        },
        crate::PaymentSplitArg {
            method: "card".into(),
            amount_minor: 600,
            gateway_reference: Some("gw-ref-1".into()),
            gateway_status: Some("settled".into()),
            gateway_response: None,
            idempotency_key: None,
        },
    ];
    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &splits,
        "cashier-3",
        None,
        &[],
        false,
    )
    .unwrap();

    assert_eq!(
        queue_rows(&conn, "payment.recorded"),
        2,
        "one row per split"
    );
    let payment_ids: Vec<String> = conn
        .prepare("SELECT id FROM payments WHERE sale_id = ?1 ORDER BY method")
        .unwrap()
        .query_map(rusqlite::params![&sale.id], |r| r.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(payment_ids.len(), 2);

    // Keyed by method rather than sorted: "card" sorts before "cash", which
    // would make the two assertions below depend on that accident.
    let mut by_method: std::collections::HashMap<String, serde_json::Value> = conn
        .prepare("SELECT payload FROM offline_queue WHERE action = 'payment.recorded'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| {
            let v: serde_json::Value = serde_json::from_str(&r.unwrap()).unwrap();
            (v["method"].as_str().unwrap().to_string(), v)
        })
        .collect();
    assert_eq!(by_method.len(), 2, "one row per distinct split");

    let cash = by_method.remove("cash").expect("cash split row");
    assert_eq!(cash["method"], serde_json::json!("cash"));
    assert_eq!(cash["sale_id"], serde_json::json!(sale.id));
    assert_eq!(cash["amount_minor"], serde_json::json!(400));
    assert_eq!(cash["currency"], serde_json::json!("USD"));
    assert_eq!(cash["idempotency_key"], serde_json::json!("idem-cash"));
    assert!(
        payment_ids.contains(&cash["id"].as_str().unwrap().to_string()),
        "the payload names the payments row it describes"
    );
    assert!(cash.get("origin").is_none());

    let card = by_method.remove("card").expect("card split row");
    assert_eq!(card["method"], serde_json::json!("card"));
    assert_eq!(card["amount_minor"], serde_json::json!(600));
    assert_eq!(card["gateway_reference"], serde_json::json!("gw-ref-1"));
    assert_eq!(card["gateway_status"], serde_json::json!("settled"));
    assert_eq!(
        card["idempotency_key"],
        serde_json::Value::Null,
        "absent key stays null, never an invented one"
    );
    assert!(payment_ids.contains(&card["id"].as_str().unwrap().to_string()));
}

/// The rollback proof for the payment producer: the same UNIQUE collision the
/// sale outbox seat is tested against rolls the queue rows back with the sale.
#[test]
fn rolled_back_settlement_writes_no_payment_outbox_row() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "PAY-ROLLBACK");
    let sale = single_line_sale("PAY-ROLLBACK", Some("cashier-4"));

    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender_with_colliding_keys(1000),
            "cashier-4",
            None,
            &[],
            false,
        )
        .unwrap_err();
    assert!(err.to_string().contains("idempotency_key"));

    assert_eq!(
        queue_rows(&conn, "payment.recorded"),
        0,
        "a rolled-back settlement must leave no payment outbox row"
    );
    assert_eq!(sale_count(&conn), 0);
}

/// Parity with the refund producer (`7a18d19a6`): `Currency`'s bytes are
/// pub, so a caller can mint `Currency(*b"usd")` bypassing `FromStr`
/// normalisation. The sale and payment producers took that spelling as a
/// `currency: &str` and copied it verbatim into both payloads, pushing
/// `usd` to every other terminal. The payload is the producer's
/// contract, so both currencies leave canonical regardless of the
/// spelling they arrived in.
#[test]
fn sale_and_payment_outbox_payloads_carry_canonical_currency() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "PAY-CANONICAL");
    let mut sale = single_line_sale("PAY-CANONICAL", Some("cashier-5"));
    sale.currency = Currency(*b"usd");

    s.complete_sale_deduction_with_locations_and_estimate(
        &sale,
        None,
        &[],
        &tender(1000),
        "cashier-5",
        None,
        &[],
        false,
    )
    .unwrap();

    for action in ["complete_sale", "payment.recorded"] {
        let payload: String = conn
            .query_row(
                "SELECT payload FROM offline_queue WHERE action = ?1",
                [action],
                |r| r.get(0),
            )
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            v["currency"],
            serde_json::json!("USD"),
            "{action} payload currency leaves canonical, not as the caller spelled it"
        );
    }
}

/// The shortfall-resolved door is the producers' second caller: same
/// canonical emit, not a sibling spelling.
#[test]
fn shortfall_sale_and_payment_outbox_payloads_carry_canonical_currency() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-CANONICAL");
    let mut sale = single_line_sale("SF-CANONICAL", Some("cashier-6"));
    sale.currency = Currency(*b"UsD");

    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(1000),
        "cashier-6",
        None,
        &[],
        &[],
    )
    .unwrap();

    for action in ["complete_sale", "payment.recorded"] {
        let payload: String = conn
            .query_row(
                "SELECT payload FROM offline_queue WHERE action = ?1",
                [action],
                |r| r.get(0),
            )
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(
            v["currency"],
            serde_json::json!("USD"),
            "{action} payload currency leaves canonical on the shortfall door too"
        );
    }
}

/// Garbage bytes have no canonical code: the producer refuses as
/// `Validation` inside the settlement transaction, so the whole sale
/// rolls back instead of committing locally and dead-lettering on
/// every other terminal. `U1D` is genuinely invalid — `Currency`'s
/// `FromStr` requires three ASCII letters (a code like `XXX` parses).
#[test]
fn garbage_sale_currency_refuses_settlement_and_writes_no_outbox_rows() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "PAY-GARBAGE");
    let mut sale = single_line_sale("PAY-GARBAGE", Some("cashier-7"));
    sale.currency = Currency(*b"U1D");

    let err = s
        .complete_sale_deduction_with_locations_and_estimate(
            &sale,
            None,
            &[],
            &tender(1000),
            "cashier-7",
            None,
            &[],
            false,
        )
        .unwrap_err();

    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "currency"),
        "garbage currency refuses as Validation on currency, got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0, "the settlement rolls back whole");
    assert_eq!(queue_rows(&conn, "complete_sale"), 0);
    assert_eq!(queue_rows(&conn, "payment.recorded"), 0);
}
// ── MSL-28: a failed recipe read must not silently skip the deduction ──

/// `complete_sale_with_resolved_shortfalls` read the recipe with
/// `.unwrap_or_default()`, so a DB failure became "this product has no recipe".
/// That flips `has_recipe` false, and when the product also does not
/// `tracks_inventory`, `needs_stock` is false and the line is NOT deducted — a
/// sale settles with inventory under-reported and no error anywhere.
///
/// The CHECKOUT path reads the same function and propagates:
/// `sales_checkout.rs:259` is `self.get_recipe_ingredients(pid)?`. Two doors,
/// one read, opposite failure policies.
#[test]
fn a_failed_recipe_read_does_not_silently_skip_the_deduction() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "RECIPE-FAIL-SKU");

    // The swallow only bites for a product whose stock comes SOLELY from its
    // recipe: `tracks_inventory` is true for retail/restaurant/both and false only
    // for `service`, so a service product with a recipe is the case where
    // `has_recipe` is the only thing making `needs_stock` true.
    let parent: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku = 'RECIPE-FAIL-SKU'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    conn.execute(
        "UPDATE products SET product_type = 'service' WHERE id = ?1",
        rusqlite::params![parent],
    )
    .unwrap();
    // An ingredient that DOES track stock, so the recipe is the only reason to
    // deduct anything at all.
    let ing_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'ING-FAIL-SKU', 'Ingredient', 100, 'USD', 'retail')",
        rusqlite::params![ing_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, \
         quantity_required, unit) VALUES (?1, ?2, ?3, 2, 'unit')",
        rusqlite::params![uuid::Uuid::now_v7().to_string(), parent, ing_id],
    )
    .unwrap();

    let sale = single_line_sale("RECIPE-FAIL-SKU", Some("cashier-2"));

    // Force the recipe read to fail for a reason that is NOT "no recipe":
    // rename the table it selects from.
    conn.execute_batch("ALTER TABLE product_recipes RENAME TO product_recipes_hidden;")
        .unwrap();

    let result = s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(1000),
        "cashier-2",
        None,
        &[],
        &[],
    );

    // The read failure must PROPAGATE, exactly as the checkout door does: the
    // operator gets the real cause instead of a settled sale that quietly
    // skipped its deduction.
    let err = result.expect_err(
        "a failed recipe read must fail the settlement, not settle it without deducting",
    );
    assert!(
        err.to_string().contains("product_recipes"),
        "the propagated error must name the real cause, got: {err}"
    );

    // And nothing was written: the settlement rolled back with the failure, so the
    // ingredient still holds its original 10.
    let ing_qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = \
             (SELECT id FROM products WHERE sku = 'ING-FAIL-SKU') AND location_id = ?1",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        ing_qty, 10,
        "a failed settlement must not have deducted anything"
    );
}
/// COR-8: the in-transaction CAS must refuse a void that lost the race.
///
/// `void_sale` reads the sale OUTSIDE its transaction, so the `status != active`
/// pre-check cannot see a transition that lands in between. The `UPDATE ...
/// WHERE id = ?2 AND status = 'active'` predicate is what actually closes that,
/// with `rows == 0` mapped to `Conflict`. Nothing exercised that branch before:
/// the existing refusal test (`refused_void_writes_no_outbox_row`) trips the
/// PRE-check, which reports `Validation { field: "status" }` — a different arm.
///
/// The shape is the one MSL-78 also had: a real fix with no test defending it,
/// where deleting the `AND status = 'active'` predicate would leave the suite
/// green while a completed (paid, points-awarded) sale could be overwritten to
/// voided. Needs a real second connection, hence the file-backed DB.
#[test]
fn void_sale_race_reports_the_conflict_rather_than_overwriting_a_completed_sale() {
    // The guard owns the directory and deletes it on drop; keep it alive for
    // the whole test, including the rival thread that opens the same file.
    let scratch = kasirmu_test_support::ScratchDir::new("sale-void-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    let sale_id = {
        let conn = fresh_file(dir);
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new("VOID-RACE"), 1, price(1000)))
            .unwrap();
        let sale = Sale::from_cart(&cart).unwrap();
        store(&conn).create_sale(&sale).unwrap();
        store(&conn)
            .update_sale_status(&sale.id, crate::SaleStatus::Active)
            .unwrap();
        sale.id
    };

    // B stages the completing transition and holds the write lock, so A's
    // `void_sale` gets past its out-of-transaction pre-check (the row is still
    // `active` when A reads it) and THEN blocks on its `BEGIN IMMEDIATE`.
    //
    // NO TIMER (O-T15). B used to release on a fixed 300 ms sleep, which made the
    // intended split a bet on wall-clock behaviour the test does not control: on a
    // loaded host A's pre-check landed AFTER B's commit, the row read back as
    // `completed`, and A was refused by the PRE-check (`Validation { field:
    // "status" }`) instead of reaching the CAS this test exists to defend. Measured
    // 2026-10-11 under `cargo test -p kasirmu-core --lib` (full suite, parallel):
    // `DIAG outcome=Err(Validation { field: "status", message: "only active sales
    // can be voided (current: Completed)" }) db_status=completed` — the CAS branch
    // was never entered, so the test was green for the wrong reason on the days the
    // window happened to hold.
    //
    // What the test needs is not "300 ms" but three ORDERED events:
    //   1. B has taken the write lock and its uncommitted `completed` is invisible
    //      to readers (`staged` — already the case);
    //   2. A has read `active` and is now blocked on B's lock, so its write cannot
    //      have landed yet (`a_is_waiting` — the busy handler);
    //   3. only then does B commit, releasing the lock A waits on.
    // Step 2 is the proof A is INSIDE the check-then-act window, and it replaces
    // the sleep with a fact. A's busy handler runs on A's own thread, inside
    // `void_sale`, after the pre-check read and before the CAS.
    //
    // `void_sale` opens its transaction `BEGIN IMMEDIATE` specifically so it
    // contends at BEGIN (where the busy handler fires) rather than at the UPDATE —
    // `sales_checkout.rs:241` states the same intent for the checkout door.
    static A_IS_WAITING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);
    // Reported through a `static` mailbox because rusqlite's `busy_handler` takes
    // a function POINTER: a capturing closure cannot be passed.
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

    let (staged_tx, staged_rx) = std::sync::mpsc::channel();
    let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        let sale_id = sale_id.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            let rows = tx
                .execute(
                    "UPDATE sales SET status = 'completed' WHERE id = ?1",
                    rusqlite::params![sale_id],
                )
                .unwrap();
            assert_eq!(rows, 1, "the rival must stage the sale it is completing");
            staged_tx.send(()).unwrap();
            // Block until A's busy handler reports it is waiting on this lock, then
            // release. Bounded (5 s, matching A's own busy_timeout) so a regression
            // that lets A through without contending FAILS at the assertion below
            // rather than hanging here.
            let _ = a_waiting_rx.recv_timeout(std::time::Duration::from_secs(5));
            tx.commit().unwrap();
        })
    };
    staged_rx.recv().unwrap();

    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
    A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
    conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
    let outcome = store(&conn_a).void_sale(&sale_id, "user-2", "too late");
    rival.join().unwrap();

    // A got past its pre-check and genuinely contended for the lock; without this
    // the `Conflict` below (or any other arm) would be an ordinary "row moved
    // earlier" refusal rather than a lost race.
    assert!(
        A_IS_WAITING.load(std::sync::atomic::Ordering::SeqCst),
        "the losing void must have BLOCKED on B's write lock; it never entered \
         the race window, so this run proves nothing about the CAS"
    );

    // The race was LOST, so the CAS matched zero rows and reported the conflict.
    assert!(matches!(
        outcome,
        Err(CoreError::Conflict { entity: "sale", .. })
    ));

    // B's transition survived: the void must not have overwritten it.
    let status: String = conn_a
        .query_row(
            "SELECT status FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "completed", "the loser must not win the column");
}

// ── Phase 5 P5.1: the cross-vertical write contract ────────────────────

/// Tables `sales_lifecycle.rs` writes that it does not own. This is the core-owned
/// analogue of `Module::namespace_grants()`: the sale-lifecycle path runs in core,
/// so no `NamespacedStore` sees its statements, and this list is what keeps a new
/// cross-vertical write from slipping in unannounced.
///
/// `payments` is NOT here: Phase 5 P5.4 assigned it to `sales` in
/// `modules/ownership.json`, so the settlement INSERT (:555) is an own-table write.
/// `customers` remains the one foreign write (crm-owned); P5.3 routes it behind the
/// crm seam, at which point this list empties.
const FOREIGN_WRITES: &[&str] = &["customers"];

/// Module dependencies of `sales` that a foreign write's owner must appear in.
/// Mirrors `dependencies` in `modules/sales/manifest.json`; P5.3 adds `crm` there.
const MODULE_DEPENDENCIES: &[&str] = &["inventory", "crm"];

/// Every table this path writes that it does not own must be owned by a module
/// the sales module declares as a dependency. Adding a foreign write without
/// declaring its owner (here or in modules/sales/manifest.json) fails this test,
/// which is the whole point of the declaration: the sale lifecycle runs in core,
/// so this is the only place a new cross-vertical write gets caught.
///
/// Since P5.4 every such table must be mapped: an unmapped table is a governance
/// gap, not an allowed case.
#[test]
fn the_foreign_writes_name_owners_that_sales_declares() {
    use crate::db::ownership::owner_of;
    for table in FOREIGN_WRITES {
        let owner = owner_of(table).unwrap_or_else(|| {
            panic!(
                "sale lifecycle writes '{table}', which no module owns in modules/ownership.json"
            )
        });
        assert!(
            MODULE_DEPENDENCIES.contains(&owner),
            "sale lifecycle writes '{table}', owned by '{owner}', but sales does not declare that dependency"
        );
    }
}

/// The declaration is not vacuous: it must name the foreign write the path still
/// performs (`customers` accrual). `payments` left this list in P5.4 when it
/// became sales-owned.
#[test]
fn the_foreign_write_declaration_is_not_empty() {
    assert!(FOREIGN_WRITES.contains(&"customers"));
    // P5.4: payments is sales-owned now, so it must NOT be a foreign write.
    assert!(!FOREIGN_WRITES.contains(&"payments"));
    assert_eq!(
        crate::db::ownership::owner_of("payments"),
        Some("sales"),
        "P5.4 assigned payments to sales; a re-home must update this declaration"
    );
}

// ── Phase 5 P5.2: the inventory reads live behind the seam ─────────────

/// The sale-lifecycle path runs in core, below the module layer, so the
/// namespace firewall's runtime check never sees these statements. P5.2 moved
/// the `products` / `stock_summary` / `workspace_inventory_locations` READS
/// out of this file and into `db::inventory_seam`; this is the mutation that
/// keeps them there.
///
/// A regression is silent (the reads still work), so the guard is a source
/// scan: if any of the five foreign read statements reappears inline in
/// `sales_lifecycle.rs`, this fails and names the seam that should own it.
#[test]
fn the_inventory_reads_stay_behind_the_seam() {
    const SOURCE: &str = include_str!("sales_lifecycle.rs");
    for forbidden in [
        "FROM products",
        "FROM stock_summary",
        "FROM workspace_inventory_locations",
    ] {
        assert!(
            !SOURCE.contains(forbidden),
            "sales_lifecycle.rs reads `{forbidden}` inline again; the P5.2 seam (db::inventory_seam) owns that read"
        );
    }
}

/// The mutation above is only meaningful if the seam actually holds the SQL.
/// A move that deleted the reads without re-homing them would pass the scan
/// and break settlement; this pins the other half.
#[test]
fn the_inventory_seam_owns_the_read_sql() {
    const SEAM: &str = include_str!("inventory_seam.rs");
    for owned in [
        "FROM products",
        "FROM stock_summary",
        "FROM workspace_inventory_locations",
    ] {
        assert!(
            SEAM.contains(owned),
            "db::inventory_seam no longer holds `{owned}`; either it moved again or the P5.2 extraction was reverted"
        );
    }
}

// ── Two doors, one stock ledger. A fully-refunded completed sale is the state
//    closest to a double credit: the refund already returned the units, and a
//    void that also "reversed" them would mint stock. `void_sale` is guarded to
//    ACTIVE sales only — this pins that boundary, because relaxing it would be
//    a silent stock-duplication bug rather than an error.

#[test]
fn voiding_a_refunded_completed_sale_is_refused_and_stock_stays_put() {
    let conn = migrations::fresh_db();
    let s = Store::new(&conn);
    let loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let usd: Currency = "USD".parse().unwrap();
    let money = |m: i64| Money {
        minor_units: m,
        currency: usd,
    };

    conn.execute_batch("INSERT INTO products (id, sku, name, price_minor, currency, product_type) VALUES ('pp-1', 'PEN-1', 'Pen', 500, 'USD', 'retail');")
        .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('pp-1', ?1, 10)",
        rusqlite::params![loc],
    )
    .unwrap();

    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(Sku::new("PEN-1"), 1, money(500)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.user_id = Some("u1".into());
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(loc)],
        &[crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 500,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        }],
        "u1",
        None,
        &[],
    )
    .unwrap();

    let qty = || -> i64 {
        conn.query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'pp-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(qty(), 9, "the sale deducted one unit");

    let refund = crate::Refund::new(
        &sale.id,
        money(500),
        "returned",
        "",
        "u1",
        vec![crate::RefundLine::new(
            &sale.lines[0].id,
            "PEN-1",
            1,
            money(500),
            money(500),
        )],
    );
    s.create_refund(&refund).expect("refund");
    assert_eq!(qty(), 10, "the refund returned the unit");

    let err = s
        .void_sale(&sale.id, "u1", "after the refund")
        .expect_err("a completed sale must not be voidable");
    let is_status_validation =
        matches!(err, CoreError::Validation { field, .. } if field == "status");
    assert!(is_status_validation, "expected a status Validation");
    assert_eq!(
        qty(),
        10,
        "a refused void must not credit stock a second time"
    );
}

/// The `void_sale` door is ACTIVE-only, and this pins the boundary from the LOYALTY
/// side, not just the stock side: a completed sale already accrued lifetime spend and
/// points (`apply_customer_stats_on_completion`), so allowing a void to reach it would
/// need both reversals — and the refusal is what keeps that door from opening by
/// accident. Recorded while hunting a suspected "void keeps the loyalty award" leak:
/// the leak does not exist because the door never opens on a completed sale.
#[test]
fn voiding_a_completed_sale_is_refused_so_its_loyalty_award_stays() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at, total_spent_minor)
         VALUES ('c-void', 'Customer', '2026-01-01', '2026-01-01', 0)",
        [],
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("VOID-LOYALTY"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    conn.execute(
        "UPDATE sales SET customer_id = 'c-void', base_total_minor = 1000 WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();
    s.finalize_sale(&sale.id).unwrap();

    let err = s
        .void_sale(&sale.id, "user-2", "customer changed their mind")
        .expect_err("a completed sale must not be voidable");
    assert!(
        err.to_string().contains("only active sales can be voided"),
        "got: {err}"
    );
    assert!(
        err.to_string().contains("(current: completed)"),
        "the error must name the status in stored spelling, got: {err}"
    );

    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'c-void'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        spent, 1000,
        "the completed sale's spend survives because the door closed"
    );
}

// ── Wave-2 money cluster: finalize/void state doors, shortfall parity ──

fn sale_status_version(conn: &Connection, sale_id: &str) -> (String, i64) {
    conn.query_row(
        "SELECT status, version FROM sales WHERE id = ?1",
        rusqlite::params![sale_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )
    .unwrap()
}

fn seed_pending_sale(conn: &Connection, sku: &str) -> Sale {
    let sale = single_line_sale(sku, Some("cashier-9"));
    store(conn).create_sale(&sale).unwrap();
    sale
}

/// `finalize_sale_in_tx` is the sync daemon's atomic-apply door: the
/// pending→completed flip, version bump and `sale.completed` audit row
/// (stamped with the `finalize_in_tx` path) all ride the CALLER's
/// transaction, and a replay inside a later transaction is a no-op —
/// exactly one award/audit per sale however often finalize is retried.
#[test]
fn finalize_sale_with_ledger_rolls_back_status_when_mapping_missing() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-MISSING");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('cash-finalize', 'default', '1000', 'Cash', 'asset', 'USD'),
                ('sales-finalize', 'default', '4000', 'Sales', 'revenue', 'USD');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-finalize', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let error = store(&conn)
        .finalize_sale_with_ledger(
            &sale.id,
            "sales-finalize",
            &std::collections::BTreeMap::new(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("ledger"));
    assert_eq!(sale_status_version(&conn, &sale.id).0, "pending");
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn finalize_sale_with_mapped_ledger_resolves_persisted_mappings_atomically() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-MAPPED");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('cash-mapped', 'default', '1000', 'Cash', 'asset', 'USD'),
                ('sales-mapped', 'default', '4000', 'Sales', 'revenue', 'USD');
         INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id)
         VALUES ('map-revenue', 'default', 'USD', 'revenue', '', 'sales-mapped'),
                ('map-cash', 'default', 'USD', 'tender', 'cash', 'cash-mapped');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-mapped', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    store(&conn)
        .finalize_sale_with_mapped_ledger(&sale.id)
        .unwrap();

    assert_eq!(sale_status_version(&conn, &sale.id).0, "completed");
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE source_type = 'sale' AND source_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1
    );
}

#[test]
fn finalize_sale_with_mapped_ledger_rolls_back_when_tender_mapping_is_missing() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-MAPPED-MISSING");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('sales-mapped-missing', 'default', '4000', 'Sales', 'revenue', 'USD');
         INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id)
         VALUES ('map-revenue-missing', 'default', 'USD', 'revenue', '', 'sales-mapped-missing');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-mapped-missing', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let error = store(&conn)
        .finalize_sale_with_mapped_ledger(&sale.id)
        .unwrap_err();

    assert!(error.to_string().contains("ledger"));
    assert_eq!(sale_status_version(&conn, &sale.id).0, "pending");
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn finalize_sale_with_ledger_posts_once_and_replays_without_duplicate_journal() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-SUCCESS");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('cash-finalize-ok', 'default', '1000', 'Cash', 'asset', 'USD'),
                ('sales-finalize-ok', 'default', '4000', 'Sales', 'revenue', 'USD');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-finalize-ok', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let mut tender_accounts = std::collections::BTreeMap::new();
    tender_accounts.insert("cash".to_string(), "cash-finalize-ok".to_string());
    let (_, version_before) = sale_status_version(&conn, &sale.id);
    store(&conn)
        .finalize_sale_with_ledger(&sale.id, "sales-finalize-ok", &tender_accounts)
        .unwrap();

    let (status, version) = sale_status_version(&conn, &sale.id);
    assert_eq!(status, "completed");
    assert_eq!(version, version_before + 1);
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE source_type = 'sale' AND source_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_lines WHERE journal_id = (SELECT id FROM ledger_journals WHERE source_id = ?1)",
            rusqlite::params![sale.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        2
    );

    store(&conn)
        .finalize_sale_with_ledger(&sale.id, "sales-finalize-ok", &tender_accounts)
        .unwrap();
    assert_eq!(
        sale_status_version(&conn, &sale.id),
        ("completed".to_string(), version)
    );
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE source_type = 'sale' AND source_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1,
        "completed sale replay must not create another journal"
    );
}

#[test]
fn finalize_sale_in_tx_commits_with_the_caller_and_replays_as_noop() {
    let conn = fresh();
    let s = store(&conn);
    let sale = seed_pending_sale(&conn, "FIN-TX-SKU");
    let (_, version_before) = sale_status_version(&conn, &sale.id);

    let tx = conn.unchecked_transaction().unwrap();
    Store::finalize_sale_in_tx(&tx, &sale.id).unwrap();
    tx.commit().unwrap();

    let (status, version) = sale_status_version(&conn, &sale.id);
    assert_eq!(status, "completed");
    assert_eq!(version, version_before + 1, "one transition, one bump");
    let entries = s.list_audit_entries(10, 0).unwrap();
    let completed: Vec<_> = entries
        .iter()
        .filter(|e| e.action == "sale.completed" && e.target_id.as_deref() == Some(&sale.id))
        .collect();
    assert_eq!(completed.len(), 1);
    assert!(
        completed[0].details.contains("finalize_in_tx"),
        "audit must name the door that settled it: {}",
        completed[0].details
    );

    // Replay: no second transition, bump, or audit row.
    let tx = conn.unchecked_transaction().unwrap();
    Store::finalize_sale_in_tx(&tx, &sale.id).unwrap();
    tx.commit().unwrap();
    assert_eq!(
        sale_status_version(&conn, &sale.id),
        ("completed".to_string(), version)
    );
    assert_eq!(
        s.list_audit_entries(10, 0)
            .unwrap()
            .iter()
            .filter(|e| e.action == "sale.completed")
            .count(),
        1
    );
}

/// The caller owns the transaction, so rolling it back undoes the
/// finalize whole; and finalize against a voided or missing sale is a
/// silent no-op that writes nothing (the state guard is the UPDATE
/// predicate, so a lost race can never resurrect a voided sale).
#[test]
fn finalize_sale_in_tx_rollback_and_non_pending_states_write_nothing() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-RB-SKU");
    let before = sale_status_version(&conn, &sale.id);
    let audits_before = audit_count(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    Store::finalize_sale_in_tx(&tx, &sale.id).unwrap();
    tx.rollback().unwrap();
    assert_eq!(sale_status_version(&conn, &sale.id), before);
    assert_eq!(audit_count(&conn), audits_before);

    // Voided sale: finalize must not resurrect it.
    conn.execute(
        "UPDATE sales SET status = 'voided' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();
    let voided = sale_status_version(&conn, &sale.id);
    let tx = conn.unchecked_transaction().unwrap();
    Store::finalize_sale_in_tx(&tx, &sale.id).unwrap();
    Store::finalize_sale_in_tx(&tx, "no-such-sale").unwrap();
    tx.commit().unwrap();
    assert_eq!(sale_status_version(&conn, &sale.id), voided);
    assert_eq!(audit_count(&conn), audits_before);
}

/// Every malformed `deduction_locations` shape refuses fail-closed with
/// the field that is missing, and the pending sale, its version and the
/// audit log are exactly as they were — a corrupt provenance blob must
/// never half-credit stock on its way to the error.
#[test]
fn void_pending_malformed_deduction_shapes_refuse_and_change_nothing() {
    let cases: &[(&str, &str)] = &[
        (r#"{"lines":[{"deductions":[]}]}"#, "sku"),
        (
            r#"{"lines":[{"sku":"A","ingredients":[{"deductions":[]}]}]}"#,
            "sku",
        ),
        (
            r#"{"lines":[{"sku":"A","ingredients":[{"sku":"ING","deductions":[{"qty":1}]}]}]}"#,
            "location_id",
        ),
        (
            r#"{"lines":[{"sku":"A","ingredients":[{"sku":"ING","deductions":[{"location_id":"loc-1"}]}]}]}"#,
            "qty",
        ),
        (
            r#"{"lines":[{"sku":"A","tracks_inventory":true,"deductions":[{"qty":1}]}]}"#,
            "location_id",
        ),
        (
            r#"{"lines":[{"sku":"A","tracks_inventory":true,"deductions":[{"location_id":"loc-1"}]}]}"#,
            "qty",
        ),
    ];
    for (json, field) in cases {
        let conn = fresh();
        let s = store(&conn);
        let sale = seed_pending_sale(&conn, "VOID-MALFORMED");
        conn.execute(
            "UPDATE sales SET deduction_locations = ?1 WHERE id = ?2",
            rusqlite::params![json, sale.id],
        )
        .unwrap();
        let before = sale_status_version(&conn, &sale.id);
        let audits_before = audit_count(&conn);

        let err = s.void_pending_sale(&sale.id).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field: f, .. } if f == *field),
            "{json}: expected Validation on {field}, got {err:?}"
        );
        assert_eq!(sale_status_version(&conn, &sale.id), before, "{json}");
        assert_eq!(audit_count(&conn), audits_before, "{json}");
    }
}

/// A refunded pending sale was paid for and partly returned: expiring it
/// as stale would credit the refunded units a second time. The void
/// refuses, and the reaper skips it while still voiding a genuinely
/// stale sibling in the same batch.
#[test]
fn refunded_pending_sale_refuses_void_and_reaper_skips_it() {
    let conn = fresh();
    let s = store(&conn);
    let refunded = seed_pending_sale(&conn, "REAP-REFUNDED");
    let stale = seed_pending_sale(&conn, "REAP-STALE");
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at) \
         VALUES ('refund-reap-1', ?1, 500, 'USD', 'returned', '', 'cashier-9', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![refunded.id],
    )
    .unwrap();
    let past = "2000-01-01T00:00:00.000Z";
    conn.execute(
        "UPDATE sales SET pending_expires_at = ?1 WHERE id IN (?2, ?3)",
        rusqlite::params![past, refunded.id, stale.id],
    )
    .unwrap();

    let err = s.void_pending_sale(&refunded.id).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "refunded pending void: got {err:?}"
    );
    assert_eq!(sale_status_version(&conn, &refunded.id).0, "pending");

    let reaped = s.reap_stale_pending_sales().unwrap();
    assert_eq!(reaped, 1, "only the unrefunded stale sale is reaped");
    assert_eq!(sale_status_version(&conn, &refunded.id).0, "pending");
    assert_eq!(sale_status_version(&conn, &stale.id).0, "voided");
}

/// `void_sale` is ACTIVE-only: a pending sale (payment not captured)
/// refuses through this door too — its reversal is `void_pending_sale`,
/// which credits stock — and the refusal writes no audit or outbox row.
#[test]
fn void_sale_refuses_a_pending_sale_and_writes_nothing() {
    let conn = fresh();
    let s = store(&conn);
    let sale = seed_pending_sale(&conn, "VOID-PENDING-DOOR");
    let before = sale_status_version(&conn, &sale.id);
    let audits_before = audit_count(&conn);

    let err = s
        .void_sale(&sale.id, "cashier-9", "wrong door")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "pending void_sale: got {err:?}"
    );
    assert_eq!(sale_status_version(&conn, &sale.id), before);
    assert_eq!(audit_count(&conn), audits_before);
    assert_eq!(queue_rows(&conn, "void_sale"), 0);
}

/// MONEY-04 parity on the shortfall door: a negative split and a
/// gift-card tender both refuse before any write, exactly as the main
/// checkout door refuses them — the retry door must not become the
/// soft way to record money no tender actually paid.
#[test]
fn shortfall_door_refuses_negative_split_and_gift_card_tenders() {
    // Negative split that still sums to the total.
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-NEG-SPLIT");
    let sale = single_line_sale("SF-NEG-SPLIT", Some("cashier-2"));
    let splits = vec![
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: 1200,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
        crate::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: -200,
            gateway_reference: None,
            gateway_status: None,
            gateway_response: None,
            idempotency_key: None,
        },
    ];
    let err = s
        .complete_sale_with_resolved_shortfalls(&sale, None, &splits, "cashier-2", None, &[], &[])
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "payments",
                ..
            }
        ),
        "negative split: got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0);

    // Gift-card tender: refused on this door (ADR-82), nothing written.
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-GIFT");
    let sale = single_line_sale("SF-GIFT", Some("cashier-2"));
    let splits = vec![crate::PaymentSplitArg {
        method: "gift_card".into(),
        amount_minor: 1000,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }];
    let err = s
        .complete_sale_with_resolved_shortfalls(&sale, None, &splits, "cashier-2", None, &[], &[])
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "payment_method",
                ..
            }
        ),
        "gift-card tender: got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0);
}

/// A cashier resolution naming the workspace instance resolves the
/// primary location through that instance and deducts at the resolved
/// allocation; the recorded provenance names the location credited on
/// a later void.
#[test]
fn shortfall_resolution_with_workspace_instance_deducts_at_allocation() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-RESOLVED");
    let sale = single_line_sale("SF-RESOLVED", Some("cashier-2"));
    let loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let resolutions = vec![crate::sale_deduction::ResolvedShortfall {
        sku: "SF-RESOLVED".to_string(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from(loc),
            qty: 1,
        }],
    }];

    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            Some("default"),
            &tender(1000),
            "cashier-2",
            None,
            &resolutions,
            &[],
        )
        .unwrap();
    assert_eq!(result.sale_id, sale.id);
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE location_id = ?1 AND item_id = (SELECT id FROM products WHERE sku = 'SF-RESOLVED')",
            rusqlite::params![loc],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, 9, "the resolved allocation deducts one unit");
    let provenance: String = conn
        .query_row(
            "SELECT deduction_locations FROM sales WHERE id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(provenance.contains(loc), "provenance: {provenance}");
}

/// Kitchen contract on the shortfall door: a BOM ingredient the route
/// cannot fully cover deducts what the primary location holds, warns
/// with the exact deficit, and still settles; with nothing on hand it
/// warns and deducts nothing rather than blocking the sale.
#[test]
fn shortfall_bom_ingredient_shortfall_warns_and_settles() {
    for (ingredient_stock, expected_deducted) in [(2_i64, 2_i64), (0, 0)] {
        let conn = fresh();
        let s = store(&conn);
        // Service parent (does not track inventory) + retail ingredient.
        let parent_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
             VALUES (?1, 'SF-DISH', 'SF-DISH', 1000, 'USD', 'service')",
            rusqlite::params![parent_id],
        )
        .unwrap();
        let ingredient_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
             VALUES (?1, 'SF-ING', 'SF-ING', 100, 'USD', 'retail')",
            rusqlite::params![ingredient_id],
        )
        .unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
            rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                ingredient_id,
                crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                ingredient_stock
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required, unit) \
             VALUES (?1, ?2, ?3, 3, 'pcs')",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                parent_id,
                ingredient_id
            ],
        )
        .unwrap();

        let sale = single_line_sale("SF-DISH", Some("cashier-2"));
        let result = s
            .complete_sale_with_resolved_shortfalls(
                &sale,
                None,
                &tender(1000),
                "cashier-2",
                None,
                &[],
                &[],
            )
            .unwrap();

        assert_eq!(result.stock_warnings.len(), 1, "stock {ingredient_stock}");
        let warning = &result.stock_warnings[0];
        assert_eq!(warning.requested_qty, 3);
        assert_eq!(warning.qty_available, ingredient_stock);
        assert_eq!(warning.deficit, 3 - ingredient_stock);
        let remaining: i64 = conn
            .query_row(
                "SELECT qty FROM stock_summary WHERE item_id = ?1",
                rusqlite::params![ingredient_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(remaining, ingredient_stock - expected_deducted);
        assert_eq!(sale_status_version(&conn, &sale.id).0, "completed");
    }
}

/// MONEY-03 overflow parity: an ingredient requirement that overflows
/// `qty × quantity_required` refuses as Validation on `qty` before any
/// sale row is written, instead of wrapping into a small deduction.
#[test]
fn shortfall_bom_requirement_overflow_refuses_before_any_write() {
    let conn = fresh();
    let s = store(&conn);
    let parent_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'SF-OF-DISH', 'SF-OF-DISH', 1000, 'USD', 'service')",
        rusqlite::params![parent_id],
    )
    .unwrap();
    let ingredient_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'SF-OF-ING', 'SF-OF-ING', 100, 'USD', 'retail')",
        rusqlite::params![ingredient_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required, unit) \
         VALUES (?1, ?2, ?3, ?4, 'pcs')",
        rusqlite::params![
            uuid::Uuid::now_v7().to_string(),
            parent_id,
            ingredient_id,
            i64::MAX
        ],
    )
    .unwrap();

    let mut sale = single_line_sale("SF-OF-DISH", Some("cashier-2"));
    sale.lines[0].qty = 2;
    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "qty", .. }),
        "ingredient overflow: got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0);
}

/// A line whose unit-price currency bytes are not UTF-8 refuses inside
/// the settlement transaction and rolls the whole sale back — the
/// header currency being valid does not launder a corrupt line.
#[test]
fn garbage_line_currency_refuses_shortfall_settlement() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "SF-GARBAGE-LINE");
    let mut sale = single_line_sale("SF-GARBAGE-LINE", Some("cashier-2"));
    sale.lines[0].unit_price.currency = Currency([0xFF, 0xFE, 0xFD]);

    let err = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(1000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "garbage line currency: got {err:?}"
    );
    assert_eq!(sale_count(&conn), 0, "the settlement rolls back whole");
}

/// Finalizing a pending sale that was refunded in full accrues no
/// lifetime spend: the customer got every minor unit back, so the
/// completion must not credit spend (or points) for it.
#[test]
fn finalize_fully_refunded_pending_sale_accrues_no_spend() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at, total_spent_minor) \
         VALUES ('c-full-refund', 'Customer', '2026-01-01', '2026-01-01', 700)",
        [],
    )
    .unwrap();
    let sale = seed_pending_sale(&conn, "FIN-FULL-REFUND");
    conn.execute(
        "UPDATE sales SET customer_id = 'c-full-refund' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at) \
         VALUES ('refund-full-1', ?1, 1000, 'USD', 'returned', '', 'cashier-9', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![sale.id],
    )
    .unwrap();

    s.finalize_sale(&sale.id).unwrap();

    assert_eq!(sale_status_version(&conn, &sale.id).0, "completed");
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'c-full-refund'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 700, "a fully refunded sale accrues nothing");
}

// ── Twin of c80518043: planned deductions compose on this door too ──

/// Seed one ingredient (10 on hand) plus two dishes whose recipes each
/// need 2 per unit, mirroring the checkout-door fixture in
/// `sales_checkout_tests.rs`. Returns the ingredient product id.
fn seed_shared_ingredient_dishes(conn: &Connection, s: &Store<'_>) -> String {
    let ing_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'RAW-CHEESE-SF', 'Cheese', 100, 'USD', 'retail')",
        rusqlite::params![ing_id],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type) VALUES (?1, 'Default', 'store')",
        rusqlite::params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 10)",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    for (sku, name) in [("DISH-SF-A", "Dish A"), ("DISH-SF-B", "Dish B")] {
        let dish_id = uuid::Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
             VALUES (?1, ?2, ?3, 1000, 'USD', 'restaurant')",
            rusqlite::params![dish_id, sku, name],
        )
        .unwrap();
        s.set_recipe(
            &dish_id,
            &[crate::recipe::RecipeIngredientInput {
                ingredient_product_id: ing_id.clone(),
                quantity_required: 2,
                unit: "pcs".to_string(),
            }],
        )
        .expect("set_recipe must succeed");
    }
    ing_id
}

fn cheese_remaining(conn: &Connection, ing_id: &str) -> i64 {
    conn.query_row(
        "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
        rusqlite::params![ing_id, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
        |r| r.get(0),
    )
    .unwrap()
}

/// Two unresolved dishes sharing one ingredient on the shortfall-retry
/// door: each needs 8 of 10 alone, together 16. Phase 1 used to plan
/// -8 + -8 against the untouched DB stock and let `adjust_stock_batch`
/// refuse the whole sale — blocking a menu order the kitchen contract
/// (and the checkout door since c80518043) says must proceed with a
/// warning, deducting what is available.
#[test]
fn shortfall_door_two_dishes_sharing_ingredient_deducts_available_and_warns() {
    let conn = fresh();
    let s = store(&conn);
    let ing_id = seed_shared_ingredient_dishes(&conn, &s);

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("DISH-SF-A"), 4, price(1000)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("DISH-SF-B"), 4, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(8000),
            "cashier-2",
            None,
            &[],
            &[],
        )
        .expect("shared-ingredient shortfall must warn, not block the menu order");

    assert_eq!(
        result.stock_warnings.len(),
        1,
        "{:?}",
        result.stock_warnings
    );
    let warning = &result.stock_warnings[0];
    assert_eq!(warning.sku, "RAW-CHEESE-SF");
    assert_eq!(warning.requested_qty, 8);
    assert_eq!(
        warning.qty_available, 2,
        "second dish sees stock net of the first dish's planned deduction"
    );
    assert_eq!(warning.deficit, 6);
    assert_eq!(
        cheese_remaining(&conn, &ing_id),
        0,
        "all 10 available cheese deducted exactly once"
    );
    assert_eq!(sale_count(&conn), 1);
}

/// Cross-arm composition: a cashier-resolved retail line for the
/// ingredient itself (6 of 10) plus an unresolved dish needing 8 of
/// the same ingredient. The dish must see 4 net, warn, and settle —
/// not plan 8 against untouched stock and die in Phase 2.
#[test]
fn shortfall_door_resolved_line_and_dish_share_ingredient_stock() {
    let conn = fresh();
    let s = store(&conn);
    let ing_id = seed_shared_ingredient_dishes(&conn, &s);

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("RAW-CHEESE-SF"), 6, price(100)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("DISH-SF-A"), 4, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    let resolutions = vec![crate::sale_deduction::ResolvedShortfall {
        sku: "RAW-CHEESE-SF".to_string(),
        allocations: vec![crate::sale_deduction::LocationAllocation {
            location_id: crate::inventory::LocationId::from(
                crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            ),
            qty: 6,
        }],
    }];
    let result = s
        .complete_sale_with_resolved_shortfalls(
            &sale,
            None,
            &tender(4600),
            "cashier-2",
            None,
            &resolutions,
            &[],
        )
        .expect("dish shortfall after a resolved line must warn, not block");

    assert_eq!(
        result.stock_warnings.len(),
        1,
        "{:?}",
        result.stock_warnings
    );
    assert_eq!(result.stock_warnings[0].requested_qty, 8);
    assert_eq!(
        result.stock_warnings[0].qty_available, 4,
        "dish sees stock net of the resolved line's planned deduction"
    );
    assert_eq!(result.stock_warnings[0].deficit, 4);
    assert_eq!(cheese_remaining(&conn, &ing_id), 0);
    assert_eq!(sale_count(&conn), 1);
}

/// Duplicate retail lines on this door, resolved and unresolved: the
/// second line's Phase-1 check must see stock net of the first
/// (available 4, requested +6) and refuse there — not slip Phase 1
/// line-by-line and surface Phase 2's signed-delta refusal.
#[test]
fn shortfall_door_duplicate_retail_lines_compose_in_phase_one() {
    for resolved in [false, true] {
        let conn = fresh();
        let s = store(&conn);
        seed_stocked_product(&conn, "SF-DUP");

        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new("SF-DUP"), 6, price(1000)))
            .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        let mut second = sale.lines[0].clone();
        second.id = uuid::Uuid::now_v7().to_string();
        second.line_position = 2;
        sale.lines.push(second);
        sale.total = price(12000);

        let resolutions = if resolved {
            vec![crate::sale_deduction::ResolvedShortfall {
                sku: "SF-DUP".to_string(),
                allocations: vec![crate::sale_deduction::LocationAllocation {
                    location_id: crate::inventory::LocationId::from(
                        crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                    ),
                    qty: 6,
                }],
            }]
        } else {
            vec![]
        };
        let err = s
            .complete_sale_with_resolved_shortfalls(
                &sale,
                None,
                &tender(12000),
                "cashier-2",
                None,
                &resolutions,
                &[],
            )
            .expect_err("6 + 6 against 10 on hand must refuse");
        let CoreError::InsufficientStockAtLocation {
            sku,
            requested_delta,
            available_qty,
            ..
        } = err
        else {
            panic!("expected InsufficientStockAtLocation, got {err:?}");
        };
        assert_eq!(sku, "SF-DUP");
        assert_eq!(
            requested_delta, 6,
            "Phase 1 reports the requested qty (resolved={resolved})"
        );
        assert_eq!(
            available_qty, 4,
            "second line sees stock net of the first (resolved={resolved})"
        );
        assert_eq!(sale_count(&conn), 0);
    }
}

// ── ADR-89 capture seats (shortfall / voids) ────────────────────

fn webhook_events(conn: &Connection) -> Vec<(String, String, String)> {
    conn.prepare("SELECT type, entity_id, body FROM webhook_events ORDER BY type, entity_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

/// Events of one type only. A stock-deducting sale also captures
/// `stock.changed` (ADR-89 section 9), so the total row count is
/// not the count of any one sale event.
fn webhook_events_of_type(conn: &Connection, event_type: &str) -> Vec<(String, String, String)> {
    webhook_events(conn)
        .into_iter()
        .filter(|event| event.0 == event_type)
        .collect()
}

#[test]
fn shortfall_retry_captures_completed_sale_completed_once() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "WH-SHORTFALL-SKU");
    let sale = single_line_sale("WH-SHORTFALL-SKU", Some("cashier-2"));
    s.complete_sale_with_resolved_shortfalls(
        &sale,
        None,
        &tender(1000),
        "cashier-2",
        None,
        &[],
        &[],
    )
    .unwrap();
    let completed = webhook_events_of_type(&conn, "sale.completed");
    assert_eq!(completed.len(), 1, "{completed:?}");
    assert_eq!(completed[0].1, sale.id);
    let body: serde_json::Value = serde_json::from_str(&completed[0].2).unwrap();
    assert_eq!(body["data"]["status"], "completed");
    // The deduction itself announces too (ADR-89 section 9): one
    // stock.changed for the sold line, absolute qty after the sale.
    let stock = webhook_events_of_type(&conn, "stock.changed");
    assert_eq!(stock.len(), 1, "{stock:?}");
    let stock_body: serde_json::Value = serde_json::from_str(&stock[0].2).unwrap();
    assert_eq!(stock_body["data"]["sku"], "WH-SHORTFALL-SKU");
    assert_eq!(stock_body["data"]["delta"], -1);
    assert_eq!(stock_body["data"]["qty"], 9);
    assert_eq!(stock_body["data"]["reason"], "sale");
}

#[test]
fn void_sale_captures_sale_voided_from_active() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("WH-VOID"), 1, price(1000)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.update_sale_status(&sale.id, crate::SaleStatus::Active)
        .unwrap();
    assert_eq!(
        webhook_events(&conn).len(),
        0,
        "legacy create + status helper capture nothing"
    );
    s.void_sale(&sale.id, "user-2", "customer request").unwrap();
    let events = webhook_events(&conn);
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].0, "sale.voided");
    assert_eq!(events[0].1, sale.id);
    let body: serde_json::Value = serde_json::from_str(&events[0].2).unwrap();
    assert_eq!(body["data"]["from_status"], "active");
}

#[test]
fn void_pending_sale_captures_once_and_second_call_adds_no_event() {
    let conn = fresh();
    let s = store(&conn);
    seed_stocked_product(&conn, "WH-VOID-PENDING");
    let sale = single_line_sale("WH-VOID-PENDING", Some("cashier-1"));
    s.complete_sale_deduction(&sale, None, &tender(1000), "cashier-1", None)
        .unwrap();
    assert_eq!(
        webhook_events_of_type(&conn, "sale.completed").len(),
        1,
        "checkout capture"
    );
    s.void_pending_sale(&sale.id).unwrap();
    let voided_events = webhook_events_of_type(&conn, "sale.voided");
    assert_eq!(voided_events.len(), 1, "{voided_events:?}");
    let voided = &voided_events[0];
    assert_eq!(voided.1, sale.id);
    let body: serde_json::Value = serde_json::from_str(&voided.2).unwrap();
    assert_eq!(body["data"]["from_status"], "pending");
    // Second call: the pending row is gone, so the door refuses
    // (NotFound) rather than re-voiding; either way no second event.
    // The CAS rows==0 arm inside is the idempotent-Ok race path.
    let total_before_retry = webhook_events(&conn).len();
    assert!(s.void_pending_sale(&sale.id).is_err());
    assert_eq!(
        webhook_events_of_type(&conn, "sale.voided").len(),
        1,
        "no second voided event"
    );
    assert_eq!(
        webhook_events(&conn).len(),
        total_before_retry,
        "the refused retry captures nothing at all"
    );
}

#[test]
fn find_stale_pending_sales_judges_instants_and_fails_closed_on_garbage() {
    // Inclusive boundary (at the expiry instant not yet stale) is the
    // seam's; here the door-level shapes: past is stale, future and
    // NULL are not, an unparseable stored expiry is stale (the old
    // text comparison let `zzz` hold its reservation forever), and an
    // offset spelling is judged as the instant it names.
    let conn = fresh();
    let s = store(&conn);
    let past = seed_pending_sale(&conn, "STALE-PAST");
    let future = seed_pending_sale(&conn, "STALE-FUTURE");
    let never = seed_pending_sale(&conn, "STALE-NULL");
    let garbage = seed_pending_sale(&conn, "STALE-GARBAGE");
    let offset = seed_pending_sale(&conn, "STALE-OFFSET");
    let now = chrono::Utc::now();
    let fmt =
        |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // One hour ago, spelled at +07:00: the text sorts hours ahead of
    // `now`, the instant is past.
    let offset_past = (now - chrono::Duration::hours(1))
        .with_timezone(&chrono::FixedOffset::east_opt(7 * 3600).unwrap())
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    for (sale, expiry) in [
        (&past, Some(fmt(now - chrono::Duration::minutes(1)))),
        (&future, Some(fmt(now + chrono::Duration::minutes(30)))),
        (&never, None),
        (&garbage, Some("zzz".to_string())),
        (&offset, Some(offset_past)),
    ] {
        conn.execute(
            "UPDATE sales SET pending_expires_at = ?1 WHERE id = ?2",
            rusqlite::params![expiry, sale.id],
        )
        .unwrap();
    }
    let mut stale = s.find_stale_pending_sales().unwrap();
    stale.sort();
    let mut expected = vec![past.id.clone(), garbage.id.clone(), offset.id.clone()];
    expected.sort();
    assert_eq!(stale, expected);
}

#[test]
fn finalize_sale_posts_journal_when_revenue_mapping_is_configured() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-DEFAULT");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('cash-default', 'default', '1000', 'Cash', 'asset', 'USD'),
                ('sales-default', 'default', '4000', 'Sales', 'revenue', 'USD');
         INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id)
         VALUES ('map-revenue-default', 'default', 'USD', 'revenue', '', 'sales-default'),
                ('map-cash-default', 'default', 'USD', 'tender', 'cash', 'cash-default');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-default', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    store(&conn).finalize_sale(&sale.id).unwrap();

    assert_eq!(sale_status_version(&conn, &sale.id).0, "completed");
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE source_type = 'sale' AND source_id = ?1",
            rusqlite::params![sale.id],
            |row| row.get::<_, i64>(0),
        )
        .unwrap(),
        1
    );
}

#[test]
fn finalize_sale_skips_ledger_when_tenant_is_unconfigured() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-UNCONFIGURED");
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-unconfigured', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    store(&conn).finalize_sale(&sale.id).unwrap();

    assert_eq!(sale_status_version(&conn, &sale.id).0, "completed");
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn finalize_sale_rolls_back_when_configured_tender_mapping_is_missing() {
    let conn = fresh();
    let sale = seed_pending_sale(&conn, "FIN-GL-CONFIGURED-MISSING");
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency)
         VALUES ('sales-configured-missing', 'default', '4000', 'Sales', 'revenue', 'USD');
         INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id)
         VALUES ('map-revenue-configured-missing', 'default', 'USD', 'revenue', '', 'sales-configured-missing');",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('payment-configured-missing', ?1, 'cash', 1000, 'USD', datetime('now'))",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let error = store(&conn).finalize_sale(&sale.id).unwrap_err();

    assert!(error.to_string().contains("ledger"));
    assert_eq!(sale_status_version(&conn, &sale.id).0, "pending");
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

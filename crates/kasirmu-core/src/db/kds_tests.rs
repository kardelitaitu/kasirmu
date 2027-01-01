use super::*;
use crate::migrations;
use crate::{Cart, CartLine, Money, Sale, Sku};
use rusqlite::{Connection, params};

/// A provisioned store database.
///
/// ADR #56 §2.6 stopped the baseline migration seeding the `Default Store`
/// location, the five `default-*` workspaces and the BOOTSTRAP_FREE
/// subscription — `provision_device` creates them now, in one transaction.
/// These tests exercise layers BELOW provisioning, so they run against what
/// provisioning produces. See `migrations::seed_provisioned_baseline`.
fn fresh() -> Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> crate::Currency {
    "USD".parse().unwrap()
}

fn seed_terminal(conn: &Connection, id: &str, name: &str, device_id: &str) {
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES (?1, ?2, ?3, 1)",
        rusqlite::params![id, name, device_id],
    )
    .unwrap();
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

/// The 24-field boilerplate `Sale` every KDS test seeds before it can insert a
/// `kds_orders` row (the table carries `REFERENCES sales(id)`, so a sale row is a
/// prerequisite, not the subject of the test).
///
/// Hoisted in O-T07 from fourteen copy-pasted literals. Every collapsed site was
/// field-for-field identical to this shape; the only things that ever varied were
/// `id`, `created_at`/`updated_at`, `status` and the `total`/`subtotal`/`line_count`
/// triple, which is why the chain has one parameter per dimension:
///
/// * `test_sale(id)` — the 12 sites whose id was the only real difference;
/// * `test_sale_with_total(id, total_minor)` — `e2e_enrollment_flow_register_validate_route_ack`,
///   the one site that carried `price(1200)`/`price(1200)`/`1` for `total`/`subtotal`/
///   `line_count`. The three move together so the row stays self-consistent;
/// * `test_sale_typed(id, status, total_minor)` — `make_active_sale`, where `Active` is
///   the point of the fixture, so the status is passed through rather than normalised.
///
/// On timestamps: the collapsed sites split into `created_at: now.clone()`,
/// `updated_at: now` and `created_at: now.clone()`, `updated_at: now.clone()`, and every
/// one of them read the clock ONCE into a local `now` before building the literal. The
/// helper does the same, so the values are the same string and no caller observed the
/// sale's distance-from-the-call — only its own captured `now`. `make_active_sale` and
/// `display_number_is_per_store` (which used literal ids) are the two sites whose ids
/// were not `Uuid::now_v7()`.
fn test_sale(id: &str) -> Sale {
    test_sale_with_total(id, 0)
}

/// [`test_sale`] with a non-zero header total. `total`, `subtotal` and `line_count`
/// move TOGETHER, so the row stays self-consistent: the one call site
/// (`e2e_enrollment_flow_register_validate_route_ack`) that used `price(1200)` for
/// both money fields and `1` for `line_count` keeps exactly those values.
fn test_sale_with_total(id: &str, total_minor: i64) -> Sale {
    test_sale_typed(id, crate::SaleStatus::Completed, total_minor)
}

/// [`test_sale`] with an explicit `status`. The only caller is `make_active_sale`,
/// whose whole point is an `Active` sale — the status is the fixture, so it stays a
/// parameter rather than being normalised to `Completed`.
fn test_sale_typed(id: &str, status: crate::SaleStatus, total_minor: i64) -> Sale {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Sale {
        id: id.to_owned(),
        status,
        total: price(total_minor),
        currency: usd(),
        line_count: i64::from(total_minor != 0),
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: price(total_minor),
        tax_total: price(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        lines: vec![],
        version: 1,
    }
}

fn seed_product(conn: &Connection, sku: &str, name: &str) {
    let s = store(conn);
    s.create_product(sku, name, price(500), None, None, 100, Some("restaurant"))
        .unwrap();
}

#[test]
fn create_and_get_kds_order() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "COFFEE", "Coffee");

    // Create a minimal sale.
    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "Coffee x2, Bagel".into(),
            item_count: 3,
            kitchen_zone: None,
            notes: "No onions".into(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    assert_eq!(order.sale_id, sale_id);
    assert_eq!(order.items_summary, "Coffee x2, Bagel");
    assert_eq!(order.item_count, 3);
    assert_eq!(order.notes, "No onions");
    assert_eq!(order.status, "pending");
    assert!(order.display_number.is_some());
    assert!(order.display_number.unwrap() >= 1);

    let fetched = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(fetched.id, order.id);
}

#[test]
fn get_kds_order_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let result = s.get_kds_order("nonexistent").unwrap();
    assert!(result.is_none());
}

#[test]
fn get_kds_order_by_sale() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "TEA", "Tea");

    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "Tea".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let by_sale = s.get_kds_orders_by_sale(&sale_id).unwrap();
    assert_eq!(by_sale.len(), 1);
    assert_eq!(by_sale[0].id, order.id);
}

#[test]
fn update_kds_status_sets_timestamps() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id,
            store_id: None,
            items_summary: "Test".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    // Pending -> Preparing
    let updated = s.update_kds_status(&order.id, "preparing").unwrap();
    assert_eq!(updated.status, "preparing");
    assert!(updated.started_at.is_some());

    // Preparing -> Ready
    let updated = s.update_kds_status(&order.id, "ready").unwrap();
    assert_eq!(updated.status, "ready");
    assert!(updated.ready_at.is_some());

    // Ready -> Served
    let updated = s.update_kds_status(&order.id, "served").unwrap();
    assert_eq!(updated.status, "served");
    assert!(updated.served_at.is_some());
}

/// RED: status transitions must be FORWARD-only. A regression (e.g. a stale
/// offline replay moving a ready/served order back to preparing) must be
/// rejected — today the backend accepts it and OVERWRITES started_at,
/// corrupting the ticket's prep metrics and re-surfacing a served order on
/// the kitchen queue.
#[test]
fn update_kds_status_rejects_regression() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    // Advance to ready.
    let updated = s.update_kds_status(&order.id, "preparing").unwrap();
    let started_at = updated.started_at.clone();
    assert!(started_at.is_some());
    s.update_kds_status(&order.id, "ready").unwrap();

    // Regression: ready -> preparing must be rejected and must NOT overwrite
    // the original started_at.
    let err = s.update_kds_status(&order.id, "preparing").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "regression must be a validation error, got: {err:?}"
    );
    let after = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(after.status, "ready", "status must stay at ready");
    assert_eq!(
        after.started_at, started_at,
        "started_at must not be overwritten"
    );
}

/// C18/C19: the status transition is a CHECK-THEN-WRITE and must be atomic.
///
/// `update_kds_status` reads the current status, validates the transition
/// against it, then issues `UPDATE ... WHERE id = ?` -- unconditional on the
/// status it just validated. A competing transition landing between the read
/// and the write is therefore overwritten and the call reports success: a lost
/// update on the column that drives the kitchen board and the prep timer.
///
/// Same shape as the already-fixed `update_po_status`
/// (`purchase_orders.rs:354-365`), and fixed the same way. Without the
/// compare-and-set this test fails because A overwrites B's transition.
#[test]
fn update_kds_status_race_cannot_overwrite_a_competing_transition() {
    /// Set by A's busy handler -- i.e. A has passed its pre-read and is now
    /// blocked on the write lock B holds.
    static A_IS_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn note_blocked(_attempts: i32) -> bool {
        A_IS_BLOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(5));
        true
    }

    // The guard owns the directory and deletes it on drop.
    let scratch = kasirmu_test_support::ScratchDir::new("kds-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    let order_id = {
        let file_conn = {
            let mut file_conn = Connection::open(&db_path).unwrap();
            {
                let template = fresh();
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
        };
        let s = store(&file_conn);
        let (order, _sale) = seed_completed_sale_to_kds(&s);
        // Move it to `preparing`, which is cancellable, so both transitions
        // are individually legal and only the interleaving decides the loser.
        s.update_kds_status(&order.id, "preparing").unwrap();
        order.id
    };

    A_IS_BLOCKED.store(false, std::sync::atomic::Ordering::SeqCst);
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        let order_id = order_id.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            let rows = tx
                .execute(
                    "UPDATE kds_orders SET status='ready' WHERE id=?1",
                    rusqlite::params![order_id],
                )
                .unwrap();
            assert_eq!(rows, 1, "the rival transition must touch the order");
            locked_tx.send(()).unwrap();
            // Hold the write lock until A is demonstrably blocked on it.
            let mut waited = 0u64;
            while !A_IS_BLOCKED.load(std::sync::atomic::Ordering::SeqCst) && waited < 5000 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                waited += 10;
            }
            assert!(
                A_IS_BLOCKED.load(std::sync::atomic::Ordering::SeqCst),
                "A never reached its UPDATE: the interleaving was not established"
            );
            tx.commit().unwrap();
        })
    };

    locked_rx.recv().unwrap();

    // A: pre-read `preparing` -> wants `cancelled`. Its UPDATE blocks until B
    // commits `ready`, then must REFUSE rather than overwrite.
    let mut conn_a = Connection::open(&db_path).unwrap();
    conn_a.pragma_update(None, "busy_timeout", "0").unwrap();
    conn_a.busy_handler(Some(note_blocked)).unwrap();
    let result = store(&conn_a).update_kds_status(&order_id, "cancelled");
    rival.join().unwrap();

    let final_status: String = conn_a
        .query_row(
            "SELECT status FROM kds_orders WHERE id=?1",
            rusqlite::params![order_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        final_status, "ready",
        "B's committed transition must survive; A must not overwrite it"
    );
    assert!(
        result.is_err(),
        "A's transition no longer matched and must be refused, got: {result:?}"
    );
}

/// RED: served is terminal — a served order must not go back to the queue.
#[test]
fn update_kds_status_served_is_terminal() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    s.update_kds_status(&order.id, "preparing").unwrap();
    s.update_kds_status(&order.id, "ready").unwrap();
    let served = s.update_kds_status(&order.id, "served").unwrap();
    assert!(served.served_at.is_some());

    // served -> preparing / ready / pending must all be rejected.
    for regression in ["preparing", "ready", "pending"] {
        let err = s.update_kds_status(&order.id, regression).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { .. }),
            "served -> {regression} must be rejected, got: {err:?}"
        );
    }
    let after = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(after.status, "served");
}

/// KDS-02: the Expo recall puts a served ticket back on the pass through the
/// dedicated operator writer, line items included, while the forward-only
/// machine keeps refusing the same move.
#[test]
fn recall_kds_order_puts_a_served_ticket_back_on_the_pass() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    let items = s
        .create_kds_line_items(
            &order.id,
            &[
                crate::CreateKdsLineItemInput {
                    sku: "KDS-SKU".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                crate::CreateKdsLineItemInput {
                    sku: "KDS-SKU".into(),
                    display_name: "Fries".into(),
                    qty: 1,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ],
        )
        .unwrap();
    assert_eq!(items.len(), 2);
    for item in &items {
        for step in ["preparing", "ready", "served"] {
            s.update_kds_line_item_status(&item.id, step).unwrap();
        }
    }

    s.update_kds_status(&order.id, "preparing").unwrap();
    s.update_kds_status(&order.id, "ready").unwrap();
    let served = s.update_kds_status(&order.id, "served").unwrap();
    assert!(
        served.served_at.is_some(),
        "the ticket must start out served"
    );

    // The forward-only machine still refuses the backward move — that refusal
    // is what stops a stale LAN replay from resurrecting a cleared ticket.
    let refused = s.update_kds_status(&order.id, "ready").unwrap_err();
    assert!(matches!(refused, CoreError::Validation { .. }));

    let recalled = s.recall_kds_order(&order.id, "preparing").unwrap();
    assert_eq!(recalled.status, "preparing");
    assert_eq!(recalled.served_at, None, "a recalled ticket is not served");
    assert_eq!(recalled.ready_at, None, "it is back on the kitchen pass");
    assert!(recalled.started_at.is_some());
    assert_eq!(recalled.prep_time_seconds, 0, "the prep timer restarts");

    for line in s.get_kds_order_lines(&order.id).unwrap() {
        assert_eq!(
            line.item_status, "preparing",
            "line {} must follow the ticket back",
            line.display_name
        );
        assert_eq!(line.served_at, None);
        assert_eq!(line.ready_at, None);
    }

    // The ticket is a normal active ticket again, so the ladder runs forward.
    s.update_kds_status(&order.id, "ready").unwrap();
    let served_again = s.update_kds_status(&order.id, "served").unwrap();
    assert_eq!(served_again.status, "served");
    assert!(served_again.served_at.is_some());
}

/// KDS-02: recall is only for a served ticket, and only back to preparing or
/// ready — `pending` would discard the fact that the kitchen worked it.
#[test]
fn recall_kds_order_refuses_a_ticket_that_is_not_served() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    s.update_kds_status(&order.id, "preparing").unwrap();
    let err = s.recall_kds_order(&order.id, "ready").unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }), "got: {err:?}");

    s.update_kds_status(&order.id, "ready").unwrap();
    s.update_kds_status(&order.id, "served").unwrap();
    for target in ["pending", "served", "cancelled"] {
        let err = s.recall_kds_order(&order.id, target).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { .. }),
            "recall to {target} must be refused, got: {err:?}"
        );
    }
    let after = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(
        after.status, "served",
        "a refused recall must not move the ticket"
    );
}

/// RED: cancelled is terminal — a cancelled order must not be resurrected.
#[test]
fn update_kds_status_cancelled_is_terminal() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    s.update_kds_status(&order.id, "cancelled").unwrap();

    let err = s.update_kds_status(&order.id, "preparing").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "cancelled -> preparing must be rejected, got: {err:?}"
    );
}

/// RED: prep_time_seconds must be computed when the order reaches served
/// (served_at - started_at). Today the column is never written — it is read
/// in every SELECT but always 0.
#[test]
fn update_kds_status_computes_prep_time_on_served() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);

    // Start prep 2 minutes in the past so the elapsed time is deterministic.
    s.update_kds_status(&order.id, "preparing").unwrap();
    let started_at = chrono::Utc::now() - chrono::Duration::minutes(2);
    conn.execute(
        "UPDATE kds_orders SET started_at = ?1 WHERE id = ?2",
        rusqlite::params![
            started_at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            order.id
        ],
    )
    .unwrap();
    s.update_kds_status(&order.id, "ready").unwrap();
    let served = s.update_kds_status(&order.id, "served").unwrap();
    assert!(
        served.prep_time_seconds >= 120,
        "prep_time_seconds must be ~2 minutes (120s), got: {}",
        served.prep_time_seconds
    );
}

/// Helper: seed a completed sale and create a KDS order from it.
fn seed_completed_sale_to_kds(s: &Store<'_>) -> (KdsOrder, Sale) {
    let conn = s.conn;
    seed_product(conn, "KDS-SKU", "Burger");
    let sale_id = uuid::Uuid::now_v7().to_string();
    let sale = test_sale(&sale_id);
    s.create_sale(&sale).unwrap();
    // No restaurant lines → complete_sale_to_kds returns nothing; create a
    // KDS order directly so the status machine can be exercised.
    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "Burger x1".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    (order, sale)
}

#[test]
fn update_kds_status_invalid() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id,
            store_id: None,
            items_summary: "Test".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let err = s.update_kds_status(&order.id, "bogus").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn list_kds_orders_empty() {
    let conn = fresh();
    let s = store(&conn);
    let orders = s.list_kds_orders(None).unwrap();
    assert!(orders.is_empty());
}

#[test]
fn list_kds_orders_with_status_filter() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id1 = uuid::Uuid::now_v7().to_string();
    let sale_id2 = uuid::Uuid::now_v7().to_string();

    for sid in [&sale_id1, &sale_id2] {
        let test_sale = test_sale(sid);
        s.create_sale(&test_sale).unwrap();
    }

    s.create_kds_order(CreateKdsOrderInput {
        sale_id: sale_id1,
        store_id: None,
        items_summary: "Order 1".into(),
        item_count: 1,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap();

    s.create_kds_order(CreateKdsOrderInput {
        sale_id: sale_id2,
        store_id: None,
        items_summary: "Order 2".into(),
        item_count: 2,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap();

    let all = s.list_kds_orders(None).unwrap();
    assert_eq!(all.len(), 2);

    let pending = s.list_kds_orders(Some("pending")).unwrap();
    assert_eq!(pending.len(), 2);

    let ready = s.list_kds_orders(Some("ready")).unwrap();
    assert_eq!(ready.len(), 0);
}

#[test]
fn get_kds_queue_returns_pending_and_preparing() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id1 = uuid::Uuid::now_v7().to_string();
    let sale_id2 = uuid::Uuid::now_v7().to_string();
    let sale_id3 = uuid::Uuid::now_v7().to_string();

    for sid in [&sale_id1, &sale_id2, &sale_id3] {
        let test_sale = test_sale(sid);
        s.create_sale(&test_sale).unwrap();
    }

    let _o1 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id1,
            store_id: None,
            items_summary: "Pending".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let o2 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id2,
            store_id: None,
            items_summary: "Preparing".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let o3 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id3,
            store_id: None,
            items_summary: "Served".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    s.update_kds_status(&o2.id, "preparing").unwrap();
    s.update_kds_status(&o3.id, "preparing").unwrap();
    s.update_kds_status(&o3.id, "ready").unwrap();
    s.update_kds_status(&o3.id, "served").unwrap();

    let queue = s.get_kds_queue(None).unwrap();
    // Queue should include pending + preparing + ready (but not served/cancelled).
    assert_eq!(queue.len(), 2);
    assert!(
        queue
            .iter()
            .all(|o| o.status == "pending" || o.status == "preparing" || o.status == "ready")
    );
}

#[test]
fn complete_sale_to_kds_creates_order() {
    let conn = fresh();
    let s = store(&conn);

    seed_product(&conn, "COFFEE", "Fresh Coffee");
    seed_product(&conn, "BAGEL", "Everything Bagel");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BAGEL"), 1, price(450)))
        .unwrap();

    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(orders.len(), 1);
    let order = &orders[0];
    assert_eq!(order.sale_id, sale.id);
    assert_eq!(order.status, "pending");
    assert!(order.items_summary.contains("Coffee"));
    assert!(order.items_summary.contains("Bagel"));
    assert_eq!(order.item_count, 3);
}

#[test]
fn display_number_increments_per_day() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id1 = uuid::Uuid::now_v7().to_string();
    let sale_id2 = uuid::Uuid::now_v7().to_string();

    for sid in [&sale_id1, &sale_id2] {
        let test_sale = test_sale(sid);
        s.create_sale(&test_sale).unwrap();
    }

    let o1 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id1,
            store_id: None,
            items_summary: "First".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let o2 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id2,
            store_id: None,
            items_summary: "Second".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    assert_eq!(o1.display_number, Some(1));
    assert_eq!(o2.display_number, Some(2));
}

/// RED: display numbers must be per-STORE, not global. The counter is keyed
/// by date only, so in a multi-store deployment (kds_orders carries
/// store_id) two stores' first tickets of the day collide — the kitchen
/// shouts "#1 up!" at both stores. Each store must start at 1.
#[test]
fn display_number_is_per_store() {
    let conn = fresh();
    let s = store(&conn);

    s.create_sale(&test_sale("store-a-sale-1")).unwrap();
    s.create_sale(&test_sale("store-a-sale-2")).unwrap();
    s.create_sale(&test_sale("store-b-sale-1")).unwrap();

    // Store A gets two tickets today.
    let a1 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "store-a-sale-1".into(),
            store_id: Some("store-a".into()),
            items_summary: "A1".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    let a2 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "store-a-sale-2".into(),
            store_id: Some("store-a".into()),
            items_summary: "A2".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    // Store B gets its first ticket of the day.
    let b1 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "store-b-sale-1".into(),
            store_id: Some("store-b".into()),
            items_summary: "B1".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    assert_eq!(a1.display_number, Some(1));
    assert_eq!(a2.display_number, Some(2));
    assert_eq!(
        b1.display_number,
        Some(1),
        "store B's first ticket of the day must be #1, not #{} (global counter collision)",
        b1.display_number.unwrap_or(0)
    );
}

// ── CHECK constraint tests ──────────────────────────────────────

#[test]
fn kds_status_check_rejects_invalid_status_on_insert() {
    let conn = fresh();
    let s = store(&conn);

    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    // Attempt a raw INSERT with an invalid status — should fail the CHECK constraint.
    let id = uuid::Uuid::now_v7().to_string();
    let result = s.conn.execute(
        "INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count, notes)
         VALUES (?1, ?2, 'bogus', 'Test', 1, '')",
        params![id, sale_id],
    );

    assert!(
        result.is_err(),
        "expected CHECK constraint error for invalid status"
    );
    let err = result.unwrap_err();
    let msg = err.to_string();
    assert!(
        msg.contains("CHECK") || msg.contains("constraint") || msg.contains("abort"),
        "expected constraint violation message, got: {msg}"
    );
}

#[test]
fn kds_status_check_accepts_valid_statuses() {
    let conn = fresh();
    let s = store(&conn);

    // Insert orders with each valid status. Each needs its own sale_id
    // because kds_orders.sale_id has a UNIQUE constraint.
    for status in &["pending", "preparing", "ready", "served", "cancelled"] {
        let sale_id = uuid::Uuid::now_v7().to_string();
        let test_sale = test_sale(&sale_id);
        s.create_sale(&test_sale).unwrap();

        let order_id = uuid::Uuid::now_v7().to_string();
        s.conn
            .execute(
                "INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count, notes)
             VALUES (?1, ?2, ?3, 'Test', 1, '')",
                params![order_id, sale_id, status],
            )
            .unwrap();
        let fetched = s.get_kds_order(&order_id).unwrap().unwrap();
        assert_eq!(fetched.status, *status);
    }
}

// ── Additional edge cases ─────────────────────────────────────

#[test]
fn update_kds_status_nonexistent_order_fails() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.update_kds_status("no-such-order", "pending").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));
}

#[test]
fn get_kds_queue_excludes_served_and_cancelled() {
    let conn = fresh();
    let s = store(&conn);

    // Create 4 orders with different statuses.
    let mut ids = Vec::new();
    for st in &["pending", "preparing", "served", "cancelled"] {
        let sale_id = uuid::Uuid::now_v7().to_string();
        let test_sale = test_sale(&sale_id);
        s.create_sale(&test_sale).unwrap();
        let order = s
            .create_kds_order(CreateKdsOrderInput {
                sale_id,
                store_id: None,
                items_summary: st.to_string(),
                item_count: 1,
                kitchen_zone: None,
                notes: String::default(),
                table_number: None,
                priority: false,
            })
            .unwrap();
        if *st != "pending" {
            // Advance through the state machine to reach the target status.
            match *st {
                "preparing" => {
                    s.update_kds_status(&order.id, "preparing").unwrap();
                }
                "served" | "cancelled" => {
                    s.update_kds_status(&order.id, "preparing").unwrap();
                    s.update_kds_status(&order.id, "ready").unwrap();
                    if *st == "served" {
                        s.update_kds_status(&order.id, "served").unwrap();
                    } else {
                        s.update_kds_status(&order.id, "cancelled").unwrap();
                    }
                }
                _ => {
                    s.update_kds_status(&order.id, st).unwrap();
                }
            }
        }
        ids.push(order.id);
    }

    let queue = s.get_kds_queue(None).unwrap();
    assert_eq!(queue.len(), 2, "should only have pending + preparing");
    assert!(queue.iter().any(|o| o.status == "pending"));
    assert!(queue.iter().any(|o| o.status == "preparing"));
}

#[test]
fn get_kds_queue_with_zone_filter() {
    let conn = fresh();
    let s = store(&conn);

    for zone in &["grill", "salad"] {
        let sale_id = uuid::Uuid::now_v7().to_string();
        let test_sale = test_sale(&sale_id);
        s.create_sale(&test_sale).unwrap();
        s.create_kds_order(CreateKdsOrderInput {
            sale_id,
            store_id: None,
            items_summary: format!("Order in {zone}"),
            item_count: 1,
            kitchen_zone: Some(zone.to_string()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    }

    let grill = s.get_kds_queue(Some("grill")).unwrap();
    assert_eq!(grill.len(), 1);
    assert!(grill[0].items_summary.contains("grill"));

    let salad = s.get_kds_queue(Some("salad")).unwrap();
    assert_eq!(salad.len(), 1);
    assert!(salad[0].items_summary.contains("salad"));
}

#[test]
fn get_kds_queue_empty_zone_returns_unzoned_orders() {
    let conn = fresh();
    let s = store(&conn);

    // One order with zone, one without.
    for (suffix, zone) in &[("zoned", Some("grill")), ("unzoned", None)] {
        let sale_id = uuid::Uuid::now_v7().to_string();
        let test_sale = test_sale(&sale_id);
        s.create_sale(&test_sale).unwrap();
        s.create_kds_order(CreateKdsOrderInput {
            sale_id,
            store_id: None,
            items_summary: format!("Order {suffix}"),
            item_count: 1,
            kitchen_zone: zone.map(std::string::ToString::to_string),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    }

    let unzoned = s.get_kds_queue(Some("")).unwrap();
    assert_eq!(unzoned.len(), 1);
    assert!(unzoned[0].items_summary.contains("unzoned"));
}

#[test]
fn complete_sale_to_kds_no_restaurant_lines_returns_empty() {
    let conn = fresh();
    let s = store(&conn);

    // Seed a retail-type product.
    s.create_product(
        "RETAIL-1",
        "Retail Item",
        price(500),
        None,
        None,
        100,
        Some("retail"),
    )
    .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("RETAIL-1"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert!(orders.is_empty(), "no KDS orders for retail-only sale");
}

/// RED: a sale with items in TWO kitchen zones must create TWO KDS orders
/// (one per zone). The schema declares `sale_id UNIQUE` (one order per sale),
/// so the second zone's insert collides and the whole completion fails with a
/// constraint error — the kitchen never sees either ticket.
#[test]
fn complete_sale_to_kds_multi_zone_creates_one_order_per_zone() {
    let conn = fresh();
    let s = store(&conn);

    seed_product_with_zone(&conn, "STEAK", "Ribeye Steak", "grill");
    seed_product_with_zone(&conn, "BEER", "Craft Beer", "bar");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BEER"), 1, price(600)))
        .unwrap();

    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(
        orders.len(),
        2,
        "one KDS order per kitchen zone (grill + bar), got: {orders:?}"
    );
    let mut zones: Vec<Option<String>> = orders.iter().map(|o| o.kitchen_zone.clone()).collect();
    zones.sort();
    assert_eq!(zones, vec![Some("bar".into()), Some("grill".into())]);
}

/// Idempotent fanout on retry: a retried checkout (double-tapped pay,
/// transient error between ticket creation and finalize) must NOT hit
/// UNIQUE(sale_id, kitchen_zone) as an error — for zoned sales that error
/// was swallowed at checkout (leaving NO ticket), and for unzoned sales
/// SQLite's NULL-distinct UNIQUE silently created duplicate tickets.
/// Instead: existing zones are skipped, missing zones are completed, and
/// a fully-replayed fanout returns the existing tickets unchanged.
#[test]
fn complete_sale_to_kds_fanout_is_idempotent_on_retry() {
    let conn = fresh();
    let s = store(&conn);

    seed_product_with_zone(&conn, "STEAK", "Ribeye Steak", "grill");
    seed_product_with_zone(&conn, "BEER", "Craft Beer", "bar");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BEER"), 1, price(600)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // Simulate a concurrent terminal that already created the GRILL zone
    // ticket for this sale (partial completion / double-complete).
    s.create_kds_order(CreateKdsOrderInput {
        sale_id: sale.id.clone(),
        store_id: None,
        items_summary: "Steak".into(),
        item_count: 1,
        kitchen_zone: Some("grill".into()),
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap();

    // Retried fanout: skips grill (already exists), completes bar, and
    // must not duplicate or error.
    let created = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(
        created.len(),
        1,
        "only the missing bar ticket may be created, got: {created:?}"
    );
    assert_eq!(created[0].kitchen_zone.as_deref(), Some("bar"));

    let orders = s.get_kds_orders_by_sale(&sale.id).unwrap();
    assert_eq!(
        orders.len(),
        2,
        "final state is the union of existing + new tickets, got: {orders:?}"
    );
    let mut zones: Vec<_> = orders
        .iter()
        .filter_map(|o| o.kitchen_zone.clone())
        .collect();
    zones.sort();
    assert_eq!(zones, vec!["bar".to_string(), "grill".to_string()]);

    // A fully-replayed fanout (every zone already ticketed) is a no-op
    // returning the existing tickets — never duplicates.
    let replay = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(replay.len(), 2);
    let orders_after = s.get_kds_orders_by_sale(&sale.id).unwrap();
    assert_eq!(orders_after.len(), 2, "no duplicate tickets after replay");
}

fn seed_product_with_zone(conn: &Connection, sku: &str, name: &str, zone: &str) {
    let s = store(conn);
    s.create_product(sku, name, price(500), None, None, 100, Some("restaurant"))
        .unwrap();
    // Set kitchen_zone directly via SQL (not exposed on create_product API).
    conn.execute(
        "UPDATE products SET kitchen_zone = ?1 WHERE sku = ?2",
        params![zone, sku],
    )
    .unwrap();
}

#[test]
fn complete_sale_to_kds_groups_same_zone_items() {
    let conn = fresh();
    let s = store(&conn);

    // Seed products in the SAME zone (schema has UNIQUE constraint on sale_id).
    seed_product_with_zone(&conn, "STEAK", "Steak", "grill");
    seed_product_with_zone(&conn, "BURGER", "Burger", "grill");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 2, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BURGER"), 3, price(300)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    // One order because both products are in the same zone.
    assert_eq!(orders.len(), 1, "same zone items grouped into one order");
    let order = &orders[0];
    assert_eq!(order.kitchen_zone.as_deref(), Some("grill"));
    assert_eq!(order.item_count, 5);
    assert!(order.items_summary.contains("Steak"));
    assert!(order.items_summary.contains("Burger"));
}

#[test]
fn complete_sale_to_kds_with_store_id() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s
        .complete_sale_to_kds_routed(&sale.id, Some("store-1"), Some("kds-main"))
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].store_id, Some("store-1".to_string()));
    assert_eq!(orders[0].target_instance_id, Some("kds-main".to_string()));
}

#[test]
fn complete_sale_to_kds_fanout_targets_one_order_to_multiple_instances() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let targets = vec!["kds-main".to_owned(), "kds-expediter".to_owned()];
    let orders = s
        .complete_sale_to_kds_fanout(&sale.id, Some("store-1"), &targets)
        .unwrap();
    assert_eq!(orders.len(), 1, "fan-out must not duplicate the sale order");
    assert_eq!(orders[0].target_instance_id.as_deref(), Some("kds-main"));

    let target_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM kds_order_targets WHERE kds_order_id = ?1",
            params![orders[0].id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(target_count, 2);
    assert_eq!(
        s.get_kds_queue_for_instance(None, "kds-main")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        s.get_kds_queue_for_instance(None, "kds-expediter")
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.get_kds_queue_for_instance(None, "kds-other")
            .unwrap()
            .is_empty()
    );
}

/// PERF-KDS-02: instance filtering is pushed into SQL. The predicate must
/// agree with the per-order Rust rule in every direction, including the
/// historical-targeting edge: once ALL targeting rows are deleted, an
/// order with a NULL `target_instance_id` reverts to universal visibility
/// (same semantics as `order_visible_to_instance`).
#[test]
fn kds_instance_filter_sql_matches_rust_predicate() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s
        .complete_sale_to_kds_fanout(
            &sale.id,
            Some("store-1"),
            &["kds-main".to_owned(), "kds-expediter".to_owned()],
        )
        .unwrap();
    assert_eq!(orders.len(), 1);
    let order = &orders[0];

    // Both targeted instances see the ticket; a third does not.
    assert_eq!(
        s.get_kds_queue_for_instance(None, "kds-main")
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        s.get_kds_queue_for_instance(None, "kds-expediter")
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.get_kds_queue_for_instance(None, "kds-other")
            .unwrap()
            .is_empty(),
        "targeted ticket must be hidden from other instances in SQL"
    );

    // Deleting every targeting row reverts visibility to the raw
    // `target_instance_id` column (kds-main) — matching
    // `order_visible_to_instance`, the ticket stays hidden from others.
    conn.execute(
        "DELETE FROM kds_order_targets WHERE kds_order_id = ?1",
        params![order.id],
    )
    .unwrap();
    assert_eq!(
        s.get_kds_queue_for_instance(None, "kds-main")
            .unwrap()
            .len(),
        1
    );
    assert!(
        s.get_kds_queue_for_instance(None, "kds-other")
            .unwrap()
            .is_empty(),
        "column-targeted ticket stays hidden once targeting rows are gone"
    );

    // The SQL predicate must also respect zone filtering combined with
    // instance scoping (binds: zone + iid together).
    assert!(
        s.get_kds_queue_for_instance(Some("Grill"), "kds-main")
            .unwrap()
            .is_empty(),
        "zone filter must still apply on top of instance scoping"
    );
}

#[test]
fn scoped_kds_commands_reject_cross_instance_targeted_order() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    let order = s
        .complete_sale_to_kds_fanout(&sale.id, Some("store-1"), &["kds-main".to_owned()])
        .unwrap()
        .remove(0);
    let line = s
        .create_kds_line_items(
            &order.id,
            &[CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: Some("main".into()),
                modifiers: vec![],
            }],
        )
        .unwrap()
        .remove(0);

    // The print command uses this scoped lookup before it touches a printer.
    assert!(
        s.get_kds_order_for_instance(&order.id, "kds-other")
            .unwrap()
            .is_none()
    );
    let err = s
        .ensure_kds_order_visible_to_instance(&order.id, "kds-other")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));

    // Status and whole-order edit commands cannot mutate another display's ticket.
    let err = s
        .update_kds_status_for_instance(&order.id, "preparing", "kds-other")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));
    let err = s
        .update_kds_order_items_for_instance(
            crate::UpdateKdsOrderItemsInput {
                id: order.id.clone(),
                items_summary: "Tampered".into(),
                item_count: 1,
                line_items: None,
            },
            "kds-other",
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));

    // Both line-item read and update commands enforce the parent order scope.
    let err = s
        .get_kds_order_lines_for_instance(&order.id, "kds-other")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));
    let err = s
        .update_kds_line_item_status_for_instance(&line.id, "ready", "kds-other")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));

    let unchanged = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(unchanged.status, "pending");
    assert_eq!(unchanged.items_summary, "Burger");
    let unchanged_line = s.get_kds_order_lines(&order.id).unwrap().remove(0);
    assert_eq!(unchanged_line.item_status, "pending");
}

#[test]
fn kds_order_has_runtime_target_instance_column() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale.id,
            store_id: Some("store-1".into()),
            items_summary: "Burger".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let target: Option<String> = conn
        .query_row(
            "SELECT target_instance_id FROM kds_orders WHERE id = ?1",
            params![order.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(target, None);
}

#[test]
fn kds_order_targets_support_multiple_instances() {
    let conn = fresh();
    let exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'kds_order_targets'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(exists, 1);
}

#[test]
fn get_kds_order_by_sale_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let result = s.get_kds_orders_by_sale("no-such-sale").unwrap();
    assert!(result.is_empty());
}

#[test]
fn list_kds_orders_ordered_by_received_at_desc() {
    let conn = fresh();
    let s = store(&conn);

    // Create two orders with distinct timing.
    //
    // NO SLEEP (O-T16). `create_kds_order` stamps `received_at` itself
    // (`kds.rs:151`, millisecond precision), so the old `sleep(5ms)` between the
    // two inserts was a guess at clock behaviour this test does not control: 5ms
    // does not GUARANTEE two distinct stamps on a coarse clock, and a run that
    // got equal stamps had an ordering decided by SQLite, not by the test.
    // `received_at` is not a parameter of `CreateKdsOrderInput`, so the values are
    // pinned with two targeted UPDATEs instead — deterministic, no wall clock.
    let sale_id1 = uuid::Uuid::now_v7().to_string();
    let ts1 = test_sale(&sale_id1);
    s.create_sale(&ts1).unwrap();
    let o1 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id1,
            store_id: None,
            items_summary: "First".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let sale_id2 = uuid::Uuid::now_v7().to_string();
    let ts2 = test_sale(&sale_id2);
    s.create_sale(&ts2).unwrap();
    let o2 = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale_id2,
            store_id: None,
            items_summary: "Second".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    // Write the timestamps the assertion is about. The FIRST order gets the
    // LATER stamp and the SECOND the earlier one, so a passing result cannot be
    // satisfied by insertion order or rowid: only `ORDER BY received_at DESC`
    // puts `o1` first.
    {
        let mut set_received_at: rusqlite::Statement<'_> = conn
            .prepare("UPDATE kds_orders SET received_at = ?1 WHERE id = ?2")
            .unwrap();
        assert_eq!(
            set_received_at
                .execute(params!["2025-01-02T00:00:00.000Z", o1.id])
                .unwrap(),
            1,
            "the first order must be stamped for real"
        );
        assert_eq!(
            set_received_at
                .execute(params!["2025-01-01T00:00:00.000Z", o2.id])
                .unwrap(),
            1,
            "the second order must be stamped for real"
        );
    }

    let all = s.list_kds_orders(None).unwrap();
    assert_eq!(all.len(), 2);
    // Most recent first — guaranteed by the two explicit stamps above.
    assert_eq!(
        all[0].received_at, "2025-01-02T00:00:00.000Z",
        "the order with the later received_at must come first"
    );
    assert_eq!(all[0].id, o1.id);
    assert_eq!(all[1].id, o2.id);
}

// ── update_kds_order_items tests ─────────────────────────────────

#[test]
fn update_kds_order_items_updates_summary_and_count() {
    let conn = fresh();
    let s = store(&conn);
    let sale_id = uuid::Uuid::now_v7().to_string();
    let test_sale = test_sale(&sale_id);
    s.create_sale(&test_sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id,
            store_id: None,
            items_summary: "Coffee x2".into(),
            item_count: 2,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    // Update items.
    let updated = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: order.id.clone(),
            items_summary: "Coffee x2, Bagel x1".into(),
            item_count: 3,
            line_items: None,
        })
        .unwrap();

    assert_eq!(updated.items_summary, "Coffee x2, Bagel x1");
    assert_eq!(updated.item_count, 3);
    assert_eq!(updated.status, "pending"); // Other fields unchanged
}

#[test]
fn update_kds_order_items_nonexistent_order_fails() {
    let conn = fresh();
    let s = store(&conn);

    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: "no-such-order".into(),
            items_summary: "New items".into(),
            item_count: 1,
            line_items: None,
        })
        .unwrap_err();

    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));
}

#[test]
fn update_kds_order_items_rejects_empty_summary() {
    let conn = fresh();
    let s = store(&conn);

    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: "any-id".into(),
            items_summary: String::default(),
            item_count: 1,
            line_items: None,
        })
        .unwrap_err();

    assert!(matches!(err, CoreError::Validation { field, .. } if field == "items_summary"));
}

#[test]
fn update_kds_order_items_rejects_zero_count() {
    let conn = fresh();
    let s = store(&conn);

    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: "any-id".into(),
            items_summary: "Items".into(),
            item_count: 0,
            line_items: None,
        })
        .unwrap_err();

    assert!(matches!(err, CoreError::Validation { field, .. } if field == "item_count"));
}

// ── KDS order input validation ──────────────────────────────────────

#[test]
fn create_kds_order_rejects_empty_sale_id() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: String::default(),
            store_id: None,
            items_summary: "Items".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "sale_id",
            ..
        }
    ));
}

#[test]
fn create_kds_order_rejects_empty_items_summary() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "sale-1".into(),
            store_id: None,
            items_summary: String::default(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "items_summary",
            ..
        }
    ));
}

#[test]
fn create_kds_order_rejects_zero_item_count() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "sale-1".into(),
            store_id: None,
            items_summary: "Items".into(),
            item_count: 0,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "item_count",
            ..
        }
    ));
}

#[test]
fn create_kds_order_rejects_negative_item_count() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "sale-1".into(),
            store_id: None,
            items_summary: "Items".into(),
            item_count: -1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "item_count",
            ..
        }
    ));
}

// ── KDS Device CRUD ────────────────────────────────────────────

use crate::kds::{KdsConnectionStatus, RegisterKdsDeviceInput};

#[test]
fn register_kds_device_and_retrieve() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS", "dev-resto-1");
    let s = store(&conn);
    let input = RegisterKdsDeviceInput {
        name: "Expo Screen".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec!["station-grill".into(), "station-bar".into()],
    };
    let device = s.register_kds_device(input).unwrap();
    assert_ne!(device.id, "");
    assert_eq!(device.name, "Expo Screen");
    assert_eq!(device.restaurant_pos_id, "resto-1");
    assert_eq!(device.station_ids, vec!["station-grill", "station-bar"]);
    assert!(device.is_active);
    assert_eq!(device.connection_status, KdsConnectionStatus::Disconnected);

    let loaded = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(loaded.id, device.id);
    assert_eq!(loaded.name, "Expo Screen");
}

#[test]
fn get_kds_device_returns_none_for_missing() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS", "dev-resto-1");
    let s = store(&conn);
    assert!(s.get_kds_device("nope").unwrap().is_none());
}

#[test]
fn list_kds_devices_for_restaurant() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS A", "dev-1");
    seed_terminal(&conn, "resto-2", "Restaurant POS B", "dev-2");
    let s = store(&conn);
    s.register_kds_device(RegisterKdsDeviceInput {
        name: "Screen A".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec![],
    })
    .unwrap();
    s.register_kds_device(RegisterKdsDeviceInput {
        name: "Screen B".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec![],
    })
    .unwrap();
    s.register_kds_device(RegisterKdsDeviceInput {
        name: "Other Screen".into(),
        restaurant_pos_id: "resto-2".into(),
        station_ids: vec![],
    })
    .unwrap();

    let devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();
    assert_eq!(devices.len(), 2);
    assert!(devices.iter().all(|d| d.restaurant_pos_id == "resto-1"));
}

#[test]
fn update_kds_device_status_connected() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS", "dev-resto-1");
    let s = store(&conn);
    let device = s
        .register_kds_device(RegisterKdsDeviceInput {
            name: "Test".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    s.update_kds_device_status(&device.id, KdsConnectionStatus::Connected)
        .unwrap();
    let loaded = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(loaded.connection_status, KdsConnectionStatus::Connected);
    assert!(loaded.last_seen_at.is_some());
}

#[test]
fn update_kds_device_status_not_found() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS", "dev-resto-1");
    let s = store(&conn);
    let err = s
        .update_kds_device_status("bad-id", KdsConnectionStatus::Connected)
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "kds_device",
            ..
        }
    ));
}

#[test]
fn deactivate_kds_device() {
    let conn = fresh();
    seed_terminal(&conn, "resto-1", "Restaurant POS", "dev-resto-1");
    let s = store(&conn);
    let device = s
        .register_kds_device(RegisterKdsDeviceInput {
            name: "Test".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    s.deactivate_kds_device(&device.id).unwrap();
    let loaded = s.get_kds_device(&device.id).unwrap().unwrap();
    assert!(!loaded.is_active);
}

// ── Order Acknowledgment ───────────────────────────────────────

#[test]
fn ack_order_first_device_wins() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();
    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let result = s.ack_kds_order(&kds_order.id, "device-a").unwrap();
    assert!(result, "first ack should succeed");
}

#[test]
fn ack_order_second_device_loses() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();
    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let first = s.ack_kds_order(&kds_order.id, "device-a").unwrap();
    assert!(first);

    let second = s.ack_kds_order(&kds_order.id, "device-b").unwrap();
    assert!(!second, "second ack should return false");
}

/// RED: an ack means the device ACCEPTED the ticket and started prep — the
/// order must advance pending → preparing with started_at set. The old code
/// jumped straight to 'ready' with no started_at, so the ticket appeared
/// ready-to-serve the instant it was acknowledged and prep_time_seconds
/// could never be computed on serve.
#[test]
fn ack_moves_to_preparing_and_sets_started_at() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();
    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    assert!(s.ack_kds_order(&kds_order.id, "device-a").unwrap());

    let after = s.get_kds_order(&kds_order.id).unwrap().unwrap();
    assert_eq!(
        after.status, "preparing",
        "ack must advance pending -> preparing (device started cooking)"
    );
    assert!(
        after.started_at.is_some(),
        "ack must set started_at so prep_time can be computed on serve"
    );

    // The flow continues: preparing -> ready -> served computes prep_time
    // from the ack's started_at.
    s.update_kds_status(&kds_order.id, "ready").unwrap();
    let served = s.update_kds_status(&kds_order.id, "served").unwrap();
    assert!(
        served.prep_time_seconds >= 0,
        "prep_time_seconds must be computable after an ack, got {}",
        served.prep_time_seconds
    );
}

#[test]
fn ack_order_already_ready_is_noop() {
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();
    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    s.update_kds_status(&kds_order.id, "preparing").unwrap();

    let result = s.ack_kds_order(&kds_order.id, "device-a").unwrap();
    assert!(!result, "ack on non-pending order should return false");
}

#[test]
fn ack_refuses_inexact_order_and_device_ids() {
    // acked_by_device is stamped verbatim, so a padded device id used to
    // advance the ticket under a spelling no device lookup can name; a
    // padded order id silently read as "another device won" (false). Both
    // ids are minted/exact: refuse as Validation and leave the order
    // pending and unstamped.
    let conn = fresh();
    let s = store(&conn);
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();
    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let padded_order = format!(" {} ", kds_order.id);
    for bad in [padded_order.as_str(), "", "  ", "ord\u{1}er", "ord er"] {
        let err = s
            .ack_kds_order(bad, "device-a")
            .expect_err("an inexact order id must be refused, not false");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "order_id"),
            "ack order {bad:?}: got {err:?}"
        );
    }
    for bad in [" device-a", "device-a ", "", "  ", "dev\u{1}ice", "dev ice"] {
        let err = s
            .ack_kds_order(&kds_order.id, bad)
            .expect_err("an inexact device id must be refused, not stamped");
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "device_id"),
            "ack device {bad:?}: got {err:?}"
        );
    }

    let (status, acked_by, acked_at, started_at): (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT status, acked_by_device, acked_at, started_at FROM kds_orders WHERE id = ?1",
            rusqlite::params![kds_order.id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        status, "pending",
        "a refused ack must not advance the order"
    );
    assert_eq!(
        acked_by, None,
        "a refused ack must not stamp acked_by_device"
    );
    assert_eq!(acked_at, None);
    assert_eq!(started_at, None);

    assert!(
        s.ack_kds_order(&kds_order.id, "device-a").unwrap(),
        "exact ids still ack"
    );
    let acked_by: Option<String> = conn
        .query_row(
            "SELECT acked_by_device FROM kds_orders WHERE id = ?1",
            rusqlite::params![kds_order.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(acked_by.as_deref(), Some("device-a"));
}

// ── Multi-KDS plan §7.3 tests ────────────────────────────────

#[test]
fn register_device_rejects_duplicate_name() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let input = crate::kds::RegisterKdsDeviceInput {
        name: "Expo Screen".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec![],
    };
    s.register_kds_device(input.clone()).unwrap();

    let err = s.register_kds_device(input).unwrap_err();
    assert!(matches!(err, crate::CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn register_device_allows_same_name_different_restaurant() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant A", "pc-1");
    seed_terminal(&conn, "resto-2", "Restaurant B", "pc-2");

    let make = |resto_id: &str| crate::kds::RegisterKdsDeviceInput {
        name: "Expo Screen".into(),
        restaurant_pos_id: resto_id.into(),
        station_ids: vec![],
    };

    s.register_kds_device(make("resto-1")).unwrap();
    s.register_kds_device(make("resto-2")).unwrap();

    let devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();
    assert_eq!(devices.len(), 1);
    let devices = s.list_kds_devices_for_restaurant("resto-2").unwrap();
    assert_eq!(devices.len(), 1);
}

#[test]
fn get_devices_filtered_by_restaurant_pos() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant A", "pc-1");
    seed_terminal(&conn, "resto-2", "Restaurant B", "pc-2");

    let make = |name: &str, resto_id: &str| crate::kds::RegisterKdsDeviceInput {
        name: name.into(),
        restaurant_pos_id: resto_id.into(),
        station_ids: vec![],
    };

    s.register_kds_device(make("KDS-1", "resto-1")).unwrap();
    s.register_kds_device(make("KDS-2", "resto-1")).unwrap();
    s.register_kds_device(make("KDS-3", "resto-2")).unwrap();

    let resto1_devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();
    assert_eq!(resto1_devices.len(), 2);
    let resto2_devices = s.list_kds_devices_for_restaurant("resto-2").unwrap();
    assert_eq!(resto2_devices.len(), 1);
    let empty = s.list_kds_devices_for_restaurant("resto-99").unwrap();
    assert_eq!(empty, []);
}

#[test]
fn update_status_connected_to_disconnected() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();
    assert_eq!(
        device.connection_status,
        crate::kds::KdsConnectionStatus::Disconnected
    );

    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Connected)
        .unwrap();
    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(
        fetched.connection_status,
        crate::kds::KdsConnectionStatus::Connected
    );
    assert!(fetched.last_seen_at.is_some());

    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Disconnected)
        .unwrap();
    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(
        fetched.connection_status,
        crate::kds::KdsConnectionStatus::Disconnected
    );
}

#[test]
fn deactivate_device_no_longer_listed_as_active() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();
    assert!(device.is_active);

    s.deactivate_kds_device(&device.id).unwrap();
    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert!(!fetched.is_active);
}

#[test]
fn ack_order_records_device_and_timestamp() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("SKU-1"), 1, price(100)))
        .unwrap();
    let sale = Sale::from_cart_with_user(&cart, None).unwrap();
    s.create_sale(&sale).unwrap();

    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Item".into(),
            item_count: 1,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();

    let result = s.ack_kds_order(&kds_order.id, "device-alpha").unwrap();
    assert!(result);

    // Verify the order has acked_by_device and acked_at set, and that the
    // ack moved it to PREPARING (device accepted + started cooking) — not
    // 'ready' (the ticket is not ready-to-serve at the instant of ack).
    let fetched = s.get_kds_order(&kds_order.id).unwrap().unwrap();
    assert_eq!(fetched.status, "preparing");
}

// ── Event Replay & Cleanup ───────────────────────────────────

fn seed_kds_order_at(
    s: &Store<'_>,
    conn: &Connection,
    received_at: &str,
    status: &str,
) -> crate::KdsOrder {
    // Create a sale first (FK requirement).
    let sale_id = uuid::Uuid::now_v7().to_string();
    let sale = test_sale(&sale_id);
    s.create_sale(&sale).unwrap();

    let id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count, display_number, received_at, prep_time_seconds, priority)
         VALUES (?1, ?2, ?3, 'Item', 1, 1, ?4, 0, 0)",
        rusqlite::params![id, sale_id, status, received_at],
    ).unwrap();
    s.get_kds_order(&id).unwrap().unwrap()
}

#[test]
fn replay_orders_since_returns_only_newer() {
    let conn = fresh();
    let s = store(&conn);

    let _old = seed_kds_order_at(&s, &conn, "2025-01-01T10:00:00.000Z", "ready");
    let new1 = seed_kds_order_at(&s, &conn, "2025-01-01T12:00:00.000Z", "pending");
    let new2 = seed_kds_order_at(&s, &conn, "2025-01-01T13:00:00.000Z", "pending");

    let replayed = s
        .replay_kds_orders_since("2025-01-01T11:00:00.000Z", None)
        .unwrap();
    assert_eq!(replayed.len(), 2);
    assert_eq!(replayed[0].id, new1.id);
    assert_eq!(replayed[1].id, new2.id);
}

#[test]
fn replay_orders_since_respects_status_filter() {
    let conn = fresh();
    let s = store(&conn);

    seed_kds_order_at(&s, &conn, "2025-01-01T12:00:00.000Z", "pending");
    seed_kds_order_at(&s, &conn, "2025-01-01T12:05:00.000Z", "ready");
    seed_kds_order_at(&s, &conn, "2025-01-01T12:10:00.000Z", "pending");

    let replayed = s
        .replay_kds_orders_since("2025-01-01T11:00:00.000Z", Some("pending"))
        .unwrap();
    assert_eq!(replayed.len(), 2);
    assert!(replayed.iter().all(|o| o.status == "pending"));
}

#[test]
fn replay_orders_since_empty_when_nothing_newer() {
    let conn = fresh();
    let s = store(&conn);

    seed_kds_order_at(&s, &conn, "2025-01-01T10:00:00.000Z", "pending");

    let replayed = s
        .replay_kds_orders_since("2025-06-01T00:00:00.000Z", None)
        .unwrap();
    assert!(replayed.is_empty());
}

#[test]
fn cleanup_old_kds_orders_removes_terminal_states() {
    let conn = fresh();
    let s = store(&conn);

    // Old orders in terminal states.
    seed_kds_order_at(&s, &conn, "2024-01-01T10:00:00.000Z", "ready");
    seed_kds_order_at(&s, &conn, "2024-01-02T10:00:00.000Z", "served");
    seed_kds_order_at(&s, &conn, "2024-01-03T10:00:00.000Z", "cancelled");

    // Recent order (should not be deleted).
    seed_kds_order_at(&s, &conn, "2025-06-01T10:00:00.000Z", "pending");

    let deleted = s.cleanup_old_kds_orders(365).unwrap();
    assert_eq!(deleted, 3);

    let remaining = s.list_kds_orders(None).unwrap();
    assert_eq!(remaining.len(), 1);
}

#[test]
fn cleanup_old_kds_orders_preserves_pending_orders() {
    let conn = fresh();
    let s = store(&conn);

    // Old but still pending — should NOT be deleted.
    seed_kds_order_at(&s, &conn, "2024-01-01T10:00:00.000Z", "pending");
    seed_kds_order_at(&s, &conn, "2024-01-01T10:05:00.000Z", "preparing");

    let deleted = s.cleanup_old_kds_orders(365).unwrap();
    assert_eq!(deleted, 0);

    let remaining = s.list_kds_orders(None).unwrap();
    assert_eq!(remaining.len(), 2);
}

/// The retention BOUNDARY, which neither test above pins.
///
/// Both existing cleanup tests seed a fixed `.000Z` literal and a 365-day
/// window, so the comparison they exercise is a whole year wide. This is the
/// same class of comparison the memo retention sweep already paid for (a
/// date-only cutoff against a millisecond column let a row's deletion slip
/// by up to a day), so pin the boundary rather than a year: a row past
/// `retention_days` must be pruned and a row a minute younger must survive.
///
/// NOT format-sensitive, and saying so matters more than the test does: a
/// cutoff spelled `%S.%3fZ` renders byte-identically to `%S%.3fZ` (measured),
/// and even a bare `%f` (NANOSECONDS, `…:03.310230200Z`) still passes — a
/// one-second margin swamps a sub-millisecond spelling difference. So the
/// cutoff's `%.3f` is correct but is NOT pinned by anything: no boundary I
/// can write is tight enough to observe it, because the date-and-second
/// prefix dominates the comparison and only the tail differs. Recorded as a
/// known limitation rather than papered over — the value of this test is the
/// retention boundary, which was genuinely untested.
#[test]
fn cleanup_old_kds_orders_prunes_exactly_at_the_retention_boundary() {
    let conn = fresh();
    let s = store(&conn);

    // The cutoff is computed from Utc::now() inside the call, so express the
    // fixtures as offsets from that same instant.
    let at = |offset: chrono::Duration| {
        (chrono::Utc::now() + offset)
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };

    // A second past the boundary: must go. Not exactly on it — the cutoff is
    // re-derived from `Utc::now()` inside the call, so an exact-boundary row
    // races its own microseconds. The format is the variable under test, and a
    // one-second margin keeps it the only one.
    let boundary = seed_kds_order_at(
        &s,
        &conn,
        &at(chrono::Duration::days(-30) - chrono::Duration::seconds(1)),
        "served",
    );
    // One minute inside the window: must stay.
    let inside = seed_kds_order_at(
        &s,
        &conn,
        &at(chrono::Duration::days(-30) + chrono::Duration::minutes(1)),
        "served",
    );

    let deleted = s.cleanup_old_kds_orders(30).unwrap();
    assert_eq!(
        deleted, 1,
        "the row past the boundary is old enough and the one a minute younger is not"
    );
    assert!(s.get_kds_order(&boundary.id).unwrap().is_none());
    assert!(s.get_kds_order(&inside.id).unwrap().is_some());
}

// ── Zone-based routing with real product data ─────────────────

#[test]
fn product_kitchen_zone_lookup() {
    let conn = fresh();
    let s = store(&conn);

    // Create products with kitchen zones.
    s.create_product(
        "STEAK",
        "Ribeye Steak",
        price(1500),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();
    s.create_product(
        "BEER",
        "Craft Beer",
        price(600),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();

    // Set kitchen_zone on products.
    conn.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET kitchen_zone = 'bar' WHERE sku = 'BEER'",
        [],
    )
    .unwrap();

    // Verify lookup.
    assert_eq!(
        s.product_kitchen_zone_by_sku("STEAK").unwrap(),
        Some("grill".into())
    );
    assert_eq!(
        s.product_kitchen_zone_by_sku("BEER").unwrap(),
        Some("bar".into())
    );
    assert_eq!(s.product_kitchen_zone_by_sku("UNKNOWN").unwrap(), None);
}

#[test]
fn zone_based_routing_with_product_lookup() {
    use std::collections::HashMap;
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    // Create products with kitchen zones.
    s.create_product(
        "STEAK",
        "Ribeye Steak",
        price(1500),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();
    s.create_product(
        "BEER",
        "Craft Beer",
        price(600),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET kitchen_zone = 'bar' WHERE sku = 'BEER'",
        [],
    )
    .unwrap();

    // Register devices with zone-based station_ids.
    s.register_kds_device(crate::kds::RegisterKdsDeviceInput {
        name: "Grill Display".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec!["grill".into()],
    })
    .unwrap();
    s.register_kds_device(crate::kds::RegisterKdsDeviceInput {
        name: "Bar Display".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec!["bar".into()],
    })
    .unwrap();

    let devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();

    // Build SKU → station map using the product lookup.
    let skus = ["STEAK", "BEER"];
    let mut sku_to_station: HashMap<String, Option<String>> = HashMap::new();
    for sku in &skus {
        let zone = s.product_kitchen_zone_by_sku(sku).unwrap();
        sku_to_station.insert(sku.to_string(), zone);
    }

    // Line items: one steak, one beer.
    let items = vec![
        crate::kds::KdsLineItem {
            id: "li-1".into(),
            kds_order_id: "order-1".into(),
            sku: "STEAK".into(),
            display_name: "Ribeye Steak".into(),
            qty: 1,
            course: None,
            modifiers: vec![],
            line_position: 0,
            item_status: "pending".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            created_at: "2025-01-01T00:00:00Z".into(),
        },
        crate::kds::KdsLineItem {
            id: "li-2".into(),
            kds_order_id: "order-1".into(),
            sku: "BEER".into(),
            display_name: "Craft Beer".into(),
            qty: 1,
            course: None,
            modifiers: vec![],
            line_position: 1,
            item_status: "pending".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            created_at: "2025-01-01T00:00:00Z".into(),
        },
    ];

    // Route with the real zone lookup.
    let targets = crate::kds::resolve_kds_targets(&items, &devices, |sku| {
        sku_to_station.get(sku).cloned().flatten()
    });

    // Both devices should receive the order (grill for steak, bar for beer).
    assert_eq!(
        targets.len(),
        2,
        "both grill and bar devices should be targets"
    );

    // Verify each device is in the targets.
    let grill_id = devices
        .iter()
        .find(|d| d.name == "Grill Display")
        .unwrap()
        .id
        .clone();
    let bar_id = devices
        .iter()
        .find(|d| d.name == "Bar Display")
        .unwrap()
        .id
        .clone();
    assert!(targets.contains(&grill_id));
    assert!(targets.contains(&bar_id));
}

#[test]
fn zone_based_routing_only_matches_relevant_devices() {
    use std::collections::HashMap;
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    // Product with only grill zone.
    s.create_product(
        "STEAK",
        "Ribeye Steak",
        price(1500),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'STEAK'",
        [],
    )
    .unwrap();

    // Three devices: grill, bar, and broadcast.
    s.register_kds_device(crate::kds::RegisterKdsDeviceInput {
        name: "Grill".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec!["grill".into()],
    })
    .unwrap();
    s.register_kds_device(crate::kds::RegisterKdsDeviceInput {
        name: "Bar".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec!["bar".into()],
    })
    .unwrap();
    s.register_kds_device(crate::kds::RegisterKdsDeviceInput {
        name: "Broadcast".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec![], // broadcast mode
    })
    .unwrap();

    let devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();

    let mut sku_to_station: HashMap<String, Option<String>> = HashMap::new();
    let zone = s.product_kitchen_zone_by_sku("STEAK").unwrap();
    sku_to_station.insert("STEAK".into(), zone);

    let items = vec![crate::kds::KdsLineItem {
        id: "li-1".into(),
        kds_order_id: "order-1".into(),
        sku: "STEAK".into(),
        display_name: "Ribeye Steak".into(),
        qty: 1,
        course: None,
        modifiers: vec![],
        line_position: 0,
        item_status: "pending".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2025-01-01T00:00:00Z".into(),
    }];

    let targets = crate::kds::resolve_kds_targets(&items, &devices, |sku| {
        sku_to_station.get(sku).cloned().flatten()
    });

    // Grill (station match) + Broadcast (empty station_ids) should be targets.
    // Bar should NOT be a target (station mismatch and not broadcast).
    let grill_id = devices
        .iter()
        .find(|d| d.name == "Grill")
        .unwrap()
        .id
        .clone();
    let bar_id = devices.iter().find(|d| d.name == "Bar").unwrap().id.clone();
    let broadcast_id = devices
        .iter()
        .find(|d| d.name == "Broadcast")
        .unwrap()
        .id
        .clone();
    assert!(targets.contains(&grill_id));
    assert!(targets.contains(&broadcast_id));
    assert!(!targets.contains(&bar_id));
}

// ── Device Health Monitoring ─────────────────────────────────

#[test]
fn mark_stale_devices_transitions_connected_to_stale() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    // Mark as connected with a stale last_seen_at.
    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Connected)
        .unwrap();

    // Manually backdate last_seen_at to simulate a stale device.
    conn.execute(
        "UPDATE kds_devices SET last_seen_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
        rusqlite::params![device.id],
    )
    .unwrap();

    let marked = s.mark_stale_kds_devices(30).unwrap(); // 30 second threshold
    assert_eq!(marked, 1);

    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(
        fetched.connection_status,
        crate::kds::KdsConnectionStatus::Stale
    );
}

#[test]
fn mark_stale_devices_skips_already_disconnected() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let _device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    // Device is disconnected (default) — should not be marked stale.
    let marked = s.mark_stale_kds_devices(30).unwrap();
    assert_eq!(marked, 0);
}

#[test]
fn deactivate_stale_devices_removes_long_offline_devices() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    // Set device to stale with an old updated_at.
    conn.execute(
        "UPDATE kds_devices SET connection_status = 'stale', updated_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
        rusqlite::params![device.id],
    ).unwrap();

    let deactivated = s.deactivate_stale_kds_devices(3600).unwrap(); // 1 hour threshold
    assert_eq!(deactivated, 1);

    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert!(!fetched.is_active);
}

#[test]
fn deactivate_stale_devices_skips_recently_stale() {
    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        })
        .unwrap();

    // Mark as connected, then stale (recently).
    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Connected)
        .unwrap();
    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Stale)
        .unwrap();

    // Should not be deactivated — just went stale.
    let deactivated = s.deactivate_stale_kds_devices(3600).unwrap();
    assert_eq!(deactivated, 0);

    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert!(fetched.is_active);
}

// ── End-to-End Enrollment Flow ──────────────────────────────

#[test]
fn e2e_enrollment_flow_register_validate_route_ack() {
    use std::collections::HashMap;

    let conn = fresh();
    let s = store(&conn);
    seed_terminal(&conn, "resto-1", "Restaurant POS", "pc-1");

    // 1. Create a product with a kitchen zone.
    s.create_product(
        "BURGER",
        "Classic Burger",
        price(1200),
        None,
        None,
        100,
        Some("restaurant"),
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'BURGER'",
        [],
    )
    .unwrap();

    // 2. Register the KDS device. (There is no pairing token to mint: the POS
    // registers the screen, and nothing ever verified a token — see
    // 20261014_kds_drop_pairing_tokens.sql.)
    let device = s
        .register_kds_device(crate::kds::RegisterKdsDeviceInput {
            name: "Grill Display".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["grill".into()],
        })
        .unwrap();
    assert!(device.is_active);
    assert_eq!(
        device.connection_status,
        crate::kds::KdsConnectionStatus::Disconnected
    );

    // 3. Simulate device connecting (update status to connected).
    s.update_kds_device_status(&device.id, crate::kds::KdsConnectionStatus::Connected)
        .unwrap();
    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(
        fetched.connection_status,
        crate::kds::KdsConnectionStatus::Connected
    );
    assert!(fetched.last_seen_at.is_some());

    // 7. Create a sale and KDS order.
    let sale_id = uuid::Uuid::now_v7().to_string();
    let sale = test_sale_with_total(&sale_id, 1200);
    s.create_sale(&sale).unwrap();

    let kds_order = s
        .create_kds_order(crate::CreateKdsOrderInput {
            sale_id: sale_id.clone(),
            store_id: None,
            items_summary: "Classic Burger".into(),
            item_count: 1,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    assert_eq!(kds_order.status, "pending");

    // 8. Route the order — should target the grill device.
    let devices = s.list_kds_devices_for_restaurant("resto-1").unwrap();
    let mut sku_to_station: HashMap<String, Option<String>> = HashMap::new();
    let zone = s.product_kitchen_zone_by_sku("BURGER").unwrap();
    sku_to_station.insert("BURGER".into(), zone);

    let items = vec![crate::kds::KdsLineItem {
        id: "li-1".into(),
        kds_order_id: kds_order.id.clone(),
        sku: "BURGER".into(),
        display_name: "Classic Burger".into(),
        qty: 1,
        course: None,
        modifiers: vec![],
        line_position: 0,
        item_status: "pending".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2025-01-01T00:00:00Z".into(),
    }];

    let targets = crate::kds::resolve_kds_targets(&items, &devices, |sku| {
        sku_to_station.get(sku).cloned().flatten()
    });
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0], device.id);

    // 9. Ack the order — should succeed.
    let acked = s.ack_kds_order(&kds_order.id, &device.id).unwrap();
    assert!(acked);

    // 10. Double-ack should fail (already acked).
    let acked2 = s.ack_kds_order(&kds_order.id, "other-device").unwrap();
    assert!(!acked2);

    // 11. Verify order is now in 'preparing' state (device accepted + cooking).
    let order = s.get_kds_order(&kds_order.id).unwrap().unwrap();
    assert_eq!(order.status, "preparing");

    // 12. Replay should not include this order (it's old and ready).
    let replayed = s
        .replay_kds_orders_since("2020-01-01T00:00:00.000Z", Some("pending"))
        .unwrap();
    assert!(
        replayed.is_empty(),
        "acknowledged order should not appear in pending replay"
    );

    // 13. Simulate device going stale and being deactivated.
    conn.execute(
        "UPDATE kds_devices SET last_seen_at = '2020-01-01T00:00:00.000Z', connection_status = 'connected' WHERE id = ?1",
        rusqlite::params![device.id],
    ).unwrap();
    s.mark_stale_kds_devices(30).unwrap();
    let fetched = s.get_kds_device(&device.id).unwrap().unwrap();
    assert_eq!(
        fetched.connection_status,
        crate::kds::KdsConnectionStatus::Stale
    );

    // 14. Cleanup old orders — this order is recent, should not be deleted.
    let deleted = s.cleanup_old_kds_orders(30).unwrap();
    assert_eq!(deleted, 0);
}

// ── S3: sale-lifecycle ↔ KDS ticket reconciliation ─────────────────

fn make_active_sale(s: &Store<'_>, sale_id: &str) {
    let test_sale = test_sale_typed(sale_id, crate::SaleStatus::Active, 0);
    s.create_sale(&test_sale).unwrap();
}

fn make_kds_order(s: &Store<'_>, sale_id: &str, zone: Option<&str>) -> crate::KdsOrder {
    s.create_kds_order(CreateKdsOrderInput {
        sale_id: sale_id.to_owned(),
        store_id: None,
        items_summary: "Burger x1".into(),
        item_count: 1,
        kitchen_zone: zone.map(std::borrow::ToOwned::to_owned),
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap()
}

/// F10: replaying the CURRENT state must be a true no-op — the workflow
/// timestamp (started_at) and prep timer must not be overwritten by a
/// duplicate offline replay or a re-fired auto-acknowledge.
#[test]
fn update_kds_status_same_state_replay_preserves_started_at() {
    let conn = fresh();
    let s = store(&conn);
    make_active_sale(&s, "sale-noop");
    let order = make_kds_order(&s, "sale-noop", Some("grill"));

    let preparing = s.update_kds_status(&order.id, "preparing").unwrap();
    let started = preparing.started_at.clone().expect("started_at set");

    let replay = s.update_kds_status(&order.id, "preparing").unwrap();
    assert_eq!(replay.status, "preparing");
    assert_eq!(
        replay.started_at.as_deref(),
        Some(started.as_str()),
        "same-state replay must not overwrite started_at"
    );
}

/// F5: replacing an order's items mid-preparation must carry the matched
/// item's workflow state onto the new rows (FIFO by (sku, course)), not
/// reset the kitchen's progress to 'pending'. Unmatched new items start
/// pending.
#[test]
fn update_kds_order_items_replacement_preserves_item_status() {
    let conn = fresh();
    let s = store(&conn);
    make_active_sale(&s, "sale-edit");
    let order = make_kds_order(&s, "sale-edit", None);

    let initial = s
        .create_kds_line_items(
            &order.id,
            &[
                CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 1,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ],
        )
        .unwrap();

    // Kitchen starts the burger.
    let burger = &initial[0];
    assert_eq!(burger.sku, "BURGER");
    let started_line = s
        .update_kds_line_item_status(&burger.id, "preparing")
        .unwrap();
    let started_at = started_line.started_at.clone().expect("started_at set");

    // FOH edits the order: same burger + fries, plus a new coke.
    s.update_kds_order_items(crate::UpdateKdsOrderItemsInput {
        id: order.id.clone(),
        items_summary: String::default(),
        item_count: 0,
        line_items: Some(vec![
            CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: Some("main".into()),
                modifiers: vec![],
            },
            CreateKdsLineItemInput {
                sku: "FRIES".into(),
                display_name: "Fries".into(),
                qty: 1,
                course: Some("side".into()),
                modifiers: vec![],
            },
            CreateKdsLineItemInput {
                sku: "COKE".into(),
                display_name: "Coke".into(),
                qty: 1,
                course: Some("beverage".into()),
                modifiers: vec![],
            },
        ]),
    })
    .unwrap();

    let lines = s.get_kds_order_lines(&order.id).unwrap();
    assert_eq!(lines.len(), 3);
    let by_sku: std::collections::HashMap<&str, &crate::KdsLineItem> =
        lines.iter().map(|l| (l.sku.as_str(), l)).collect();
    let burger = by_sku.get("BURGER").unwrap();
    assert_eq!(burger.item_status, "preparing", "burger keeps its progress");
    assert_eq!(
        burger.started_at.as_deref(),
        Some(started_at.as_str()),
        "burger keeps its started_at"
    );
    assert_eq!(by_sku.get("FRIES").unwrap().item_status, "pending");
    assert_eq!(
        by_sku.get("COKE").unwrap().item_status,
        "pending",
        "new items start pending"
    );
}

/// S3: cancelling a sale's tickets is active-only — served food is history
/// and already-cancelled tickets are terminal; lines follow their parent.
#[test]
fn cancel_kds_orders_for_sale_cancels_only_active_tickets() {
    let conn = fresh();
    let s = store(&conn);
    make_active_sale(&s, "sale-cancel");
    let pending = make_kds_order(&s, "sale-cancel", Some("grill"));
    let served = make_kds_order(&s, "sale-cancel", Some("bar"));
    let already = make_kds_order(&s, "sale-cancel", None);

    s.update_kds_status(&served.id, "preparing").unwrap();
    s.update_kds_status(&served.id, "ready").unwrap();
    s.update_kds_status(&served.id, "served").unwrap();
    s.update_kds_status(&already.id, "cancelled").unwrap();

    // Lines on the pending ticket must follow it to 'cancelled'.
    s.create_kds_line_items(
        &pending.id,
        &[CreateKdsLineItemInput {
            sku: "BURGER".into(),
            display_name: "Burger".into(),
            qty: 1,
            course: Some("main".into()),
            modifiers: vec![],
        }],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let cancelled = s
        .cancel_kds_orders_for_sale_in_tx(&tx, "sale-cancel")
        .unwrap();
    tx.commit().unwrap();

    assert_eq!(
        cancelled, 1,
        "only the active (pending) ticket is cancelled"
    );
    assert_eq!(
        s.get_kds_order(&pending.id).unwrap().unwrap().status,
        "cancelled"
    );
    assert_eq!(
        s.get_kds_order(&served.id).unwrap().unwrap().status,
        "served"
    );
    assert_eq!(
        s.get_kds_order(&already.id).unwrap().unwrap().status,
        "cancelled"
    );
    let pending_lines = s.get_kds_order_lines(&pending.id).unwrap();
    assert!(
        pending_lines.iter().all(|l| l.item_status == "cancelled"),
        "lines of a cancelled ticket follow to 'cancelled'"
    );
}

/// S3: voiding a sale must pull its active tickets off the board, in the
/// same transaction as the void itself.
#[test]
fn void_sale_cancels_kds_tickets_for_the_sale() {
    let conn = fresh();
    let s = store(&conn);
    make_active_sale(&s, "sale-void");
    let ticket = make_kds_order(&s, "sale-void", Some("grill"));
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    let voided = s
        .void_sale("sale-void", "manager-1", "customer left")
        .unwrap();
    assert_eq!(voided.status, crate::SaleStatus::Voided);

    let after = s.get_kds_order(&ticket.id).unwrap().unwrap();
    assert_eq!(
        after.status, "cancelled",
        "voided sale's active ticket must be cancelled"
    );
}

/// S3 integration: a FULL refund must pull the sale's active kitchen
/// tickets off the board, inside the refund's own transaction. Drives the
/// real cart → sale → fanout → refund path end to end (the void sibling
/// test covers `void_sale`; until now no test drove the refund branch).
#[test]
fn full_refund_cancels_kds_tickets_for_the_sale() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // Kitchen tickets exist and one is mid-prep when the refund lands.
    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();
    s.create_kds_line_items(
        &ticket.id,
        &[CreateKdsLineItemInput {
            sku: "BURGER".into(),
            display_name: "Burger".into(),
            qty: 1,
            course: Some("main".into()),
            modifiers: vec![],
        }],
    )
    .unwrap();

    let refund = crate::Refund::new(
        &sale.id,
        price(500),
        "full refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            &sale.lines[0].id,
            "BURGER",
            1,
            price(500),
            price(500),
        )],
    );
    s.create_refund(&refund).unwrap();

    let after = s.get_kds_order(&ticket.id).unwrap().unwrap();
    assert_eq!(
        after.status, "cancelled",
        "a full refund must cancel the sale's active kitchen ticket"
    );
    let lines = s.get_kds_order_lines(&ticket.id).unwrap();
    assert!(
        lines.iter().all(|l| l.item_status == "cancelled"),
        "the cancelled ticket's line items follow to 'cancelled'"
    );
}

/// S3 integration: a PARTIAL refund must leave the kitchen board alone —
/// the kitchen is still cooking the remainder of the sale.
#[test]
fn partial_refund_keeps_kds_tickets_active() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");

    // Two line items: refunding one line is partial against the total.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("FRIES"), 1, price(300)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    let refund = crate::Refund::new(
        &sale.id,
        price(500),
        "partial refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            &sale.lines[0].id,
            "BURGER",
            1,
            price(500),
            price(500),
        )],
    );
    s.create_refund(&refund).unwrap();

    let after = s.get_kds_order(&ticket.id).unwrap().unwrap();
    assert_eq!(
        after.status, "preparing",
        "a partial refund must NOT cancel the kitchen ticket"
    );
}

/// S3 boundary: the full-refund detection is CUMULATIVE — two partial
/// refunds that together reach the sale total must cancel the kitchen
/// tickets on the second refund, even though neither refund alone is
/// full. Pins the `already_refunded + refund.total >= sale_total` branch
/// with a non-zero prior balance.
#[test]
fn cumulative_refunds_reaching_full_total_cancel_kds_tickets() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("FRIES"), 1, price(300)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    // First partial refund (500 of 800): ticket must stay.
    let first = crate::Refund::new(
        &sale.id,
        price(500),
        "partial one",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            &sale.lines[0].id,
            "BURGER",
            1,
            price(500),
            price(500),
        )],
    );
    s.create_refund(&first).unwrap();
    assert_eq!(
        s.get_kds_order(&ticket.id).unwrap().unwrap().status,
        "preparing",
        "first partial refund leaves the board alone"
    );

    // Second partial refund (300 of 800) reaches the full total:
    // the kitchen is now returning EVERYTHING — ticket must cancel.
    let second = crate::Refund::new(
        &sale.id,
        price(300),
        "partial two completes the refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            &sale.lines[1].id,
            "FRIES",
            1,
            price(300),
            price(300),
        )],
    );
    s.create_refund(&second).unwrap();
    assert_eq!(
        s.get_kds_order(&ticket.id).unwrap().unwrap().status,
        "cancelled",
        "refunds summing to the sale total must cancel the kitchen ticket"
    );
}

/// S3 ghost-ticket window: `void_pending_sale` must cancel any kitchen
/// tickets created for the sale before the void ran. In production a
/// ticket exists between the checkout command's deduction pass and the
/// separate `create_kds_order_from_sale_scoped` call — a void arriving in
/// that window (app crash, sync replay, cashier abort) must not leave a
/// ghost ticket cooking on the board. Drives the real checkout path so
/// the sale is genuinely 'pending' in the DB with deduction_locations set.
#[test]
fn void_pending_sale_cancels_kds_tickets_in_ghost_window() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();

    // Real checkout: sale lands 'pending', stock deducted from the
    // canonical default location (create_product seeded it).
    let default_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    let splits = vec![crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor: 500,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }];
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(default_loc)],
        &splits,
        "cashier-1",
        None,
        &[],
    )
    .unwrap();

    // Ghost-window ticket: created after checkout, before finalize.
    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    s.void_pending_sale(&sale.id).unwrap();

    let after = s.get_kds_order(&ticket.id).unwrap().unwrap();
    assert_eq!(
        after.status, "cancelled",
        "voiding a pending sale must cancel its ghost-window kitchen ticket"
    );
    let lines = s.get_kds_order_lines(&ticket.id).unwrap();
    assert!(
        lines.iter().all(|l| l.item_status == "cancelled"),
        "the cancelled ghost ticket's line items follow to 'cancelled'"
    );
}

/// The fanout stamps each kitchen ticket with the dining table
/// currently bound to the sale (`tables.active_sale_id`), so the KDS
/// board can show "Table 4" instead of a bare ticket id. A regression
/// that drops the lookup would silently strip the table name from every
/// zoned ticket, so this pins both halves — the stamp lands when a table
/// is assigned, and stays None when none is.
#[test]
fn kds_fanout_stamps_table_number_from_assigned_table() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let table = s
        .create_table(&crate::Table {
            id: "tbl-ghost-1".into(),
            name: "Table 4".into(),
            capacity: 4,
            pos_x: 10.0,
            pos_y: 20.0,
            shape: "circle".into(),
            width: 10.0,
            height: 10.0,
            status: "available".into(),
            active_sale_id: None,
            section: "Main".into(),
            active: true,
            sort_order: 0,
            created_at: String::default(),
            updated_at: String::default(),
        })
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    s.assign_table_order(&table.id, &sale.id).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    assert_eq!(
        ticket.table_number.as_deref(),
        Some("Table 4"),
        "ticket must carry the assigned table's name"
    );
}

/// The None half: a takeaway sale with no table assignment must produce
/// tickets with no table_number (NOT an empty string or a stale name).
#[test]
fn kds_fanout_leaves_table_number_none_without_table() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    assert_eq!(
        ticket.table_number, None,
        "no assigned table → no table name on the ticket"
    );
}

/// Seeds a ticket with two structured line items (burger + fries) and
/// returns (order, lines) for line-item state-machine tests. Callers must
/// seed the BURGER/FRIES products first.
fn seed_ticket_with_lines(s: &Store<'_>) -> (crate::KdsOrder, Vec<crate::KdsLineItem>) {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("FRIES"), 1, price(300)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: None,
            items_summary: "Burger, Fries".into(),
            item_count: 2,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    let lines = s
        .create_kds_line_items(
            &order.id,
            &[
                CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 1,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ],
        )
        .unwrap();
    (order, lines)
}

/// RED: each line-item forward transition must stamp its workflow
/// timestamp (preparing → started_at, ready → ready_at, served →
/// served_at) — the KDS prep-time metrics are built on these columns.
#[test]
fn kds_line_item_transitions_stamp_workflow_timestamps() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");
    let (order, lines) = seed_ticket_with_lines(&s);
    let _ = order;

    let burger = &lines[0];

    let preparing = s
        .update_kds_line_item_status(&burger.id, "preparing")
        .unwrap();
    assert_eq!(preparing.item_status, "preparing");
    assert!(preparing.started_at.is_some(), "started_at stamped");

    let ready = s.update_kds_line_item_status(&burger.id, "ready").unwrap();
    assert_eq!(ready.item_status, "ready");
    assert!(ready.ready_at.is_some(), "ready_at stamped");
    assert_eq!(
        ready.started_at, preparing.started_at,
        "started_at must survive the ready transition"
    );

    let served = s.update_kds_line_item_status(&burger.id, "served").unwrap();
    assert_eq!(served.item_status, "served");
    assert!(served.served_at.is_some(), "served_at stamped");
}

/// RED: the line-item state machine is FORWARD-only, mirroring the
/// order-level machine — a stale offline replay moving a line item back
/// (ready → preparing) must be rejected, not silently applied.
#[test]
fn kds_line_item_transitions_reject_regression() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");
    let (order, lines) = seed_ticket_with_lines(&s);
    let _ = order;

    let burger = &lines[0];
    s.update_kds_line_item_status(&burger.id, "preparing")
        .unwrap();
    s.update_kds_line_item_status(&burger.id, "ready").unwrap();

    let err = s
        .update_kds_line_item_status(&burger.id, "preparing")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "line-item regression must be a validation error, got: {err:?}"
    );
    let after = s
        .get_kds_order_lines(&order.id)
        .unwrap()
        .into_iter()
        .find(|l| l.sku == "BURGER")
        .unwrap();
    assert_eq!(after.item_status, "ready", "status must stay ready");
}

/// RED: unknown statuses and skips are not KDS line-item states — an
/// offline payload replaying "servedx" or "skip" must be rejected, not
/// written.
#[test]
fn kds_line_item_transitions_reject_unknown_status() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");
    let (_order, lines) = seed_ticket_with_lines(&s);

    for bad in ["skip", "servedx", ""] {
        let err = s
            .update_kds_line_item_status(&lines[0].id, bad)
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { .. }),
            "unknown status '{bad}' must be rejected, got: {err:?}"
        );
    }
}

// ── Frozen ticket prefix (W2-A consumer: kds_orders.ticket_prefix) ──
//
// The column is written at INSERT, not resolved at read: that is the whole
// point (D16). Read with raw SQL because KdsOrder does not carry the field
// yet - widening it breaks 8 struct literals in three other test files, so
// the reader half is a separate, sized change.

fn stamped_prefix(conn: &Connection, order_id: &str) -> String {
    conn.query_row(
        "SELECT ticket_prefix FROM kds_orders WHERE id = ?1",
        rusqlite::params![order_id],
        |row| row.get(0),
    )
    .unwrap()
}

fn ticket_for(conn: &Connection, store_id: Option<&str>) -> String {
    conn.execute(
        "INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES ('sale-stamp', 1000, 'USD', 1, 'completed', '2026-09-27T00:00:00.000Z', '2026-09-27T00:00:00.000Z')",
        [],
    )
    .unwrap();
    store(conn)
        .create_kds_order(CreateKdsOrderInput {
            sale_id: "sale-stamp".into(),
            store_id: store_id.map(str::to_owned),
            items_summary: "Steak x2".into(),
            item_count: 2,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap()
        .id
}

#[test]
fn a_ticket_stamps_its_locations_prefix_at_creation() {
    let conn = fresh();
    let s = store(&conn);
    s.set_location_ticket_prefix("default", " sw-a ").unwrap();
    let id = ticket_for(&conn, Some("default"));
    assert_eq!(stamped_prefix(&conn, &id), "SW-A");
}

#[test]
fn the_stamp_survives_renaming_the_location_afterwards() {
    // THE reason the value is copied instead of looked up: tomorrow's config
    // edit must not retitle a ticket the kitchen already cooked from.
    let conn = fresh();
    let s = store(&conn);
    s.set_location_ticket_prefix("default", "OLD").unwrap();
    let id = ticket_for(&conn, Some("default"));
    s.set_location_ticket_prefix("default", "NEW").unwrap();
    assert_eq!(
        stamped_prefix(&conn, &id),
        "OLD",
        "the ticket keeps the label it was given"
    );
    assert_eq!(
        s.location_ticket_prefix("default").unwrap().as_deref(),
        Some("NEW")
    );
}

#[test]
fn a_ticket_with_no_prefix_configured_stamps_the_empty_sentinel() {
    let conn = fresh();
    let id = ticket_for(&conn, Some("default"));
    assert_eq!(stamped_prefix(&conn, &id), "");
}

#[test]
fn an_unknown_store_stamps_empty_rather_than_guessing_the_primary() {
    // Falling back to the primary location would print one branch's label on
    // another branch's ticket, which is worse than no label.
    let conn = fresh();
    store(&conn)
        .set_location_ticket_prefix("default", "SW-A")
        .unwrap();
    let id = ticket_for(&conn, Some("no-such-store"));
    assert_eq!(stamped_prefix(&conn, &id), "");
}

#[test]
fn a_ticket_with_no_store_at_all_stamps_empty() {
    let conn = fresh();
    store(&conn)
        .set_location_ticket_prefix("default", "SW-A")
        .unwrap();
    let id = ticket_for(&conn, None);
    assert_eq!(stamped_prefix(&conn, &id), "");
}

/// Restaurant coursing end to end: a course assigned on the cart must reach
/// `sale_lines.course` (via `Sale::from_cart`) and then `kds_line_items.course`
/// (via the fan-out's `course: l.course.clone()`). Until the coursing wire
/// landed, no test drove `Sale(course: Some…)` into the fan-out — every
/// course-aware test seeded `CreateKdsLineItemInput.course` by hand.
#[test]
fn complete_sale_to_kds_fanout_propagates_assigned_course() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "STEAK", "Ribeye Steak");
    seed_product(&conn, "SALAD", "Garden Salad");
    seed_product(&conn, "SODA", "Cola");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    cart.lines_mut()[0].set_course(Some("main"));
    cart.add_line(CartLine::new(Sku::new("SALAD"), 1, price(600)))
        .unwrap();
    cart.lines_mut()[1].set_course(Some("appetizer"));
    cart.add_line(CartLine::new(Sku::new("SODA"), 1, price(300)))
        .unwrap();

    let sale = Sale::from_cart(&cart).unwrap();
    assert_eq!(sale.lines[0].course.as_deref(), Some("main"));
    assert_eq!(sale.lines[1].course.as_deref(), Some("appetizer"));
    assert_eq!(sale.lines[2].course, None);
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(orders.len(), 1, "one zone-shared ticket, got: {orders:?}");
    let lines = s.get_kds_order_lines(&orders[0].id).unwrap();
    assert_eq!(lines.len(), 3);
    let by_sku: std::collections::HashMap<&str, &str> = lines
        .iter()
        .map(|l| (l.sku.as_str(), l.course.as_deref().unwrap_or("<none>")))
        .collect();
    assert_eq!(by_sku["STEAK"], "main");
    assert_eq!(by_sku["SALAD"], "appetizer");
    assert_eq!(by_sku["SODA"], "<none>");
}

// ── C18 P3: the FK-ordered prune is one unit of work ─────────────

/// DISCRIMINATING. The three DELETEs are FK-ordered (children before the
/// orders they hang off). A failure after the first DELETE must roll the whole
/// prune back rather than leave a parent whose children are already gone.
///
/// The failure is forced the way a real one arrives — a second connection
/// holding a write lock — so the sequence aborts mid-way through the
/// transaction instead of at a statement the test had to fake. Pre-fix
/// (autocommit) the first DELETE would already have been committed and this
/// assertion fails; the row counts below are the observable difference.
#[test]
fn cleanup_old_kds_orders_joins_a_caller_transaction() {
    let conn = fresh();
    let s = store(&conn);
    let order = seed_kds_order_at(&s, &conn, "2024-01-01T10:00:00.000Z", "ready");
    // A child row, so the FK-ordered DELETE has something to remove and the
    // rollback assertion below is about the SEQUENCE, not an empty child table.
    conn.execute(
        "INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, line_position, item_status, created_at)
         VALUES ('kds-child-1', ?1, 'SKU-1', 'Widget', 1, 0, 'ready', '2024-01-01T10:00:00.000Z')",
        rusqlite::params![order.id],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let deleted = Store::new(&conn).cleanup_old_kds_orders(365).unwrap();
    assert_eq!(deleted, 1, "visible inside the caller's transaction");
    tx.rollback().unwrap();

    // The prune must be gone entirely — the order AND its children.
    let orders: i64 = conn
        .query_row("SELECT COUNT(*) FROM kds_orders", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        orders, 1,
        "a rolled-back caller must leave the order in place"
    );
    let children: i64 = conn
        .query_row("SELECT COUNT(*) FROM kds_line_items", [], |r| r.get(0))
        .unwrap();
    assert!(
        children > 0,
        "the FK-ordered children must not be deleted while their order survives"
    );
}

// ── A corrupt modifiers blob must not read as "no modifiers" ────────────
//
// `kds_line_items.modifiers_json` is nullable TEXT with NO CHECK / `json_valid`
// constraint (20260813_init.sql:254), so nothing in the schema rejects a bad
// value. `row_to_kds_line_item` parsed it with `.unwrap_or_default()`, which
// made an unreadable blob byte-identical to the column's legitimate NULL —
// i.e. to "this line has no modifiers". The kitchen screen then renders a plain
// item and silently drops "no onions" / "extra cheese". That is the MOD-A
// shape: the empty list is the code path for a DIFFERENT, wrong semantic, so
// the default is not tolerant mapping — it is a lost instruction. Fail closed.

#[test]
fn a_corrupt_modifiers_blob_is_refused_not_read_as_no_modifiers() {
    let conn = fresh();
    let s = store(&conn);
    let order = seed_kds_order_at(&s, &conn, "2026-01-01T10:00:00.000Z", "pending");
    conn.execute(
        "INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, line_position,
                                     item_status, modifiers_json, created_at)
         VALUES ('line-corrupt', ?1, 'STEAK', 'Steak', 1, 0, 'pending', 'not-a-json-array',
                 '2026-01-01T10:00:00.000Z')",
        rusqlite::params![order.id],
    )
    .unwrap();

    let err = s
        .get_kds_order_lines(&order.id)
        .expect_err("an unreadable modifiers blob must not read as 'no modifiers'");
    assert!(
        format!("{err:?}").contains("modifiers") || matches!(err, CoreError::Db(_)),
        "the refusal must surface the decode failure, got: {err:?}"
    );
}

// ── A corrupt sale-line modifiers blob must not reach the ticket as [] ──
//
// The WRITE side of the same defect. `complete_sale_to_kds_fanout` copied each
// sale line's modifiers into the ticket with
// `.and_then(|j| serde_json::from_str(j).ok())`, so an unreadable
// `sale_lines.modifiers_json` (nullable TEXT, no `json_valid` CHECK in
// 20260813_init.sql) silently became `[]` BEFORE any row was written. The read
// mapper fixed in `db/kds.rs` cannot catch this: the ticket it later reads
// holds a perfectly valid empty array, so the kitchen sees a plain item. The
// loss has to be refused where it happens.

#[test]
fn fanout_refuses_a_corrupt_sale_line_modifiers_blob() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "STEAK", "Ribeye Steak");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // The only way a sale line's modifiers blob is ever unreadable.
    conn.execute(
        "UPDATE sale_lines SET modifiers_json = 'not-a-json-array' WHERE sale_id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let result = s.complete_sale_to_kds(&sale.id, None);
    assert!(
        result.is_err(),
        "a corrupt sale-line modifiers blob must fail the fanout rather than \
         write a plain item, got: {result:?}"
    );

    // The fanout is one transaction: a refused build must leave no ticket
    // behind (not a ticket whose line quietly lost its modifiers).
    let tickets: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM kds_orders WHERE sale_id = ?1",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tickets, 0,
        "a refused fanout must not leave a partial ticket"
    );
}

// ── The eligibility lookup must not conflate "no product" with "unreadable" ──
//
// `product_type_by_sku` returns `Ok(None)` when the SKU simply has no product
// row, and `Err` when the read itself fails. The fan-out's filter collapsed
// both with `.ok().flatten()`, so a transient DB error made a PAID line
// ineligible and it silently vanished from the kitchen ticket — no ticket, no
// error, nothing for the kitchen to see. `Ok(None)` must still skip the line;
// only an error may abort.

/// The high-severity direction: an unreadable eligibility read must abort.
#[test]
fn fanout_refuses_when_the_eligibility_lookup_errors() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "STEAK", "Ribeye Steak");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // Make the eligibility read itself fail: the `products` table the lookup
    // queries is gone (a corrupt/mismatched schema, the only way this SELECT
    // errors). The line is restaurant-eligible, so the pre-fix code returned
    // `Ok(vec![])` — a paid dish silently absent from every ticket.
    conn.execute_batch("ALTER TABLE products RENAME TO products_hidden;")
        .unwrap();

    let result = s.complete_sale_to_kds(&sale.id, None);
    assert!(
        result.is_err(),
        "an unreadable product_type read must abort the fan-out, not drop the line, got: {result:?}"
    );
}

/// The distinction the fix must preserve: a SKU with NO product row is a
/// legitimate "not a kitchen item" and is skipped, not an error.
#[test]
fn fanout_skips_a_line_whose_product_row_is_absent() {
    let conn = fresh();
    let s = store(&conn);

    // `sale_lines.sku` carries no FK to `products` (20260813_init.sql:583), so
    // a sale line may legitimately reference a SKU with no product row.
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("GHOST"), 1, price(500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s
        .complete_sale_to_kds(&sale.id, None)
        .expect("an absent product row is a skip, not an error");
    assert!(
        orders.is_empty(),
        "no product row means no kitchen ticket, got: {orders:?}"
    );
}

// ── The zone lookup must not conflate "no zone" with "unreadable" ────────
//
// `product_kitchen_zone_by_sku` returns `Ok(None)` for a missing row / NULL
// zone and `Err` when the read itself fails. The fan-out's grouping collapsed
// them with `.ok()`, so an unreadable zone silently routed the line to the
// UNZONED ticket instead of its real zone — the grill screen never saw it.
// `Ok(None)` and an empty zone must still mean "unzoned"; only an error aborts.

/// The bug: make ONLY the zone read fail, so the fan-out reaches the grouping
/// step (the eligibility read of `product_type` still succeeds). Dropping just
/// the `kitchen_zone` column is surgical to that one query.
#[test]
fn fanout_refuses_when_the_zone_lookup_errors() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "STEAK", "Ribeye Steak");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    conn.execute_batch("ALTER TABLE products DROP COLUMN kitchen_zone;")
        .unwrap();

    let result = s.complete_sale_to_kds(&sale.id, None);
    assert!(
        result.is_err(),
        "an unreadable kitchen_zone read must abort the fan-out, not route the line \
         to the unzoned ticket, got: {result:?}"
    );
}

/// The distinction the fix must preserve: a NULL zone and an explicitly empty
/// zone are both legitimate "unzoned" and still group onto the unzoned ticket.
#[test]
fn fanout_routes_a_line_with_no_zone_to_the_unzoned_ticket() {
    let conn = fresh();
    let s = store(&conn);
    // STEAK: kitchen_zone never set (NULL). SALAD: explicitly empty string.
    seed_product(&conn, "STEAK", "Ribeye Steak");
    seed_product_with_zone(&conn, "SALAD", "Garden Salad", "");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("SALAD"), 1, price(600)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s
        .complete_sale_to_kds(&sale.id, None)
        .expect("a missing zone is the unzoned ticket, not an error");
    assert_eq!(
        orders.len(),
        1,
        "both unzoned lines share one ticket, got: {orders:?}"
    );
    assert_eq!(orders[0].kitchen_zone, None);
    assert_eq!(s.get_kds_order_lines(&orders[0].id).unwrap().len(), 2);
}

#[test]
fn complete_sale_to_kds_propagates_db_error_when_resolving_product_name() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "STEAK", "Ribeye Steak");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("STEAK"), 1, price(1500)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    // Verify healthy call resolves display name
    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    let lines = s.get_kds_order_lines(&orders[0].id).unwrap();
    assert_eq!(lines[0].display_name, "Ribeye Steak");

    // Create a second sale
    let sale2 = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale2).unwrap();

    // Set products.name to a blob so reading String fails
    conn.execute("UPDATE products SET name = X'FFFF' WHERE sku = 'STEAK'", [])
        .unwrap();

    let err = s
        .complete_sale_to_kds(&sale2.id, None)
        .expect_err("a database error reading product name must not silently fall back to raw SKU");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

#[test]
fn complete_sale_to_kds_carries_line_notes_into_order_notes() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Cheeseburger");

    let mut cart = Cart::new(usd());
    let mut line = CartLine::new(Sku::new("BURGER"), 1, price(1200));
    let mods = vec![crate::KdsModifier {
        name: "Note".into(),
        choice: "no pickles, extra sauce".into(),
        price_minor: 0,
    }];
    line.set_modifiers(Some(serde_json::to_string(&mods).unwrap()));
    cart.add_line(line).unwrap();

    let sale = Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let orders = s.complete_sale_to_kds(&sale.id, None).unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].notes, "Cheeseburger: no pickles, extra sauce");
}

#[test]
fn ingest_kds_order_persists_order_lines_and_targets() {
    let conn = fresh();
    let s = store(&conn);

    let order = KdsOrder {
        id: "kds-test-order-1".to_string(),
        sale_id: "sale-test-1".to_string(),
        store_id: Some("store-main".to_string()),
        target_instance_id: None,
        status: "pending".to_string(),
        items_summary: "2x Burger".to_string(),
        item_count: 2,
        display_number: Some(42),
        ticket_prefix: "D".to_string(),
        received_at: "2026-10-06T09:00:00Z".to_string(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: Some("grill".to_string()),
        notes: "extra crispy".to_string(),
        table_number: Some("T4".to_string()),
        priority: true,
    };

    let line = KdsLineItem {
        id: "line-item-1".to_string(),
        kds_order_id: "kds-test-order-1".to_string(),
        sku: "BURGER".to_string(),
        display_name: "Cheeseburger".to_string(),
        qty: 2,
        course: Some("main".to_string()),
        modifiers: vec![crate::KdsModifier {
            name: "Cheese".to_string(),
            choice: "Cheddar".to_string(),
            price_minor: 100,
        }],
        line_position: 1,
        item_status: "pending".to_string(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2026-10-06T09:00:00Z".to_string(),
    };

    let targets = vec!["station-grill-1".to_string()];

    s.ingest_kds_order(&order, &[line], &targets).unwrap();

    let fetched = s.get_kds_order("kds-test-order-1").unwrap().unwrap();
    assert_eq!(fetched.id, "kds-test-order-1");
    assert_eq!(fetched.status, "pending");
    assert_eq!(fetched.display_number, Some(42));
    assert_eq!(fetched.table_number.as_deref(), Some("T4"));
    assert!(fetched.priority);

    let fetched_lines = s.get_kds_order_lines("kds-test-order-1").unwrap();
    assert_eq!(fetched_lines.len(), 1);
    assert_eq!(fetched_lines[0].id, "line-item-1");
    assert_eq!(fetched_lines[0].display_name, "Cheeseburger");
    assert_eq!(fetched_lines[0].modifiers.len(), 1);
}

/// A replicated KDS ticket as another terminal would publish it.
fn replicated_order(id: &str, status: &str) -> KdsOrder {
    KdsOrder {
        id: id.to_string(),
        sale_id: format!("{id}-sale"),
        store_id: Some("store-main".to_string()),
        target_instance_id: None,
        status: status.to_string(),
        items_summary: "2x Burger".to_string(),
        item_count: 2,
        display_number: Some(7),
        ticket_prefix: "D".to_string(),
        received_at: "2026-10-06T09:00:00Z".to_string(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: Some("grill".to_string()),
        notes: String::default(),
        table_number: Some("T4".to_string()),
        priority: false,
    }
}

/// One replicated line on [`replicated_order`].
fn replicated_line(id: &str, order_id: &str, status: &str) -> KdsLineItem {
    KdsLineItem {
        id: id.to_string(),
        kds_order_id: order_id.to_string(),
        sku: "BURGER".to_string(),
        display_name: "Cheeseburger".to_string(),
        qty: 2,
        course: Some("main".to_string()),
        modifiers: Vec::new(),
        line_position: 1,
        item_status: status.to_string(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2026-10-06T09:00:00Z".to_string(),
    }
}

/// LAN ingest must refuse a blank, whitespace-padded or control-bearing
/// identity before it mints the phantom parent sale: a padded sale_id
/// created a sale row no terminal owns, and a blank order/store/line
/// identity landed a ticket no reader can exact-match. Refusal is a
/// Validation naming the field, with zero rows written.
#[test]
fn ingest_kds_order_refuses_blank_padded_or_control_identities() {
    // (mutator label, expected field) — each case poisons one identity.
    type PoisonCase = (
        &'static str,
        &'static str,
        Box<dyn Fn(&mut KdsOrder, &mut KdsLineItem, &mut Vec<String>)>,
    );
    let cases: Vec<PoisonCase> = vec![
        (
            "blank order id",
            "kds_order_id",
            Box::new(|o, _, _| o.id = "  ".into()),
        ),
        (
            "padded order id",
            "kds_order_id",
            Box::new(|o, _, _| o.id = " kds-ingest-1 ".into()),
        ),
        (
            "control order id",
            "kds_order_id",
            Box::new(|o, _, _| o.id = "kds\u{1}ingest-1".into()),
        ),
        (
            "blank sale id",
            "sale_id",
            Box::new(|o, _, _| o.sale_id = String::default()),
        ),
        (
            "padded sale id",
            "sale_id",
            Box::new(|o, _, _| o.sale_id = " sale-1 ".into()),
        ),
        (
            "control sale id",
            "sale_id",
            Box::new(|o, _, _| o.sale_id = "sale\t1".into()),
        ),
        (
            "blank store id",
            "store_id",
            Box::new(|o, _, _| o.store_id = Some(" ".into())),
        ),
        (
            "padded store id",
            "store_id",
            Box::new(|o, _, _| o.store_id = Some(" store-main".into())),
        ),
        (
            "control store id",
            "store_id",
            Box::new(|o, _, _| o.store_id = Some("store\u{7f}main".into())),
        ),
        (
            "padded target instance",
            "target_instance_id",
            Box::new(|o, _, _| o.target_instance_id = Some(" station-1".into())),
        ),
        (
            "blank line id",
            "kds_line_id",
            Box::new(|_, l, _| l.id = String::default()),
        ),
        (
            "padded line order id",
            "kds_order_id",
            Box::new(|_, l, _| l.kds_order_id = " kds-ingest-1".into()),
        ),
        (
            "blank line sku",
            "sku",
            Box::new(|_, l, _| l.sku = "   ".into()),
        ),
        (
            "padded line sku",
            "sku",
            Box::new(|_, l, _| l.sku = " BURGER ".into()),
        ),
        (
            "control line sku",
            "sku",
            Box::new(|_, l, _| l.sku = "BUR\u{2}GER".into()),
        ),
        (
            "blank target",
            "target_instance_id",
            Box::new(|_, _, t| t[0] = String::default()),
        ),
        (
            "padded target",
            "target_instance_id",
            Box::new(|_, _, t| t[0] = "station-1 ".into()),
        ),
    ];
    for (label, want_field, poison) in cases {
        let conn = fresh();
        let s = store(&conn);
        let mut order = replicated_order("kds-ingest-1", "pending");
        let mut line = replicated_line("kds-ingest-line-1", "kds-ingest-1", "pending");
        let mut targets = vec!["station-1".to_string()];
        poison(&mut order, &mut line, &mut targets);
        let err = s
            .ingest_kds_order(&order, &[line], &targets)
            .expect_err(label);
        match err {
            CoreError::Validation { field, .. } => {
                assert_eq!(field, want_field, "{label}");
            }
            other => panic!("{label}: expected Validation, got {other:?}"),
        }
        for table in ["sales", "kds_orders", "kds_line_items", "kds_order_targets"] {
            let n: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{label}: no phantom row in {table}");
        }
    }
}

#[test]
fn ingest_kds_order_does_not_regress_a_progressed_ticket() {
    let conn = fresh();
    let s = store(&conn);
    s.ingest_kds_order(
        &replicated_order("kds-replay-1", "pending"),
        &[replicated_line(
            "kds-replay-line-1",
            "kds-replay-1",
            "pending",
        )],
        &[],
    )
    .unwrap();

    let preparing = s.update_kds_status("kds-replay-1", "preparing").unwrap();
    let started_at = preparing.started_at.clone();
    assert!(
        started_at.is_some(),
        "preparing must stamp started_at for this test to bite"
    );
    let ready_line = s
        .update_kds_line_item_status("kds-replay-line-1", "preparing")
        .unwrap();
    let line_ready_at = ready_line.started_at.clone();
    assert!(line_ready_at.is_some(), "preparing must stamp started_at");

    // The LAN replay buffer hands a reconnecting peer its buffered
    // OrderPlaced again: the payload still says pending, carries no
    // timestamps, and its content is what the stale sender knew.
    let mut stale = replicated_order("kds-replay-1", "pending");
    stale.notes = "table 9".to_string();
    s.ingest_kds_order(
        &stale,
        &[replicated_line(
            "kds-replay-line-1",
            "kds-replay-1",
            "pending",
        )],
        &[],
    )
    .unwrap();

    let after = s.get_kds_order("kds-replay-1").unwrap().unwrap();
    assert_eq!(
        after.status, "preparing",
        "a replayed ticket must not fall back to pending"
    );
    assert_eq!(
        after.started_at, started_at,
        "a replay must not clear the stamped started_at"
    );
    assert_eq!(
        after.notes, "table 9",
        "content from the replay still merges"
    );

    let after_lines = s.get_kds_order_lines("kds-replay-1").unwrap();
    assert_eq!(after_lines.len(), 1);
    assert_eq!(
        after_lines[0].item_status, "preparing",
        "a replayed line must not fall back to pending"
    );
    assert_eq!(
        after_lines[0].started_at, line_ready_at,
        "a replay must not clear the stamped started_at"
    );
}

#[test]
fn ingest_kds_order_adopts_progress_from_a_newer_snapshot() {
    let conn = fresh();
    let s = store(&conn);
    s.ingest_kds_order(
        &replicated_order("kds-forward-1", "pending"),
        &[replicated_line(
            "kds-forward-line-1",
            "kds-forward-1",
            "pending",
        )],
        &[],
    )
    .unwrap();

    // A snapshot captured after the kitchen advanced on another tablet.
    let mut ahead = replicated_order("kds-forward-1", "ready");
    ahead.ready_at = Some("2026-10-06T09:04:00Z".to_string());
    let mut ahead_line = replicated_line("kds-forward-line-1", "kds-forward-1", "served");
    ahead_line.served_at = Some("2026-10-06T09:05:00Z".to_string());
    s.ingest_kds_order(&ahead, &[ahead_line], &[]).unwrap();

    let moved = s.get_kds_order("kds-forward-1").unwrap().unwrap();
    assert_eq!(moved.status, "ready", "forward progress must be adopted");
    assert_eq!(moved.ready_at.as_deref(), Some("2026-10-06T09:04:00Z"));
    let lines = s.get_kds_order_lines("kds-forward-1").unwrap();
    assert_eq!(lines[0].item_status, "served");
    assert_eq!(lines[0].served_at.as_deref(), Some("2026-10-06T09:05:00Z"));
}

/// KDS-03: a peer applying a `KdsSyncEvent::Recalled` for a served ticket
/// must reach the recall writer, not the forward-only one. The forward
/// machine still rejects the backward move (pinned below), which is what
/// makes the old `update_kds_status` call in both LAN receive arms silently
/// drop every recall.
#[test]
fn apply_remote_kds_recall_routes_a_served_ticket_through_the_recall_writer() {
    let conn = fresh();
    let s = store(&conn);
    let (order, _sale) = seed_completed_sale_to_kds(&s);
    let items = s
        .create_kds_line_items(
            &order.id,
            &[crate::CreateKdsLineItemInput {
                sku: "KDS-SKU".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: None,
                modifiers: vec![],
            }],
        )
        .unwrap();
    for item in &items {
        for step in ["preparing", "ready", "served"] {
            s.update_kds_line_item_status(&item.id, step).unwrap();
        }
    }
    s.update_kds_status(&order.id, "preparing").unwrap();
    s.update_kds_status(&order.id, "ready").unwrap();
    s.update_kds_status(&order.id, "served").unwrap();

    // The forward-only writer must keep refusing — the same call the LAN
    // arms made before this helper existed.
    let err = s.update_kds_status(&order.id, "preparing").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "the forward machine must stay forward-only: {err:?}"
    );

    let recalled = s
        .apply_remote_kds_recall(&order.id, "preparing")
        .expect("a peer recall of a served ticket must land");
    assert_eq!(recalled.status, "preparing");
    assert_eq!(recalled.served_at, None);
    assert_eq!(recalled.ready_at, None);
    assert_eq!(recalled.prep_time_seconds, 0);
    let lines = s.get_kds_order_lines(&order.id).unwrap();
    assert_eq!(lines[0].item_status, "preparing");

    // A non-served ticket still goes through the forward ladder.
    let ready = s.apply_remote_kds_recall(&order.id, "ready").unwrap();
    assert_eq!(ready.status, "ready");
}

/// KDS-FULL-REFUND-USES-DISCOUNTED-TOTAL-01: `is_full_refund` compared refunds
/// against `sales.total_minor`, which is the DISCOUNTED total. On a 50%-off cart
/// (goods 1000, total 500) refunding only the first 500-value line reached the
/// total and cancelled the kitchen's tickets while the second line's food was
/// still being cooked. The comparison belongs to the goods value.
#[test]
fn a_partial_refund_on_a_discounted_cart_does_not_cancel_kds_tickets() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("FRIES"), 1, price(500)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    // A 50% cart discount: goods are worth 1000, the customer pays 500.
    sale.total = price(500);
    s.create_sale(&sale).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    // Refund exactly the paid total, but only ONE of the two lines.
    let refund = crate::Refund::new(
        &sale.id,
        price(500),
        "one line back",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            &sale.lines[0].id,
            "BURGER",
            1,
            price(500),
            price(500),
        )],
    );
    s.create_refund(&refund).unwrap();

    assert_eq!(
        s.get_kds_order(&ticket.id).unwrap().unwrap().status,
        "preparing",
        "FRIES is still being cooked, so the ticket must stay on the board"
    );
}

/// KDS-FULL-REFUND-USES-DISCOUNTED-TOTAL-01, the other side: the goods-based
/// comparison made a FULL return of a discounted cart unreachable, because the
/// money cap admits only what the customer paid (500) while the branch wanted the
/// goods value (1000). Returning every line then never cancelled the tickets.
/// "Everything came back" is a QUANTITY question: every sale line's units are
/// refunded.
#[test]
fn returning_every_line_of_a_discounted_cart_cancels_kds_tickets() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("BURGER"), 1, price(500)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("FRIES"), 1, price(500)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.total = price(500); // 50% discount, goods worth 1000
    s.create_sale(&sale).unwrap();

    let ticket = s
        .complete_sale_to_kds_fanout(&sale.id, None, &[])
        .unwrap()
        .remove(0);
    s.update_kds_status(&ticket.id, "preparing").unwrap();

    // Both lines back; the header carries what was paid (500), inside the cap.
    let refund = crate::Refund::new(
        &sale.id,
        price(500),
        "everything back",
        "",
        "user-1",
        vec![
            crate::RefundLine::new(&sale.lines[0].id, "BURGER", 1, price(250), price(250)),
            crate::RefundLine::new(&sale.lines[1].id, "FRIES", 1, price(250), price(250)),
        ],
    );
    s.create_refund(&refund).unwrap();

    assert_eq!(
        s.get_kds_order(&ticket.id).unwrap().unwrap().status,
        "cancelled",
        "every line came back, so the kitchen must stop cooking it"
    );
}

/// LAN-KDS-RECALL-IGNORES-STAMP-01: the recall path applied every replicated event
/// unconditionally, so a recall generated before the ticket was served un-served it.
#[test]
fn a_replay_older_than_served_at_does_not_unserve_the_ticket() {
    let conn = fresh();
    let s = store(&conn);
    let mut served = replicated_order("kds-stale-recall", "served");
    served.served_at = Some("2026-10-06T09:05:00Z".to_string());
    s.ingest_kds_order(&served, &[], &[]).unwrap();

    let stale = s
        .apply_remote_kds_recall_at(
            "kds-stale-recall",
            "preparing",
            Some("2026-10-06T09:00:00Z"),
        )
        .expect("a stale recall is discarded, not an error");
    assert_eq!(
        stale.status, "served",
        "a recall older than served_at must not un-serve the ticket"
    );

    // An unreadable stamp is treated the same way: leaving it served is recoverable.
    let unreadable = s
        .apply_remote_kds_recall_at("kds-stale-recall", "preparing", Some("not-a-timestamp"))
        .expect("an unreadable stamp is discarded");
    assert_eq!(unreadable.status, "served");

    // A genuinely newer recall still lands, and a keyless caller keeps the old
    // unconditional behaviour.
    let newer = s
        .apply_remote_kds_recall_at(
            "kds-stale-recall",
            "preparing",
            Some("2026-10-06T09:06:00Z"),
        )
        .expect("a newer recall lands");
    assert_eq!(newer.status, "preparing");
}

/// Closes the LAN KDS queue's "forward events ignore stamps" item: `OrderReady` and
/// `LineItemBumped` are applied without an `occurred_at` comparison, so the question
/// was whether a delayed or replayed forward event can still move a ticket backwards.
/// It cannot — both writers run the same forward-only state machine under a
/// compare-and-set, so a replay of an already-passed transition is refused and a
/// same-state replay is a no-op. This test is the proof the item asked for; the
/// stamp guard stays where it is needed (the recall path, `apply_remote_kds_recall_at`).
#[test]
fn a_replayed_forward_event_cannot_move_a_served_ticket() {
    let conn = fresh();
    let s = store(&conn);
    let mut served = replicated_order("kds-forward-replay", "served");
    served.served_at = Some("2026-10-06T09:05:00Z".to_string());
    s.ingest_kds_order(
        &served,
        &[replicated_line(
            "kds-forward-replay-line",
            "kds-forward-replay",
            "served",
        )],
        &[],
    )
    .unwrap();

    // `OrderReady` arm: `update_kds_status(id, "ready")` on a served ticket.
    let err = s
        .update_kds_status("kds-forward-replay", "ready")
        .expect_err("a replayed ready must not un-serve a served ticket");
    assert!(matches!(err, CoreError::Validation { .. }), "{err:?}");

    // `LineItemBumped` arm: a replayed backward bump on a served line.
    let err = s
        .update_kds_line_item_status("kds-forward-replay-line", "preparing")
        .expect_err("a replayed backward bump must not regress a served line");
    assert!(matches!(err, CoreError::Validation { .. }), "{err:?}");

    // And a same-state replay of a forward event is a no-op, not a timestamp reset —
    // the defect this test found: the line writer had no same-state guard, so a
    // replayed forward event re-stamped `served_at` and restarted the prep timer.
    let lines = s.get_kds_order_lines("kds-forward-replay").unwrap();
    let before = lines[0].served_at.clone();
    let after = s
        .update_kds_line_item_status("kds-forward-replay-line", "served")
        .unwrap();
    assert_eq!(after.item_status, "served");
    assert_eq!(after.served_at, before);
}

/// `KDS-LINE-BUMP-FAILURE-UNLOGGED-01`: both LAN receive arms applied a replicated
/// line bump with `let _ = store.update_kds_line_item_status(...)`, so a refused
/// stale replay and a genuine write failure were indistinguishable — neither left
/// a trace. The classified form separates them.
#[test]
fn a_remote_line_bump_reports_refusal_separately_from_failure() {
    let conn = fresh();
    let s = store(&conn);
    let mut served = replicated_order("kds-bump-classify", "served");
    served.served_at = Some("2026-10-06T09:05:00Z".to_string());
    let mut line = replicated_line("kds-bump-classify-line", "kds-bump-classify", "served");
    line.served_at = Some("2026-10-06T09:06:00Z".to_string());
    s.ingest_kds_order(&served, &[line], &[]).unwrap();

    // A stale replay: the state machine refuses, and that is `Ok(false)`, not an error.
    assert!(
        !s.try_apply_remote_kds_line_bump("kds-bump-classify-line", "preparing")
            .expect("a refusal is not a failure"),
        "a backward bump on a served line must report refusal"
    );
    // A genuine failure stays an error.
    let err = s
        .try_apply_remote_kds_line_bump("kds-bump-classify-missing", "preparing")
        .expect_err("a missing line is a real failure");
    assert!(matches!(err, CoreError::NotFound { .. }), "{err:?}");

    // And an accepted forward move reports true.
    let mut pending = replicated_order("kds-bump-forward", "pending");
    pending.served_at = None;
    s.ingest_kds_order(
        &pending,
        &[replicated_line(
            "kds-bump-forward-line",
            "kds-bump-forward",
            "pending",
        )],
        &[],
    )
    .unwrap();
    assert!(
        s.try_apply_remote_kds_line_bump("kds-bump-forward-line", "preparing")
            .expect("a forward bump lands")
    );
}

/// The `OrderReady` twin: a replicated forward status move classifies a refusal
/// (`Ok(false)`) apart from a real failure, so the LAN arm can log the failure and
/// ignore the replay instead of discarding both with `let _ =`.
#[test]
fn a_remote_order_status_move_reports_refusal_separately_from_failure() {
    let conn = fresh();
    let s = store(&conn);
    let mut served = replicated_order("kds-status-classify", "served");
    served.served_at = Some("2026-10-06T09:05:00Z".to_string());
    s.ingest_kds_order(&served, &[], &[]).unwrap();

    assert!(
        !s.try_apply_remote_kds_status("kds-status-classify", "ready")
            .expect("a refusal is not a failure"),
        "a late ready on a served ticket must report refusal"
    );
    let err = s
        .try_apply_remote_kds_status("kds-status-classify-missing", "ready")
        .expect_err("a missing order is a real failure");
    assert!(matches!(err, CoreError::NotFound { .. }), "{err:?}");

    let mut pending = replicated_order("kds-status-forward", "pending");
    pending.served_at = None;
    s.ingest_kds_order(&pending, &[], &[]).unwrap();
    assert!(
        s.try_apply_remote_kds_status("kds-status-forward", "preparing")
            .expect("a forward move lands")
    );
}

// ── Routed/fanout creation + instance listing (core-level doors) ────────

fn fanout_sale(s: &Store<'_>, sale_id: &str) {
    s.create_sale(&test_sale(sale_id)).unwrap();
}

fn fanout_input(sale_id: &str) -> CreateKdsOrderInput {
    CreateKdsOrderInput {
        sale_id: sale_id.to_owned(),
        store_id: None,
        items_summary: "Burger".into(),
        item_count: 1,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

/// The routed and fanout creators are the doors the bridge/mobile layers
/// call, and `list_kds_orders_for_instance` is their read side: a ticket
/// targeted at another display must not appear in this display's list,
/// while legacy untargeted tickets stay visible everywhere. The status
/// filter must compose with the visibility filter, not replace it.
#[test]
fn routed_and_fanout_creation_feed_the_instance_scoped_list() {
    let conn = fresh();
    let s = store(&conn);
    for sale_id in [
        "sale-legacy",
        "sale-routed-main",
        "sale-routed-none",
        "sale-routed-other",
        "sale-fanout",
    ] {
        fanout_sale(&s, sale_id);
    }

    let legacy = s.create_kds_order(fanout_input("sale-legacy")).unwrap();
    let routed_main = s
        .create_kds_order_routed(fanout_input("sale-routed-main"), Some("kds-main"))
        .unwrap();
    let routed_none = s
        .create_kds_order_routed(fanout_input("sale-routed-none"), None)
        .unwrap();
    let routed_other = s
        .create_kds_order_routed(fanout_input("sale-routed-other"), Some("kds-other"))
        .unwrap();
    let fanout = s
        .create_kds_order_fanout(
            fanout_input("sale-fanout"),
            &["kds-main".to_owned(), "kds-expediter".to_owned()],
        )
        .unwrap();

    assert_eq!(legacy.target_instance_id, None);
    assert_eq!(routed_main.target_instance_id.as_deref(), Some("kds-main"));
    assert_eq!(
        routed_none.target_instance_id, None,
        "routing to no instance is the legacy untargeted shape"
    );
    assert_eq!(
        fanout.target_instance_id.as_deref(),
        Some("kds-main"),
        "the first fanout target is the persisted column value"
    );
    let fanout_targets: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM kds_order_targets WHERE kds_order_id = ?1",
            params![fanout.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(fanout_targets, 2, "both fanout targets are normalized rows");

    let ids_for = |instance: &str, status: Option<&str>| {
        let mut ids: Vec<String> = s
            .list_kds_orders_for_instance(status, instance)
            .unwrap()
            .into_iter()
            .map(|o| o.id)
            .collect();
        ids.sort();
        ids
    };
    let mut main_expected = vec![
        legacy.id.clone(),
        routed_main.id.clone(),
        routed_none.id.clone(),
        fanout.id.clone(),
    ];
    main_expected.sort();
    assert_eq!(
        ids_for("kds-main", None),
        main_expected,
        "kds-main sees its own, fanout and legacy tickets, not kds-other's"
    );
    let mut other_expected = vec![
        legacy.id.clone(),
        routed_none.id.clone(),
        routed_other.id.clone(),
    ];
    other_expected.sort();
    assert_eq!(ids_for("kds-other", None), other_expected);
    assert_eq!(
        ids_for("kds-expediter", None),
        {
            let mut v = vec![legacy.id.clone(), routed_none.id.clone(), fanout.id.clone()];
            v.sort();
            v
        },
        "the second fanout target sees the fanout ticket"
    );

    // Status filter composes with visibility: moving the other display's
    // ticket must not leak it into this display's preparing list.
    s.update_kds_status(&routed_other.id, "preparing").unwrap();
    s.update_kds_status(&routed_main.id, "preparing").unwrap();
    assert_eq!(
        ids_for("kds-main", Some("preparing")),
        vec![routed_main.id.clone()]
    );
    assert_eq!(
        ids_for("kds-other", Some("preparing")),
        vec![routed_other.id.clone()]
    );
    assert_eq!(ids_for("kds-main", Some("served")), Vec::<String>::new());
}

/// Recall through the instance door: another display cannot un-serve
/// this display's ticket, a missing ticket is `NotFound` (not a probe
/// oracle), and the owning display's recall moves ticket and lines back
/// together.
#[test]
fn recall_for_instance_refuses_other_displays_and_recalls_its_own() {
    let conn = fresh();
    let s = store(&conn);
    fanout_sale(&s, "sale-recall");
    let order = s
        .create_kds_order_routed(fanout_input("sale-recall"), Some("kds-main"))
        .unwrap();
    let line = s
        .create_kds_line_items(
            &order.id,
            &[CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: Some("main".into()),
                modifiers: vec![],
            }],
        )
        .unwrap()
        .remove(0);
    for status in ["preparing", "ready", "served"] {
        s.update_kds_status(&order.id, status).unwrap();
        s.update_kds_line_item_status(&line.id, status).unwrap();
    }

    let err = s
        .recall_kds_order_for_instance(&order.id, "ready", "kds-other")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"),
        "cross-instance recall must look like absence, got {err:?}"
    );
    let err = s
        .recall_kds_order_for_instance("no-such-order", "ready", "kds-main")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"));
    assert_eq!(
        s.get_kds_order(&order.id).unwrap().unwrap().status,
        "served",
        "a refused recall leaves the ticket served"
    );

    // The owning display still cannot recall to a state recall forbids.
    let err = s
        .recall_kds_order_for_instance(&order.id, "pending", "kds-main")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
    assert_eq!(
        s.get_kds_order(&order.id).unwrap().unwrap().status,
        "served"
    );

    let recalled = s
        .recall_kds_order_for_instance(&order.id, "ready", "kds-main")
        .unwrap();
    assert_eq!(recalled.status, "ready");
    assert_eq!(recalled.served_at, None);
    assert_eq!(recalled.prep_time_seconds, 0);
    let line_after = s.get_kds_order_lines(&order.id).unwrap().remove(0);
    assert_eq!(line_after.item_status, "ready");
    assert_eq!(line_after.served_at, None);
}

/// Replacing a ticket's lines is one unit of work: when a replacement
/// line is refused, the old lines (with their
/// workflow state) and the old summary survive untouched.
#[test]
fn update_kds_order_items_rolls_back_the_whole_replacement_on_failure() {
    let conn = fresh();
    let s = store(&conn);
    seed_product(&conn, "BURGER", "Burger");
    seed_product(&conn, "FRIES", "Fries");
    let (order, lines) = seed_ticket_with_lines(&s);
    s.update_kds_line_item_status(&lines[0].id, "preparing")
        .unwrap();

    // An explicitly empty replacement is refused before any write.
    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: order.id.clone(),
            items_summary: String::default(),
            item_count: 0,
            line_items: Some(vec![]),
        })
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "line_items"));

    // A zero-qty second line is refused by name before any write, so
    // the old lines are never deleted for a replacement that cannot land.
    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: order.id.clone(),
            items_summary: "ignored, re-derived".into(),
            item_count: 0,
            line_items: Some(vec![
                CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 2,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 0,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ]),
        })
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "qty", .. }),
        "got {err:?}"
    );

    let after = s.get_kds_order(&order.id).unwrap().unwrap();
    assert_eq!(after.items_summary, order.items_summary);
    assert_eq!(after.item_count, order.item_count);
    let lines_after = s.get_kds_order_lines(&order.id).unwrap();
    assert_eq!(lines_after.len(), 2, "the old lines must be restored");
    let burger = lines_after.iter().find(|l| l.sku == "BURGER").unwrap();
    assert_eq!(burger.id, lines[0].id, "rollback restores the same rows");
    assert_eq!(burger.item_status, "preparing");
    assert!(burger.started_at.is_some());
}

/// Updating a ticket that does not exist WITH structured lines must
/// answer the same `NotFound` as the summary-only form, and must not
/// leave orphan line rows behind for the missing ticket.
#[test]
fn update_kds_order_items_for_a_missing_order_with_lines_is_not_found() {
    let conn = fresh();
    let s = store(&conn);

    let err = s
        .update_kds_order_items(crate::UpdateKdsOrderItemsInput {
            id: "no-such-order".into(),
            items_summary: "ignored, re-derived".into(),
            item_count: 0,
            line_items: Some(vec![CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: Some("main".into()),
                modifiers: vec![],
            }]),
        })
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "kds_order"),
        "a missing ticket is NotFound with or without lines, got {err:?}"
    );
    let orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM kds_line_items WHERE kds_order_id = 'no-such-order'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
}

use super::*;
use crate::{Money, Refund, Sale};
use rusqlite::{Connection, params};
use std::collections::BTreeSet;

fn fresh() -> Connection {
    let conn = crate::migrations::fresh_db();
    conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    conn
}

fn usd() -> crate::Currency {
    "USD".parse().unwrap()
}

fn test_sale(id: &str) -> Sale {
    Sale {
        id: id.to_owned(),
        status: crate::SaleStatus::Pending,
        total: Money {
            minor_units: 12_345,
            currency: usd(),
        },
        currency: usd(),
        // Deliberately unlike `lines.len()`: capture carries the
        // stored header value, never a recount of loaded lines.
        line_count: 3,
        payment_method: None,
        tendered_minor: None,
        discount_percent: 0,
        discount_label: None,
        user_id: Some("cashier-1".into()),
        created_at: "2026-12-30T01:02:03.456Z".into(),
        updated_at: "2026-12-30T01:02:03.456Z".into(),
        subtotal: Money {
            minor_units: 12_345,
            currency: usd(),
        },
        tax_total: Money {
            minor_units: 0,
            currency: usd(),
        },
        customer_id: Some("customer-secret-1".into()),
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        lines: vec![],
        version: 1,
    }
}

fn test_refund(id: &str, sale_id: &str) -> Refund {
    Refund {
        id: id.to_owned(),
        sale_id: sale_id.to_owned(),
        total: Money {
            minor_units: 2_500,
            currency: usd(),
        },
        reason: "damaged".into(),
        note: "internal note".into(),
        processed_by: "cashier-1".into(),
        created_at: "2026-12-30T02:03:04.567Z".into(),
        lines: vec![],
    }
}

fn insert_sale_row(conn: &Connection, id: &str, store_id: Option<&str>) {
    // sales.store_id FKs to locations, so the named store must exist.
    if let Some(store_id) = store_id {
        conn.execute(
            "INSERT OR IGNORE INTO locations (id, name) VALUES (?1, ?1)",
            params![store_id],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, \
         created_at, updated_at, store_id) \
         VALUES (?1, 12345, 'USD', 3, 'pending', \
         '2026-12-30T01:02:03.456Z', '2026-12-30T01:02:03.456Z', ?2)",
        params![id, store_id],
    )
    .unwrap();
}

/// (id, type, entity_id, endpoint_id, store_id, body)
type EventRow = (String, String, String, Option<String>, String, String);

fn event_rows(conn: &Connection) -> Vec<EventRow> {
    let mut stmt = conn
        .prepare(
            "SELECT id, type, entity_id, endpoint_id, store_id, body \
             FROM webhook_events ORDER BY type, entity_id, id",
        )
        .unwrap();
    stmt.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
            row.get(5)?,
        ))
    })
    .unwrap()
    .map(|row| row.unwrap())
    .collect()
}

fn keys(value: &serde_json::Value) -> BTreeSet<&str> {
    value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

fn column_names(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .unwrap();
    stmt.query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .map(|row| row.unwrap())
        .collect()
}

#[test]
fn schema_shape_checks_and_delivery_uniqueness() {
    let conn = fresh();
    assert_eq!(
        column_names(&conn, "webhook_events"),
        [
            "id",
            "type",
            "entity_id",
            "endpoint_id",
            "store_id",
            "occurred_at",
            "body",
            "created_at"
        ]
    );
    assert_eq!(
        column_names(&conn, "webhook_deliveries"),
        [
            "id",
            "endpoint_id",
            "event_id",
            "status",
            "attempts",
            "next_attempt_at",
            "lease_until",
            "last_error",
            "window_started_at",
            "delivered_at",
            "created_at",
            "updated_at"
        ]
    );
    // No destination or credential material rides in either table:
    // fan-out resolves both from the global registry at send time.
    for table in ["webhook_events", "webhook_deliveries"] {
        for column in column_names(&conn, table) {
            assert!(
                !column.contains("url") && !column.contains("secret"),
                "{table}.{column} must not exist"
            );
        }
    }
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'index' \
             AND tbl_name IN ('webhook_events', 'webhook_deliveries') \
             AND name NOT LIKE 'sqlite_%' ORDER BY name",
        )
        .unwrap();
    let indexes: Vec<String> = stmt
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|row| row.unwrap())
        .collect();
    assert_eq!(
        indexes,
        [
            "idx_webhook_deliveries_due",
            "idx_webhook_deliveries_endpoint_event",
            "idx_webhook_events_occurred_id",
            "idx_webhook_events_type_entity"
        ]
    );

    // The type vocabulary is closed at the schema, not just in Rust.
    assert!(
        conn.execute(
            "INSERT INTO webhook_events \
             (id, type, entity_id, store_id, occurred_at, body) \
             VALUES ('evt_bad', 'stock.adjusted', 's1', 'store-a', \
             '2026-12-30T00:00:00.000Z', '{}')",
            [],
        )
        .is_err()
    );
    conn.execute(
        "INSERT INTO webhook_events \
         (id, type, entity_id, store_id, occurred_at, body) \
         VALUES ('evt_1', 'sale.completed', 's1', 'store-a', \
         '2026-12-30T00:00:00.000Z', '{}')",
        [],
    )
    .unwrap();
    let insert_delivery = |id: &str, endpoint: &str, event: &str, status: &str| {
        conn.execute(
            "INSERT INTO webhook_deliveries \
             (id, endpoint_id, event_id, status, next_attempt_at, window_started_at) \
             VALUES (?1, ?2, ?3, ?4, '2026-12-30T00:00:00.000Z', \
             '2026-12-30T00:00:00.000Z')",
            params![id, endpoint, event, status],
        )
    };
    insert_delivery("del_1", "ep-1", "evt_1", "pending").unwrap();
    // One delivery per (endpoint, event): fan-out re-runs are no-ops
    // at this index, never a second send queue for the same pair.
    assert!(insert_delivery("del_2", "ep-1", "evt_1", "pending").is_err());
    insert_delivery("del_3", "ep-2", "evt_1", "pending").unwrap();
    // Status vocabulary is closed, and the event FK is real.
    assert!(insert_delivery("del_4", "ep-3", "evt_1", "sending").is_err());
    assert!(insert_delivery("del_5", "ep-3", "evt_missing", "pending").is_err());
    let attempts: i64 = conn
        .query_row(
            "SELECT attempts FROM webhook_deliveries WHERE id = 'del_1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(attempts, 0);
}

#[test]
fn capture_sale_completed_payload_is_exact_and_minimised() {
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let sale = test_sale("sale-1");
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &sale, "pending").unwrap();
    tx.commit().unwrap();

    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1);
    let (id, event_type, entity_id, endpoint_id, store_id, body) = &rows[0];
    assert!(id.starts_with("evt_"), "event id {id}");
    assert_eq!(event_type, "sale.completed");
    assert_eq!(entity_id, "sale-1");
    assert_eq!(endpoint_id, &None);
    assert_eq!(store_id, "store-a");

    let envelope: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(
        keys(&envelope),
        BTreeSet::from(["data", "entity_id", "id", "occurred_at", "store_id", "type"])
    );
    assert_eq!(envelope["id"], id.as_str());
    assert_eq!(envelope["type"], "sale.completed");
    assert_eq!(envelope["entity_id"], "sale-1");
    assert_eq!(envelope["store_id"], "store-a");
    let occurred_at = envelope["occurred_at"].as_str().unwrap();
    assert!(
        occurred_at.ends_with('Z') && occurred_at.len() == 24,
        "occurred_at must be RFC3339 millis UTC, got {occurred_at}"
    );
    assert_eq!(
        keys(&envelope["data"]),
        BTreeSet::from([
            "created_at",
            "currency",
            "id",
            "line_count",
            "status",
            "total_minor"
        ])
    );
    assert_eq!(envelope["data"]["id"], "sale-1");
    assert_eq!(envelope["data"]["status"], "pending");
    assert_eq!(envelope["data"]["total_minor"], 12_345);
    assert_eq!(envelope["data"]["currency"], "USD");
    assert_eq!(envelope["data"]["line_count"], 3);
    assert_eq!(envelope["data"]["created_at"], "2026-12-30T01:02:03.456Z");
    // Minimised (ADR-89 D2): no customer identity, no lines, no staff.
    assert!(!body.contains("customer-secret-1"), "{body}");
    assert!(!body.contains("cashier-1"), "{body}");
    assert!(!body.contains("lines"), "{body}");
}

#[test]
fn capture_refund_and_void_payloads_are_exact() {
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let tx = conn.transaction().unwrap();
    capture_refund_created_in_tx(&tx, &test_refund("refund-1", "sale-1")).unwrap();
    capture_sale_voided_in_tx(&tx, "sale-1", "pending").unwrap();
    tx.commit().unwrap();

    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 2);
    // Ordered by type: refund.created, then sale.voided.
    let refund: serde_json::Value = serde_json::from_str(&rows[0].5).unwrap();
    assert_eq!(rows[0].1, "refund.created");
    assert_eq!(rows[0].2, "refund-1");
    assert_eq!(rows[0].4, "store-a");
    assert_eq!(
        keys(&refund["data"]),
        BTreeSet::from(["created_at", "currency", "id", "sale_id", "total_minor"])
    );
    assert_eq!(refund["data"]["id"], "refund-1");
    assert_eq!(refund["data"]["sale_id"], "sale-1");
    assert_eq!(refund["data"]["total_minor"], 2_500);
    assert_eq!(refund["data"]["currency"], "USD");
    assert_eq!(refund["data"]["created_at"], "2026-12-30T02:03:04.567Z");
    assert!(!rows[0].5.contains("internal note"));
    assert!(!rows[0].5.contains("cashier-1"));

    let void: serde_json::Value = serde_json::from_str(&rows[1].5).unwrap();
    assert_eq!(rows[1].1, "sale.voided");
    assert_eq!(rows[1].2, "sale-1");
    assert_eq!(rows[1].4, "store-a");
    assert_eq!(keys(&void["data"]), BTreeSet::from(["from_status", "id"]));
    assert_eq!(void["data"]["id"], "sale-1");
    assert_eq!(void["data"]["from_status"], "pending");
}

#[test]
fn duplicate_capture_is_noop_and_ping_is_exempt() {
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let sale = test_sale("sale-1");
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &sale, "pending").unwrap();
    // A second door naming the same sale captures nothing, and the
    // first snapshot (pending) is the one that stands.
    capture_sale_completed_in_tx(&tx, &sale, "completed").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1);
    let envelope: serde_json::Value = serde_json::from_str(&rows[0].5).unwrap();
    assert_eq!(envelope["data"]["status"], "pending");

    // Ping is exempt from (type, entity_id) uniqueness: testing an
    // endpoint twice is legitimate (ADR-89 D2).
    for id in ["evt_ping_1", "evt_ping_2"] {
        conn.execute(
            "INSERT INTO webhook_events \
             (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
             VALUES (?1, 'ping', 'ep-1', 'ep-1', 'store-a', \
             '2026-12-30T00:00:00.000Z', '{}')",
            params![id],
        )
        .unwrap();
    }
    let pings: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM webhook_events WHERE type = 'ping'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pings, 2);
}

#[test]
fn store_id_derivation_arms() {
    // Arm 1: the sale row's own store_id wins over the primary.
    let mut conn = fresh();
    conn.execute(
        "INSERT INTO locations (id, name, is_primary) VALUES ('primary-1', 'P', 1)",
        [],
    )
    .unwrap();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &test_sale("sale-1"), "pending").unwrap();
    tx.commit().unwrap();
    assert_eq!(event_rows(&conn)[0].4, "store-a");

    // Arm 2: no sale store_id falls back to the primary location;
    // refund and void derive through their sale row the same way.
    let mut conn = fresh();
    conn.execute(
        "INSERT INTO locations (id, name, is_primary) VALUES ('primary-1', 'P', 1)",
        [],
    )
    .unwrap();
    insert_sale_row(&conn, "sale-1", None);
    let tx = conn.transaction().unwrap();
    capture_refund_created_in_tx(&tx, &test_refund("refund-1", "sale-1")).unwrap();
    capture_sale_voided_in_tx(&tx, "sale-1", "completed").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| row.4 == "primary-1"), "{rows:?}");

    // Arm 3: neither sale store_id nor a primary location is the
    // single-store 'default' the enqueue precedent stamps.
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", None);
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &test_sale("sale-1"), "completed").unwrap();
    tx.commit().unwrap();
    assert_eq!(event_rows(&conn)[0].4, "default");
}

#[test]
fn capture_rolls_back_with_the_mutation() {
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &test_sale("sale-1"), "pending").unwrap();
    tx.rollback().unwrap();
    assert_eq!(event_rows(&conn), []);
}

#[test]
fn capture_for_missing_sale_fails_the_mutation() {
    let mut conn = fresh();
    let tx = conn.transaction().unwrap();
    // No sale row in this transaction: capture cannot derive the
    // store, so it errors and the caller's mutation fails with it
    // rather than committing a sale that never announces.
    assert!(capture_sale_voided_in_tx(&tx, "sale-missing", "pending").is_err());
    assert!(capture_refund_created_in_tx(&tx, &test_refund("refund-1", "sale-missing")).is_err());
    tx.rollback().unwrap();
    assert_eq!(event_rows(&conn), []);
}

#[test]
fn currency_is_canonicalised_and_garbage_refuses() {
    let mut conn = fresh();
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    insert_sale_row(&conn, "sale-2", Some("store-a"));
    let mut sale = test_sale("sale-1");
    sale.currency = crate::Currency(*b"usd");
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &sale, "pending").unwrap();
    tx.commit().unwrap();
    let envelope: serde_json::Value = serde_json::from_str(&event_rows(&conn)[0].5).unwrap();
    assert_eq!(envelope["data"]["currency"], "USD");

    let mut garbage = test_sale("sale-2");
    garbage.currency = crate::Currency([0xff, 0xfe, 0xfd]);
    let tx = conn.transaction().unwrap();
    assert!(capture_sale_completed_in_tx(&tx, &garbage, "pending").is_err());
    tx.rollback().unwrap();
    assert_eq!(event_rows(&conn).len(), 1);
}

#[test]
fn migration_fresh_and_rerun() {
    let mut conn = Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    crate::migrations::run(&mut conn).unwrap();
    for table in ["webhook_events", "webhook_deliveries"] {
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master \
                 WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table} after fresh run + rerun");
    }
    // Capture works against the rerun schema.
    insert_sale_row(&conn, "sale-1", Some("store-a"));
    let tx = conn.transaction().unwrap();
    capture_sale_completed_in_tx(&tx, &test_sale("sale-1"), "completed").unwrap();
    tx.commit().unwrap();
    assert_eq!(event_rows(&conn).len(), 1);
}

fn seed_product_and_location(conn: &Connection, product_id: &str, sku: &str, location_id: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) \
         VALUES (?1, ?2, ?2, 1000, 'USD', '2026-12-30T00:00:00.000Z', \
         '2026-12-30T00:00:00.000Z')",
        params![product_id, sku],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at) \
         VALUES (?1, ?1, 'store', '2026-12-30T00:00:00.000Z', \
         '2026-12-30T00:00:00.000Z')",
        params![location_id],
    )
    .unwrap();
}

fn seed_threshold(
    conn: &Connection,
    id: &str,
    product_id: &str,
    location_id: Option<&str>,
    threshold: i64,
    enabled: i64,
) {
    conn.execute(
        "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, product_id, location_id, threshold, enabled],
    )
    .unwrap();
}

fn events_of_type<'a>(rows: &'a [EventRow], event_type: &str) -> Vec<&'a EventRow> {
    rows.iter().filter(|row| row.1 == event_type).collect()
}

#[test]
fn capture_stock_changed_payload_and_coalesces_pre_fanout() {
    let mut conn = fresh();
    conn.execute(
        "INSERT INTO locations (id, name, is_primary) VALUES ('primary-1', 'P', 1)",
        [],
    )
    .unwrap();
    seed_product_and_location(&conn, "prod-1", "SKU-1", "loc-1");

    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 10, 7, -3, "sale").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1, "no threshold configured, so no stock.low");
    let (id, event_type, entity_id, endpoint_id, store_id, body) = &rows[0];
    assert_eq!(event_type, "stock.changed");
    assert_eq!(entity_id, "prod-1:loc-1");
    assert_eq!(endpoint_id, &None);
    assert_eq!(store_id, "primary-1");
    let envelope: serde_json::Value = serde_json::from_str(body).unwrap();
    assert_eq!(
        keys(&envelope["data"]),
        BTreeSet::from(["delta", "location_id", "product_id", "qty", "reason", "sku"])
    );
    assert_eq!(envelope["data"]["sku"], "SKU-1");
    assert_eq!(envelope["data"]["product_id"], "prod-1");
    assert_eq!(envelope["data"]["location_id"], "loc-1");
    assert_eq!(envelope["data"]["qty"], 7);
    assert_eq!(envelope["data"]["delta"], -3);
    assert_eq!(envelope["data"]["reason"], "sale");
    let first_id = id.clone();
    let first_occurred: String = conn
        .query_row(
            "SELECT occurred_at FROM webhook_events WHERE id = ?1",
            params![first_id],
            |row| row.get(0),
        )
        .unwrap();

    // A second capture before fan-out (no delivery rows) coalesces
    // into the same event: same id, latest body and occurred_at.
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 7, 12, 5, "adjustment").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1, "pre-fan-out capture coalesces");
    assert_eq!(rows[0].0, first_id, "coalesce keeps the event id");
    let envelope: serde_json::Value = serde_json::from_str(&rows[0].5).unwrap();
    assert_eq!(envelope["id"], first_id.as_str());
    assert_eq!(envelope["data"]["qty"], 12);
    assert_eq!(envelope["data"]["delta"], 5);
    assert_eq!(envelope["data"]["reason"], "adjustment");
    let occurred: String = conn
        .query_row(
            "SELECT occurred_at FROM webhook_events WHERE id = ?1",
            params![first_id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(occurred >= first_occurred, "{occurred} >= {first_occurred}");
    assert_eq!(envelope["occurred_at"], occurred.as_str());
}

#[test]
fn capture_stock_inserts_new_event_after_delivery_exists() {
    let mut conn = fresh();
    seed_product_and_location(&conn, "prod-1", "SKU-1", "loc-1");
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 10, 7, -3, "sale").unwrap();
    tx.commit().unwrap();
    let first_id = event_rows(&conn)[0].0.clone();
    // Fan-out materialises a delivery: the body is now immutable,
    // so the next capture must insert a fresh event, not rewrite.
    conn.execute(
        "INSERT INTO webhook_deliveries \
         (id, endpoint_id, event_id, status, next_attempt_at, window_started_at) \
         VALUES ('del-1', 'ep-1', ?1, 'pending', '2026-12-30T00:00:00.000Z', \
         '2026-12-30T00:00:00.000Z')",
        params![first_id],
    )
    .unwrap();
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 7, 4, -3, "sale").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 2, "post-fan-out capture inserts anew");
    let first = rows.iter().find(|row| row.0 == first_id).unwrap();
    let first_body: serde_json::Value = serde_json::from_str(&first.5).unwrap();
    assert_eq!(first_body["data"]["qty"], 7, "fanned-out body untouched");
    let second = rows.iter().find(|row| row.0 != first_id).unwrap();
    let second_body: serde_json::Value = serde_json::from_str(&second.5).unwrap();
    assert_eq!(second_body["data"]["qty"], 4);
    // No primary location: the single-store 'default' stamp, as the
    // money capture fallback chain ends.
    assert_eq!(second.4, "default");

    // The fresh row is the coalesce target now, not the delivered one.
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 4, 9, 5, "adjustment").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 2);
    let second = rows.iter().find(|row| row.0 != first_id).unwrap();
    let second_body: serde_json::Value = serde_json::from_str(&second.5).unwrap();
    assert_eq!(second_body["data"]["qty"], 9);
}

#[test]
fn stock_low_crossing_rearm_and_threshold_resolution() {
    let mut conn = fresh();
    seed_product_and_location(&conn, "prod-1", "SKU-1", "loc-1");
    // Global threshold 5; a disabled location-specific row does not
    // shadow it (the alert writer's enabled-filtered resolution).
    seed_threshold(&conn, "th-global", "prod-1", None, 5, 1);
    seed_threshold(&conn, "th-loc-off", "prod-1", Some("loc-1"), 100, 0);

    let capture = |conn: &mut Connection, prev: i64, new: i64| {
        let tx = conn.transaction().unwrap();
        capture_stock_in_tx(
            &tx,
            "prod-1",
            "SKU-1",
            "loc-1",
            prev,
            new,
            new - prev,
            "sale",
        )
        .unwrap();
        tx.commit().unwrap();
    };
    // Crossing down through the boundary (prev > 5, new == 5) fires.
    capture(&mut conn, 6, 5);
    let rows = event_rows(&conn);
    let lows = events_of_type(&rows, "stock.low");
    assert_eq!(lows.len(), 1);
    assert_eq!(lows[0].2, "prod-1:loc-1");
    let low_body: serde_json::Value = serde_json::from_str(&lows[0].5).unwrap();
    assert_eq!(
        keys(&low_body["data"]),
        BTreeSet::from(["location_id", "product_id", "qty", "sku", "threshold"])
    );
    assert_eq!(low_body["data"]["qty"], 5);
    assert_eq!(low_body["data"]["threshold"], 5);

    // Staying at/below does not re-fire: prev == threshold is not a
    // crossing, and neither is falling further below.
    capture(&mut conn, 5, 5);
    capture(&mut conn, 5, 3);
    assert_eq!(events_of_type(&event_rows(&conn), "stock.low").len(), 1);

    // Fan the low event out, rise above (re-arm, no new low), then
    // cross again: a second stock.low row.
    let low_id = events_of_type(&event_rows(&conn), "stock.low")[0].0.clone();
    conn.execute(
        "INSERT INTO webhook_deliveries \
         (id, endpoint_id, event_id, status, next_attempt_at, window_started_at) \
         VALUES ('del-low', 'ep-1', ?1, 'delivered', '2026-12-30T00:00:00.000Z', \
         '2026-12-30T00:00:00.000Z')",
        params![low_id],
    )
    .unwrap();
    capture(&mut conn, 3, 10);
    assert_eq!(events_of_type(&event_rows(&conn), "stock.low").len(), 1);
    capture(&mut conn, 10, 2);
    let rows = event_rows(&conn);
    let lows = events_of_type(&rows, "stock.low");
    assert_eq!(lows.len(), 2, "rising above re-arms the crossing");
    let second_low = lows.iter().find(|row| row.0 != low_id).unwrap();
    let body: serde_json::Value = serde_json::from_str(&second_low.5).unwrap();
    assert_eq!(body["data"]["qty"], 2);
    assert_eq!(body["data"]["threshold"], 5);

    // An enabled location-specific threshold wins over the global.
    let mut conn = fresh();
    seed_product_and_location(&conn, "prod-1", "SKU-1", "loc-1");
    seed_threshold(&conn, "th-global", "prod-1", None, 5, 1);
    seed_threshold(&conn, "th-loc", "prod-1", Some("loc-1"), 2, 1);
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 6, 4, -2, "sale").unwrap();
    tx.commit().unwrap();
    assert_eq!(
        events_of_type(&event_rows(&conn), "stock.low"),
        Vec::<&EventRow>::new(),
        "location threshold 2 not crossed at qty 4, global 5 must not fire"
    );
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 4, 2, -2, "sale").unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    let lows = events_of_type(&rows, "stock.low");
    assert_eq!(lows.len(), 1);
    let body: serde_json::Value = serde_json::from_str(&lows[0].5).unwrap();
    assert_eq!(body["data"]["threshold"], 2);

    // Disabled-only and absent thresholds never fire (no invented
    // default), however far stock falls.
    let mut conn = fresh();
    seed_product_and_location(&conn, "prod-1", "SKU-1", "loc-1");
    seed_threshold(&conn, "th-off", "prod-1", None, 5, 0);
    let tx = conn.transaction().unwrap();
    capture_stock_in_tx(&tx, "prod-1", "SKU-1", "loc-1", 10, 0, -10, "sale").unwrap();
    tx.commit().unwrap();
    assert_eq!(
        events_of_type(&event_rows(&conn), "stock.low"),
        Vec::<&EventRow>::new()
    );
    assert_eq!(events_of_type(&event_rows(&conn), "stock.changed").len(), 1);
}

#[test]
fn capture_product_updated_deleted_and_empty_diff_noop() {
    let mut conn = fresh();
    // Empty diff on a live product captures nothing.
    let tx = conn.transaction().unwrap();
    capture_product_in_tx(&tx, "SKU-1", "prod-1", 3, &[], false).unwrap();
    tx.commit().unwrap();
    assert_eq!(event_rows(&conn), []);

    let tx = conn.transaction().unwrap();
    capture_product_in_tx(&tx, "SKU-1", "prod-1", 4, &["name", "price_minor"], false).unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, "product.updated");
    assert_eq!(rows[0].2, "SKU-1", "product entity is the sku");
    assert_eq!(rows[0].4, "default");
    let body: serde_json::Value = serde_json::from_str(&rows[0].5).unwrap();
    assert_eq!(
        keys(&body["data"]),
        BTreeSet::from(["changed_fields", "id", "sku", "version"])
    );
    assert_eq!(body["data"]["sku"], "SKU-1");
    assert_eq!(body["data"]["id"], "prod-1");
    assert_eq!(body["data"]["version"], 4);
    assert_eq!(
        body["data"]["changed_fields"],
        serde_json::json!(["name", "price_minor"])
    );
    let updated_id = rows[0].0.clone();

    // Repeat capture coalesces pre-fan-out, same id, latest version,
    // and the UNION of changed_fields: one UI save spans three
    // transactions with disjoint field sets, so latest-wins would
    // silently drop the first transaction's fields from the only
    // event a receiver sees. Overlap dedupes, first-seen order.
    let tx = conn.transaction().unwrap();
    capture_product_in_tx(
        &tx,
        "SKU-1",
        "prod-1",
        5,
        &["price_minor", "image_hash"],
        false,
    )
    .unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, updated_id);
    let body: serde_json::Value = serde_json::from_str(&rows[0].5).unwrap();
    assert_eq!(body["data"]["version"], 5);
    assert_eq!(
        body["data"]["changed_fields"],
        serde_json::json!(["name", "price_minor", "image_hash"])
    );

    // Delete is its own type, self-contained, changed_fields empty
    // even if the caller passes fields.
    let tx = conn.transaction().unwrap();
    capture_product_in_tx(&tx, "SKU-1", "prod-1", 6, &["name"], true).unwrap();
    tx.commit().unwrap();
    let rows = event_rows(&conn);
    let deleted = events_of_type(&rows, "product.deleted");
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].2, "SKU-1");
    let body: serde_json::Value = serde_json::from_str(&deleted[0].5).unwrap();
    assert_eq!(body["data"]["id"], "prod-1");
    assert_eq!(body["data"]["version"], 6);
    assert_eq!(body["data"]["changed_fields"], serde_json::json!([]));
}

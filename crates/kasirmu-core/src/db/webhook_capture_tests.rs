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

fn event_rows(conn: &Connection) -> Vec<(String, String, String, Option<String>, String, String)> {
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
    assert!(event_rows(&conn).is_empty());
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
    assert!(event_rows(&conn).is_empty());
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

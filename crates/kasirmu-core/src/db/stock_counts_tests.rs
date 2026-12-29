use super::*;
use crate::migrations;
use crate::stock_count::{CountType, StockCountLine, StockCountStatus};
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

fn seed_product(conn: &Connection, sku: &str, name: &str) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES (?1, ?2, ?3, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![uuid::Uuid::now_v7().to_string(), sku, name],
    ).unwrap();
}

fn seed_inventory(conn: &Connection, product_id: &str, qty: i64) {
    conn.execute(
        "INSERT OR IGNORE INTO inventory (product_id, qty, updated_at) VALUES (?1, ?2, '2025-01-01T00:00:00.000Z')",
        params![product_id, qty],
    ).unwrap();
}

fn seed_user(conn: &Connection, id: &str) {
    // The actual users schema (from 021_shifts.sql et al) uses
    // `username, pin_hash, display_name, role_id` rather than the
    // `name, pin, role` columns a casual reader might guess.
    // `complete_stock_count` writes `stock_adjustments.created_by`
    // with the caller's id, so the FK target row must exist.
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id,
                            created_at, updated_at)
         VALUES (?1, ?2, 'hash', ?3, 'role-owner',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, id, id],
    )
    .unwrap();
}

#[test]
fn create_and_get_stock_count() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: id.clone(),
        count_number: "CNT-TEST-001".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: "Test count".into(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let fetched = store.get_stock_count(&id).unwrap().expect("should exist");
    assert_eq!(fetched.count_number, "CNT-TEST-001");
    assert_eq!(fetched.status, StockCountStatus::Draft);
    assert_eq!(fetched.count_type, CountType::Full);
}

#[test]
fn list_stock_counts_ordered() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let c1 = StockCount {
        id: uuid::Uuid::now_v7().to_string(),
        count_number: "CNT-001".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: "2025-01-02T00:00:00.000Z".into(),
        completed_at: None,
        updated_at: now.clone(),
    };
    let c2 = StockCount {
        id: uuid::Uuid::now_v7().to_string(),
        count_number: "CNT-002".into(),
        status: StockCountStatus::Completed,
        count_type: CountType::Cyclic,
        notes: String::default(),
        counted_by: None,
        created_at: "2025-01-01T00:00:00.000Z".into(),
        completed_at: Some(now.clone()),
        updated_at: now.clone(),
    };

    store.create_stock_count(&c1).unwrap();
    store.create_stock_count(&c2).unwrap();

    let list = store.list_stock_counts().unwrap();
    assert_eq!(list.len(), 2);
    // Newest first.
    assert_eq!(list[0].count_number, "CNT-001");
}

#[test]
fn add_and_get_count_lines() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-LINES".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "TEST-SKU".into(),
        product_name: "Test Product".into(),
        expected_qty: 10,
        counted_qty: None,
        difference: 0,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    let lines = store.get_count_lines(&count_id).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].sku, "TEST-SKU");
    assert_eq!(lines[0].expected_qty, 10);
}

#[test]
fn update_count_line() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-UPDATE".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Spot,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "UPDATE-SKU".into(),
        product_name: "Update Product".into(),
        expected_qty: 10,
        counted_qty: None,
        difference: 0,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    let updated = StockCountLine {
        id: line.id.clone(),
        count_id: count_id.clone(),
        sku: "UPDATE-SKU".into(),
        product_name: "Update Product".into(),
        expected_qty: 10,
        counted_qty: Some(8),
        difference: -2,
        notes: "Found 2 missing".into(),
    };
    store.update_count_line(&updated).unwrap();

    let lines = store.get_count_lines(&count_id).unwrap();
    assert_eq!(lines[0].counted_qty, Some(8));
    assert_eq!(lines[0].difference, -2);
}

#[test]
fn complete_stock_count_creates_adjustments() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Seed user (FK target on stock_adjustments.created_by), product,
    // and inventory rows before the test exercises the workflow.
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-A", "Product A");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-A'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid, 10);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-COMPLETE".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Cyclic,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "SKU-A".into(),
        product_name: "Product A".into(),
        expected_qty: 10,
        counted_qty: Some(8),
        difference: -2,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    // Update count status to in_progress.
    let mut update = count.clone();
    update.status = StockCountStatus::InProgress;
    store.update_stock_count(&update).unwrap();

    let adjustments = store
        .complete_stock_count(&count_id, Some("user-1"))
        .unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(adjustments[0].sku, "SKU-A");
    assert_eq!(adjustments[0].previous_qty, 10);
    assert_eq!(adjustments[0].adjusted_qty, 8);

    // Verify inventory was updated.
    let new_qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id=?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(new_qty, 8);

    // Count should be completed.
    let updated_count = store.get_stock_count(&count_id).unwrap().unwrap();
    assert_eq!(updated_count.status, StockCountStatus::Completed);
}

/// A count line whose snapshot matched its count can still disagree with the
/// stock that moved while the count was open. Completion must reconcile to the
/// LIVE baseline the adjust path already uses, not skip on `expected_qty`: the
/// early skip completed the count with stock that never equalled its counted
/// quantity, and reported "0 adjustments applied".
#[test]
fn complete_stock_count_reconciles_a_line_that_matches_its_snapshot() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-DRIFT", "Product Drift");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-DRIFT'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid, 10);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-DRIFT".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Cyclic,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();
    store
        .add_count_line(&StockCountLine {
            id: uuid::Uuid::now_v7().to_string(),
            count_id: count_id.clone(),
            sku: "SKU-DRIFT".into(),
            product_name: "Product Drift".into(),
            expected_qty: 10,
            counted_qty: Some(10),
            difference: 0,
            notes: String::default(),
        })
        .unwrap();

    // The shelf count was 10 when the line was recorded; two units left the
    // shelf before the operator pressed Complete.
    conn.execute(
        "UPDATE inventory SET qty = 8 WHERE product_id = ?1",
        params![pid],
    )
    .unwrap();

    let adjustments = store
        .complete_stock_count(&count_id, Some("user-1"))
        .unwrap();
    assert_eq!(
        adjustments.len(),
        1,
        "stock drifted away from the snapshot, so the line is a real difference"
    );
    assert_eq!(adjustments[0].previous_qty, 8);
    assert_eq!(adjustments[0].adjusted_qty, 10);

    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id=?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        qty, 10,
        "completion must leave stock equal to the counted quantity"
    );
}

#[test]
fn complete_stock_count_leaves_an_uncounted_line_alone() {
    // STOCK-COUNT-UNCOUNTED-LINE-01. An uncounted line carries NO information, but
    // completion used `counted_qty.unwrap_or(expected_qty)` and then diffed that
    // snapshot against the LIVE baseline: pressing Complete on a half-counted sheet
    // wrote one adjustment per untouched line, forcing stock back to whatever number
    // was typed when the line was added — undoing every sale that happened while the
    // count was open, while the screen showed "—" for exactly those lines.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-UNCOUNTED", "Product Uncounted");
    let pid: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku='SKU-UNCOUNTED'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    seed_inventory(&conn, &pid, 10);

    store
        .create_stock_count(&StockCount {
            id: count_id.clone(),
            count_number: "CNT-UNCOUNTED".into(),
            status: StockCountStatus::InProgress,
            count_type: CountType::Full,
            notes: String::default(),
            counted_by: None,
            created_at: now.clone(),
            completed_at: None,
            updated_at: now.clone(),
        })
        .unwrap();
    store
        .add_count_line(&StockCountLine {
            id: uuid::Uuid::now_v7().to_string(),
            count_id: count_id.clone(),
            sku: "SKU-UNCOUNTED".into(),
            product_name: "Product Uncounted".into(),
            expected_qty: 10,
            counted_qty: None,
            difference: 0,
            notes: String::default(),
        })
        .unwrap();

    // Three units were sold after the line's snapshot was taken.
    conn.execute(
        "UPDATE inventory SET qty = 7 WHERE product_id = ?1",
        params![pid],
    )
    .unwrap();

    let adjustments = store
        .complete_stock_count(&count_id, Some("user-1"))
        .unwrap();
    assert!(
        adjustments.is_empty(),
        "an uncounted line must not produce an adjustment, got {adjustments:?}"
    );
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id=?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        qty, 7,
        "completion must not move stock for an uncounted line"
    );
}

#[test]
fn next_count_number_generates_sequential() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let n1 = store.next_count_number().unwrap();
    assert!(n1.starts_with("CNT-"));

    // Create a count with that number.
    let count = StockCount {
        id: uuid::Uuid::now_v7().to_string(),
        count_number: n1.clone(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let n2 = store.next_count_number().unwrap();
    assert_ne!(n1, n2);
    assert!(n2 > n1);
}

#[test]
fn remove_count_line() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-REMOVE".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "RM-SKU".into(),
        product_name: "Remove Me".into(),
        expected_qty: 5,
        counted_qty: None,
        difference: 0,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();
    assert_eq!(store.get_count_lines(&count_id).unwrap().len(), 1);

    store.remove_count_line(&line.id).unwrap();
    assert!(store.get_count_lines(&count_id).unwrap().is_empty());
}

#[test]
fn complete_already_completed_count_rejected() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-COMPLETED".into(),
        status: StockCountStatus::Completed,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: Some(now.clone()),
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let err = store.complete_stock_count(&count_id, None).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn get_count_line_by_id_not_found_returns_none() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let result = store.get_count_line_by_id("nonexistent").unwrap();
    assert!(result.is_none());
}

#[test]
fn get_stock_count_not_found_returns_none() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let result = store.get_stock_count("no-such-count").unwrap();
    assert!(result.is_none());
}

// ── Additional edge-case tests (10 new) ────────────────────────

#[test]
fn complete_draft_count_allowed() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-A", "Product A");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-A'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid, 10);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-DRAFT-COMPLETE".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "SKU-A".into(),
        product_name: "Product A".into(),
        expected_qty: 10,
        counted_qty: Some(12),
        difference: 2,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    let adjustments = store
        .complete_stock_count(&count_id, Some("user-1"))
        .unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(adjustments[0].adjusted_qty, 12);

    let updated = store.get_stock_count(&count_id).unwrap().unwrap();
    assert_eq!(updated.status, StockCountStatus::Completed);
}

#[test]
fn complete_stock_count_skip_zero_difference() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-A", "Product A");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-A'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid, 10);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-NOCHANGE".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    // counted = expected (10 = 10) → should skip adjustment
    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "SKU-A".into(),
        product_name: "Product A".into(),
        expected_qty: 10,
        counted_qty: Some(10),
        difference: 0,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    let adjustments = store.complete_stock_count(&count_id, None).unwrap();
    assert!(adjustments.is_empty());
}

#[test]
fn complete_stock_count_multiple_lines() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-A", "Product A");
    seed_product(&conn, "SKU-B", "Product B");
    let pid_a: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-A'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let pid_b: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-B'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid_a, 10);
    seed_inventory(&conn, &pid_b, 20);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-MULTI".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    store
        .add_count_line(&StockCountLine {
            id: uuid::Uuid::now_v7().to_string(),
            count_id: count_id.clone(),
            sku: "SKU-A".into(),
            product_name: "Product A".into(),
            expected_qty: 10,
            counted_qty: Some(12),
            difference: 2,
            notes: String::default(),
        })
        .unwrap();
    store
        .add_count_line(&StockCountLine {
            id: uuid::Uuid::now_v7().to_string(),
            count_id: count_id.clone(),
            sku: "SKU-B".into(),
            product_name: "Product B".into(),
            expected_qty: 20,
            counted_qty: Some(18),
            difference: -2,
            notes: String::default(),
        })
        .unwrap();

    let adjustments = store
        .complete_stock_count(&count_id, Some("user-1"))
        .unwrap();
    assert_eq!(adjustments.len(), 2);
    assert_eq!(adjustments[0].sku, "SKU-A");
    assert_eq!(adjustments[0].adjusted_qty, 12);
    assert_eq!(adjustments[1].sku, "SKU-B");
    assert_eq!(adjustments[1].adjusted_qty, 18);
}

#[test]
fn complete_stock_count_no_lines() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-EMPTY".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    // Completing a count with no lines (or all zero-diff) should
    // still mark it as completed.
    let adjustments = store.complete_stock_count(&count_id, None).unwrap();
    assert!(adjustments.is_empty());

    let updated = store.get_stock_count(&count_id).unwrap().unwrap();
    assert_eq!(updated.status, StockCountStatus::Completed);
}

#[test]
fn complete_nonexistent_count_returns_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let err = store
        .complete_stock_count("no-such-count", None)
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "stock_count"));
}

#[test]
fn update_stock_count_modifies_fields() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-2");

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-UPDATE-FIELDS".into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: "Original".into(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let updated = StockCount {
        id: count_id.clone(),
        count_number: "CNT-UPDATE-FIELDS".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Spot,
        notes: "Modified".into(),
        counted_by: Some("user-2".into()),
        created_at: now.clone(),
        completed_at: Some("2025-06-01T00:00:00.000Z".into()),
        updated_at: "2025-06-01T00:00:00.001Z".into(),
    };
    store.update_stock_count(&updated).unwrap();

    let fetched = store.get_stock_count(&count_id).unwrap().unwrap();
    assert_eq!(fetched.status, StockCountStatus::InProgress);
    assert_eq!(fetched.count_type, CountType::Spot);
    assert_eq!(fetched.notes, "Modified");
    assert_eq!(fetched.counted_by, Some("user-2".to_owned()));
    assert!(fetched.completed_at.is_some());
}

#[test]
fn remove_nonexistent_line_is_noop() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.remove_count_line("no-such-line").unwrap();
}

#[test]
fn get_count_lines_empty() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let lines = store.get_count_lines("no-such-count").unwrap();
    assert!(lines.is_empty());
}

#[test]
fn list_stock_adjustments_ordered() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-A", "Product A");
    seed_product(&conn, "SKU-B", "Product B");
    let pid_a: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-A'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let pid_b: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-B'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid_a, 10);
    seed_inventory(&conn, &pid_b, 10);

    // Two counts on different products to produce 2 adjustments
    let pairs = [("SKU-A", 10, 12), ("SKU-B", 10, 8)];
    for (i, (sku, _expected, counted)) in pairs.iter().enumerate() {
        let cid = uuid::Uuid::now_v7().to_string();
        let count = StockCount {
            id: cid.clone(),
            count_number: format!("CNT-ADJ-{i}"),
            status: StockCountStatus::InProgress,
            count_type: CountType::Full,
            notes: String::default(),
            counted_by: None,
            created_at: now.clone(),
            completed_at: None,
            updated_at: now.clone(),
        };
        store.create_stock_count(&count).unwrap();
        store
            .add_count_line(&StockCountLine {
                id: uuid::Uuid::now_v7().to_string(),
                count_id: cid.clone(),
                sku: sku.to_string(),
                product_name: format!("Product {sku}"),
                expected_qty: 10,
                counted_qty: Some(*counted),
                difference: *counted - 10,
                notes: String::default(),
            })
            .unwrap();
        store.complete_stock_count(&cid, None).unwrap();
    }

    let adjustments = store.list_stock_adjustments().unwrap();
    assert_eq!(adjustments.len(), 2);
    // Newest first
    assert!(adjustments[0].created_at >= adjustments[1].created_at);
}

#[test]
fn list_stock_adjustments_empty() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let adjustments = store.list_stock_adjustments().unwrap();
    assert!(adjustments.is_empty());
}

// ── C18 P1.10: the write surface joins the caller's transaction ──

fn rollback_count(id: &str, number: &str) -> StockCount {
    StockCount {
        id: id.into(),
        count_number: number.into(),
        status: StockCountStatus::Draft,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: "2025-01-01T00:00:00.000Z".into(),
        completed_at: None,
        updated_at: "2025-01-01T00:00:00.000Z".into(),
    }
}

/// `create_stock_count` joins an open transaction: a rollback leaves no row.
#[test]
fn create_stock_count_joins_a_caller_transaction() {
    let conn = fresh_conn();
    let count = rollback_count("sc-rb", "CNT-RB-001");

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn).create_stock_count(&count).unwrap();
    tx.rollback().unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_counts WHERE id = 'sc-rb'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0, "a rolled-back caller must leave no stock count");
}

/// The line INSERT joins too, so a line cannot outlive its caller's rollback.
#[test]
fn add_count_line_joins_a_caller_transaction() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&rollback_count("sc-rb2", "CNT-RB-002"))
        .unwrap();

    let line = StockCountLine {
        id: "scl-rb".into(),
        count_id: "sc-rb2".into(),
        sku: "SKU-1".into(),
        product_name: "Widget".into(),
        expected_qty: 10,
        counted_qty: Some(8),
        difference: -2,
        notes: String::default(),
    };

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn).add_count_line(&line).unwrap();
    tx.rollback().unwrap();

    let n: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_count_lines WHERE id = 'scl-rb'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 0, "a rolled-back caller must leave no count line");
}

/// P1.10 — `create_stock_count_with_next_number` must JOIN a caller's open
/// transaction. Pre-fix it ran `BEGIN IMMEDIATE` unconditionally, which SQLite
/// rejects outright ("cannot start a transaction within a transaction"), so this
/// is the site where the defect is an ERROR rather than a lost rollback — and
/// therefore the one that falsifies cleanly.
#[test]
fn create_stock_count_with_next_number_joins_a_caller_transaction() {
    let conn = fresh_conn();

    let mut count = rollback_count("sc-alloc", "placeholder");
    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn)
        .create_stock_count_with_next_number(&mut count)
        .expect("a caller-owned transaction must be joined, not nested");

    // Visible inside the caller's transaction...
    let inside: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM stock_counts WHERE id = 'sc-alloc'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inside, 1);
    tx.rollback().unwrap();

    // ...and gone when the caller rolls back, because the caller owned the commit.
    let after: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_counts WHERE id = 'sc-alloc'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        after, 0,
        "a rolled-back caller must leave no allocated count"
    );
}

/// The autocommit arm still allocates and commits on its own.
#[test]
fn create_stock_count_with_next_number_still_commits_in_autocommit() {
    let conn = fresh_conn();
    let mut count = rollback_count("sc-alloc2", "placeholder");
    Store::new(&conn)
        .create_stock_count_with_next_number(&mut count)
        .unwrap();
    assert!(
        count.count_number.starts_with("CNT-"),
        "the number must be assigned from the sequence, got {:?}",
        count.count_number
    );
    assert!(conn.is_autocommit(), "the owned transaction must be closed");
}

#[test]
fn next_count_number_propagates_db_error() {
    let conn = fresh_conn();
    let s = Store::new(&conn);

    // Rename the stock_counts table to force a DB error during query_row
    conn.execute_batch("ALTER TABLE stock_counts RENAME TO stock_counts_hidden;")
        .unwrap();

    let err = s
        .next_count_number()
        .expect_err("database error in next_count_number must propagate, not fallback to 0");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

/// THE RESIDUAL, pinned so it is a test rather than folklore.
///
/// `update_count_line` takes the whole row and SETs `counted_qty` absolutely.
/// There is no version, no `WHERE counted_qty = <observed>` and no delta form,
/// so a caller that read-modify-writes (`counted + 1`, which is exactly what
/// `WarehouseCountFlow.resolveScan` does per barcode scan) loses an update when
/// two writes overlap: both read 5, both write 6, and the count is 6 rather
/// than 7. This is the SERVER half of the race the warehouse count screen's
/// own guard closes on its side; that guard serialises the
/// client's own scans but cannot help two terminals counting the same sheet.
///
/// Asserted here so the behaviour is explicit: the store does NOT merge, and
/// the last write wins outright. The fix is a compare-and-set
/// (`WHERE ... AND counted_qty IS ?2`) or an `increment_count_line`, both of
/// which need either a caller-supplied observed value or a new core entry
/// point -- feature work, not a repair, and not done here.
///
/// When that fix lands this test is what should change, not just pass: the two
/// writes below would have to produce 7.
#[test]
fn two_overlapping_count_writes_lose_one_count() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let count_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let count = StockCount {
        id: count_id.clone(),
        count_number: "CNT-RACE".into(),
        status: StockCountStatus::InProgress,
        count_type: CountType::Spot,
        notes: String::default(),
        counted_by: None,
        created_at: now.clone(),
        completed_at: None,
        updated_at: now.clone(),
    };
    store.create_stock_count(&count).unwrap();

    let line = StockCountLine {
        id: uuid::Uuid::now_v7().to_string(),
        count_id: count_id.clone(),
        sku: "RACE-SKU".into(),
        product_name: "Race Product".into(),
        expected_qty: 100,
        counted_qty: Some(5),
        difference: -95,
        notes: String::default(),
    };
    store.add_count_line(&line).unwrap();

    // Both terminals observed 5 before either wrote. `difference` is validated
    // against `counted_qty - expected_qty` by the store (:6 - 100 = -94), so it
    // moves with the count rather than being copied from the seed row.
    let terminal_a = StockCountLine {
        counted_qty: Some(6),
        difference: -94,
        ..line.clone()
    };
    let terminal_b = StockCountLine {
        counted_qty: Some(6),
        difference: -94,
        ..line.clone()
    };
    store.update_count_line(&terminal_a).unwrap();
    store.update_count_line(&terminal_b).unwrap();

    let stored = store.get_count_lines(&count_id).unwrap();
    assert_eq!(
        stored[0].counted_qty,
        Some(6),
        "LAST WRITE WINS OUTRIGHT: two scans of one count produce 6, not 7"
    );
}

// ── Wave-2: count lifecycle refusals, variance validation, atomicity ──

fn wave2_count(id: &str, status: StockCountStatus) -> StockCount {
    StockCount {
        id: id.into(),
        count_number: format!("CNT-{id}"),
        status,
        count_type: CountType::Full,
        notes: String::default(),
        counted_by: None,
        created_at: "2025-01-01T00:00:00.000Z".into(),
        completed_at: None,
        updated_at: "2025-01-01T00:00:00.000Z".into(),
    }
}

fn wave2_line(
    id: &str,
    count_id: &str,
    sku: &str,
    expected: i64,
    counted: Option<i64>,
    diff: i64,
) -> StockCountLine {
    StockCountLine {
        id: id.into(),
        count_id: count_id.into(),
        sku: sku.into(),
        product_name: sku.into(),
        expected_qty: expected,
        counted_qty: counted,
        difference: diff,
        notes: String::default(),
    }
}

fn wave2_field(err: CoreError) -> &'static str {
    match err {
        CoreError::Validation { field, .. } => field,
        other => panic!("expected Validation, got {other:?}"),
    }
}

/// Variance arithmetic is validated by field name at the door: a negative
/// expected/counted quantity, a difference on an uncounted line, and a
/// difference that disagrees with counted-expected are all refused, and
/// none of them is stored. The update door applies the same rule and
/// leaves the stored line untouched.
#[test]
fn count_line_quantities_are_refused_by_name_and_not_stored() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-qty", StockCountStatus::Draft))
        .unwrap();

    let cases = [
        (
            wave2_line("l1", "c-qty", "SKU", -1, None, 0),
            "expected_qty",
        ),
        (
            wave2_line("l2", "c-qty", "SKU", 0, Some(-1), -1),
            "counted_qty",
        ),
        (wave2_line("l3", "c-qty", "SKU", 10, None, 3), "difference"),
        (
            wave2_line("l4", "c-qty", "SKU", 10, Some(8), 0),
            "difference",
        ),
    ];
    for (line, field) in cases {
        assert_eq!(wave2_field(s.add_count_line(&line).unwrap_err()), field);
    }
    assert_eq!(s.get_count_lines("c-qty").unwrap(), Vec::new());

    s.add_count_line(&wave2_line("l-ok", "c-qty", "SKU", 10, Some(8), -2))
        .unwrap();
    let bad = wave2_line("l-ok", "c-qty", "SKU", 10, Some(9), -2);
    assert_eq!(
        wave2_field(s.update_count_line(&bad).unwrap_err()),
        "difference"
    );
    let stored = s.get_count_line_by_id("l-ok").unwrap().unwrap();
    assert_eq!(
        stored.counted_qty,
        Some(8),
        "a refused update must not move the line"
    );
}

/// A closed count is immutable through every line door, and the doors
/// distinguish a missing count/line (NotFound) from a closed one.
#[test]
fn lines_cannot_change_on_a_closed_count() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-closed", StockCountStatus::Draft))
        .unwrap();
    s.add_count_line(&wave2_line("l-closed", "c-closed", "SKU", 10, Some(8), -2))
        .unwrap();
    let mut closed = wave2_count("c-closed", StockCountStatus::Completed);
    closed.completed_at = Some("2025-01-02T00:00:00.000Z".into());
    s.update_stock_count(&closed).unwrap();

    assert_eq!(
        wave2_field(
            s.add_count_line(&wave2_line("l-new", "c-closed", "SKU", 1, None, 0))
                .unwrap_err()
        ),
        "status"
    );
    assert_eq!(
        wave2_field(
            s.update_count_line(&wave2_line("l-closed", "c-closed", "SKU", 10, Some(9), -1))
                .unwrap_err()
        ),
        "status"
    );
    assert_eq!(
        wave2_field(s.remove_count_line("l-closed").unwrap_err()),
        "status"
    );
    assert_eq!(
        s.get_count_lines("c-closed").unwrap().len(),
        1,
        "the closed sheet is intact"
    );

    // Updating the closed count itself is refused too.
    assert_eq!(
        wave2_field(s.update_stock_count(&closed).unwrap_err()),
        "status"
    );

    match s
        .add_count_line(&wave2_line("l-x", "no-count", "SKU", 1, None, 0))
        .unwrap_err()
    {
        CoreError::NotFound { entity, .. } => assert_eq!(entity, "stock_count"),
        other => panic!("expected NotFound stock_count, got {other:?}"),
    }
    match s
        .update_count_line(&wave2_line("no-line", "c-closed", "SKU", 1, None, 0))
        .unwrap_err()
    {
        CoreError::NotFound { entity, .. } => assert_eq!(entity, "stock_count_line"),
        other => panic!("expected NotFound stock_count_line, got {other:?}"),
    }
    match s
        .update_stock_count(&wave2_count("no-count", StockCountStatus::Draft))
        .unwrap_err()
    {
        CoreError::NotFound { entity, .. } => assert_eq!(entity, "stock_count"),
        other => panic!("expected NotFound stock_count, got {other:?}"),
    }
}

/// Completion refusals roll the claim back: a cancelled count stays
/// cancelled, and a line naming an unknown product leaves the count
/// editable with no adjustment written.
#[test]
fn complete_refusals_roll_back_the_claim() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-cancelled", StockCountStatus::Cancelled))
        .unwrap();
    assert_eq!(
        wave2_field(s.complete_stock_count("c-cancelled", None).unwrap_err()),
        "status"
    );
    assert_eq!(
        s.get_stock_count("c-cancelled").unwrap().unwrap().status,
        StockCountStatus::Cancelled
    );

    s.create_stock_count(&wave2_count("c-unknown", StockCountStatus::InProgress))
        .unwrap();
    s.add_count_line(&wave2_line(
        "l-unknown",
        "c-unknown",
        "NO-SUCH-SKU",
        0,
        Some(5),
        5,
    ))
    .unwrap();
    match s.complete_stock_count("c-unknown", None).unwrap_err() {
        CoreError::NotFound { entity, id } => {
            assert_eq!(entity, "product");
            assert_eq!(id, "NO-SUCH-SKU");
        }
        other => panic!("expected NotFound product, got {other:?}"),
    }
    assert_eq!(
        s.get_stock_count("c-unknown").unwrap().unwrap().status,
        StockCountStatus::InProgress,
        "the completion claim must roll back with the refusal"
    );
    assert_eq!(s.list_stock_adjustments().unwrap(), Vec::new());
}

/// A corrupt stored line (difference disagreeing with its quantities,
/// written behind the validated doors) and a negative live baseline are
/// both refused at completion rather than reconciled into stock.
#[test]
fn complete_refuses_a_corrupt_line_and_a_negative_baseline() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    seed_product(&conn, "SKU-CORRUPT", "Corrupt");
    s.create_stock_count(&wave2_count("c-corrupt", StockCountStatus::Draft))
        .unwrap();
    conn.execute(
        "INSERT INTO stock_count_lines (id, count_id, sku, product_name, expected_qty, counted_qty, difference, notes)
         VALUES ('l-corrupt', 'c-corrupt', 'SKU-CORRUPT', 'Corrupt', 10, 8, 0, '')",
        [],
    )
    .unwrap();
    assert_eq!(
        wave2_field(s.complete_stock_count("c-corrupt", None).unwrap_err()),
        "difference"
    );
    assert_eq!(
        s.get_stock_count("c-corrupt").unwrap().unwrap().status,
        StockCountStatus::Draft
    );

    seed_product(&conn, "SKU-NEG", "Negative");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-NEG'", [], |r| {
            r.get(0)
        })
        .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, -4)",
        params![pid, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    s.create_stock_count(&wave2_count("c-neg", StockCountStatus::Draft))
        .unwrap();
    s.add_count_line(&wave2_line("l-neg", "c-neg", "SKU-NEG", 0, Some(0), 0))
        .unwrap();
    assert_eq!(
        wave2_field(s.complete_stock_count("c-neg", None).unwrap_err()),
        "previous_qty"
    );
    assert_eq!(
        s.get_stock_count("c-neg").unwrap().unwrap().status,
        StockCountStatus::Draft
    );
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, -4, "a refused completion must not move stock");
}

/// A surplus on a product with no stock holder anywhere lands at the
/// canonical default location, with the adjustment recording 0 -> counted.
#[test]
fn complete_surplus_with_no_holder_credits_the_default_location() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    seed_product(&conn, "SKU-SURPLUS", "Surplus");
    let pid: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku = 'SKU-SURPLUS'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    s.create_stock_count(&wave2_count("c-surplus", StockCountStatus::InProgress))
        .unwrap();
    s.add_count_line(&wave2_line(
        "l-surplus",
        "c-surplus",
        "SKU-SURPLUS",
        0,
        Some(6),
        6,
    ))
    .unwrap();

    let adjustments = s.complete_stock_count("c-surplus", None).unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(
        (adjustments[0].previous_qty, adjustments[0].adjusted_qty),
        (0, 6)
    );
    let at_default: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            params![pid, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(at_default, 6);
    let aggregate: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = ?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        aggregate, 6,
        "the legacy aggregate follows the per-location sum"
    );
}

/// A shrink larger than the largest holder waterfalls across locations,
/// largest first, never driving one negative, and the total lands
/// exactly on the counted quantity.
#[test]
fn complete_shrink_waterfalls_across_locations() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    seed_product(&conn, "SKU-SPLIT", "Split");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku = 'SKU-SPLIT'", [], |r| {
            r.get(0)
        })
        .unwrap();
    for (loc, qty) in [("loc-big", 7), ("loc-small", 5)] {
        conn.execute(
            "INSERT INTO inventory_locations (id, name, type, description) VALUES (?1, ?1, 'store', '')",
            params![loc],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, ?3)",
            params![pid, loc, qty],
        )
        .unwrap();
    }
    s.create_stock_count(&wave2_count("c-split", StockCountStatus::InProgress))
        .unwrap();
    s.add_count_line(&wave2_line(
        "l-split",
        "c-split",
        "SKU-SPLIT",
        12,
        Some(4),
        -8,
    ))
    .unwrap();

    let adjustments = s.complete_stock_count("c-split", None).unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(
        (adjustments[0].previous_qty, adjustments[0].adjusted_qty),
        (12, 4)
    );
    let qty_at = |loc: &str| -> i64 {
        conn.query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            params![pid, loc],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(qty_at("loc-big"), 0, "the largest holder is drained first");
    assert_eq!(
        qty_at("loc-small"),
        4,
        "the remainder comes off the next holder"
    );
}

/// If the adjustment write fails after stock was adjusted, the whole
/// completion — claim, stock movement, adjustment — rolls back together.
#[test]
fn complete_rolls_back_everything_when_the_adjustment_write_fails() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    seed_product(&conn, "SKU-ATOMIC", "Atomic");
    let pid: String = conn
        .query_row(
            "SELECT id FROM products WHERE sku = 'SKU-ATOMIC'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    seed_inventory(&conn, &pid, 10);
    s.create_stock_count(&wave2_count("c-atomic", StockCountStatus::InProgress))
        .unwrap();
    s.add_count_line(&wave2_line(
        "l-atomic",
        "c-atomic",
        "SKU-ATOMIC",
        10,
        Some(8),
        -2,
    ))
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_adjustment BEFORE INSERT ON stock_adjustments
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();

    let err = s.complete_stock_count("c-atomic", None).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(
        s.get_stock_count("c-atomic").unwrap().unwrap().status,
        StockCountStatus::InProgress
    );
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = ?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "stock must not move when completion rolls back");
    assert_eq!(s.list_stock_adjustments().unwrap(), Vec::new());
    assert!(
        conn.is_autocommit(),
        "no dangling transaction may be left behind"
    );
}

/// A completion claim that updates no row (a concurrent winner, modelled
/// by an IGNORE trigger) is a named refusal, not a silent success.
#[test]
fn complete_with_a_lost_claim_is_refused() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-claim", StockCountStatus::Draft))
        .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_claim BEFORE UPDATE OF status ON stock_counts
         WHEN NEW.status = 'completed' BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    assert_eq!(
        wave2_field(s.complete_stock_count("c-claim", None).unwrap_err()),
        "status"
    );
    assert_eq!(
        s.get_stock_count("c-claim").unwrap().unwrap().status,
        StockCountStatus::Draft
    );
}

/// Number allocation refuses cleanly when the insert is ignored or the
/// id already exists: no row, no dangling transaction, and the caller's
/// placeholder number is not overwritten with an uncommitted one.
#[test]
fn count_number_allocation_failures_leave_no_trace() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    conn.execute_batch(
        "CREATE TRIGGER wave2_ignore_count BEFORE INSERT ON stock_counts
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();
    let mut count = wave2_count("c-ignored", StockCountStatus::Draft);
    count.count_number = "placeholder".into();
    let err = s
        .create_stock_count_with_next_number(&mut count)
        .unwrap_err();
    assert!(matches!(err, CoreError::Internal(_)), "got {err:?}");
    assert_eq!(count.count_number, "placeholder");
    assert!(conn.is_autocommit());
    conn.execute_batch("DROP TRIGGER wave2_ignore_count;")
        .unwrap();

    s.create_stock_count(&wave2_count("c-dup", StockCountStatus::Draft))
        .unwrap();
    let dup = wave2_count("c-dup", StockCountStatus::Draft);
    assert!(matches!(
        s.create_stock_count(&dup).unwrap_err(),
        CoreError::Db(_)
    ));
    let mut dup_alloc = wave2_count("c-dup", StockCountStatus::Draft);
    dup_alloc.count_number = "placeholder".into();
    assert!(matches!(
        s.create_stock_count_with_next_number(&mut dup_alloc)
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert_eq!(dup_alloc.count_number, "placeholder");
    assert!(
        conn.is_autocommit(),
        "the failed allocation must roll its transaction back"
    );
    assert_eq!(
        s.list_stock_counts().unwrap().len(),
        1,
        "the original row is the only row"
    );
}

/// Read/write failures surface as Db — never as None, an empty list, or
/// NotFound — whether the stored status is unreadable or a table is gone.
#[test]
fn count_read_failures_are_db_not_absence() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-blob", StockCountStatus::Draft))
        .unwrap();
    s.add_count_line(&wave2_line("l-blob", "c-blob", "SKU", 1, None, 0))
        .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE stock_counts SET status = x'00ff' WHERE id = 'c-blob'",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    assert!(matches!(
        s.get_stock_count("c-blob").unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.list_stock_counts().unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.update_stock_count(&wave2_count("c-blob", StockCountStatus::Draft))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.add_count_line(&wave2_line("l-2", "c-blob", "SKU", 1, None, 0))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.update_count_line(&wave2_line("l-blob", "c-blob", "SKU", 1, Some(1), 0))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.remove_count_line("l-blob").unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.complete_stock_count("c-blob", None).unwrap_err(),
        CoreError::Db(_)
    ));

    conn.execute_batch("DROP TABLE stock_count_lines; DROP TABLE stock_adjustments;")
        .unwrap();
    assert!(matches!(
        s.get_count_line_by_id("l-blob").unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.get_count_lines("c-blob").unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.list_stock_adjustments().unwrap_err(),
        CoreError::Db(_)
    ));
}

/// A failing line/count write leaves the prior state exactly as it was.
#[test]
fn count_write_failures_leave_prior_state() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-write", StockCountStatus::Draft))
        .unwrap();

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_line_insert BEFORE INSERT ON stock_count_lines
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        s.add_count_line(&wave2_line("l-write", "c-write", "SKU", 10, Some(8), -2))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert_eq!(s.get_count_lines("c-write").unwrap(), Vec::new());
    conn.execute_batch("DROP TRIGGER wave2_fail_line_insert;")
        .unwrap();
    s.add_count_line(&wave2_line("l-write", "c-write", "SKU", 10, Some(8), -2))
        .unwrap();

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_line_update BEFORE UPDATE ON stock_count_lines
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;
         CREATE TRIGGER wave2_fail_line_delete BEFORE DELETE ON stock_count_lines
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;
         CREATE TRIGGER wave2_fail_count_update BEFORE UPDATE ON stock_counts
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        s.update_count_line(&wave2_line("l-write", "c-write", "SKU", 10, Some(9), -1))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.remove_count_line("l-write").unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.update_stock_count(&wave2_count("c-write", StockCountStatus::InProgress))
            .unwrap_err(),
        CoreError::Db(_)
    ));
    let line = s.get_count_line_by_id("l-write").unwrap().unwrap();
    assert_eq!(line.counted_qty, Some(8));
    assert_eq!(
        s.get_stock_count("c-write").unwrap().unwrap().status,
        StockCountStatus::Draft
    );
}

/// The remaining write doors join a caller's transaction: rolling the
/// caller back undoes count/line updates and a line removal alike.
#[test]
fn count_updates_and_removal_join_a_caller_transaction() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    s.create_stock_count(&wave2_count("c-join", StockCountStatus::Draft))
        .unwrap();
    s.add_count_line(&wave2_line("l-join", "c-join", "SKU", 10, Some(8), -2))
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn)
        .update_stock_count(&wave2_count("c-join", StockCountStatus::InProgress))
        .unwrap();
    Store::new(&conn)
        .update_count_line(&wave2_line("l-join", "c-join", "SKU", 10, Some(9), -1))
        .unwrap();
    tx.rollback().unwrap();
    assert_eq!(
        s.get_stock_count("c-join").unwrap().unwrap().status,
        StockCountStatus::Draft
    );
    assert_eq!(
        s.get_count_line_by_id("l-join")
            .unwrap()
            .unwrap()
            .counted_qty,
        Some(8)
    );

    let tx = conn.unchecked_transaction().unwrap();
    Store::new(&conn).remove_count_line("l-join").unwrap();
    tx.rollback().unwrap();
    assert_eq!(
        s.get_count_lines("c-join").unwrap().len(),
        1,
        "a rolled-back removal keeps the line"
    );
}

/// Duplicate counted lines for one SKU are ambiguous: each line states the
/// product's total counted quantity, so applying both sequentially against
/// the live baseline is arbitrary last-wins (lines sort by SKU only) and
/// silently corrupts stock. Completion must refuse, roll back untouched,
/// and succeed exactly once after the operator removes the duplicate.
#[test]
fn complete_stock_count_refuses_duplicate_counted_sku_lines() {
    let conn = fresh_conn();
    let s = Store::new(&conn);
    seed_user(&conn, "user-1");
    seed_product(&conn, "SKU-DUP", "Dup Product");
    let pid: String = conn
        .query_row("SELECT id FROM products WHERE sku='SKU-DUP'", [], |r| {
            r.get(0)
        })
        .unwrap();
    seed_inventory(&conn, &pid, 10);
    s.create_stock_count(&wave2_count("c-dup", StockCountStatus::InProgress))
        .unwrap();
    s.add_count_line(&wave2_line("l-dup1", "c-dup", "SKU-DUP", 10, Some(7), -3))
        .unwrap();
    s.add_count_line(&wave2_line("l-dup2", "c-dup", "SKU-DUP", 10, Some(5), -5))
        .unwrap();

    let err = s.complete_stock_count("c-dup", Some("user-1")).unwrap_err();
    assert_eq!(wave2_field(err), "sku");
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id=?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, 10, "refused completion must not adjust stock");
    assert!(s.list_stock_adjustments().unwrap().is_empty());
    assert_eq!(
        s.get_stock_count("c-dup").unwrap().unwrap().status,
        StockCountStatus::InProgress,
        "refusal rolls the completion claim back"
    );

    s.remove_count_line("l-dup2").unwrap();
    let adjustments = s.complete_stock_count("c-dup", Some("user-1")).unwrap();
    assert_eq!(adjustments.len(), 1);
    assert_eq!(
        (adjustments[0].previous_qty, adjustments[0].adjusted_qty),
        (10, 7)
    );
    // Replay: a second completion is refused and adjusts nothing again.
    assert!(s.complete_stock_count("c-dup", Some("user-1")).is_err());
    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id=?1",
            params![pid],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(qty, 7, "delta counted-expected applied exactly once");
}

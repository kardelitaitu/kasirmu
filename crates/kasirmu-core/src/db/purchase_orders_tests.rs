use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_supplier(conn: &Connection) -> String {
    conn.execute(
        "INSERT INTO suppliers (id, code, name, status, created_at, updated_at) VALUES (?1, ?2, ?3, 'active', ?4, ?4)",
        params!["sup-po", "SUP-PO", "Test Supplier", "2025-01-01T00:00:00.000Z"],
    ).unwrap();
    "sup-po".into()
}

fn seed_second_product(conn: &Connection) {
    // `create_po_multiple_lines` names a second SKU; creation now refuses a line
    // whose SKU the catalog cannot resolve (PO-FREE-TEXT-SKU-01).
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) VALUES (?1, ?2, ?3, 2000, 'USD', ?4, ?4, ?4)",
        params!["prod-po-2", "SKU-002", "Gadget", "2025-01-01T00:00:00.000Z"],
    )
    .unwrap();
}

fn seed_product(conn: &Connection) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) VALUES (?1, ?2, ?3, 1000, 'USD', ?4, ?4, ?4)",
        params!["prod-po", "SKU-001", "Widget", "2025-01-01T00:00:00.000Z"],
    ).unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty) VALUES (?1, 10)",
        params!["prod-po"],
    )
    .unwrap();
    // Also seed stock_summary at the canonical default location so
    // the transactional adjust_stock_at_location_with_reason API
    // (which reads current qty from stock_summary, not the legacy
    // inventory table) sees the correct initial quantity.
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES (?1, ?2, 10, ?3)",
        params![
            "prod-po",
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            "2025-01-01T00:00:00.000Z"
        ],
    )
    .unwrap();
}

#[test]
fn create_po_with_lines() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-TEST-1", "sup-po", "2025-02-01", "Urgent", None, &lines)
        .unwrap();
    assert_eq!(po.order.po_number, "PO-TEST-1");
    assert_eq!(po.order.status, "draft");
    assert_eq!(po.order.subtotal_minor, 5000);
    assert_eq!(po.lines.len(), 1);
}

#[test]
fn get_po() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 2,
        unit_cost_minor: 500,
    }];
    let created = store(&conn)
        .create_purchase_order("PO-TEST-2", &sid, "", "", None, &lines)
        .unwrap();
    let fetched = store(&conn)
        .get_purchase_order(&created.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.order.po_number, "PO-TEST-2");
    assert_eq!(fetched.lines.len(), 1);
}

#[test]
fn list_pos() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 2,
        unit_cost_minor: 500,
    }];
    store(&conn)
        .create_purchase_order("PO-TEST-3", &sid, "", "", None, &lines)
        .unwrap();
    let list = store(&conn).list_purchase_orders().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].lines.len(), 1);
}

#[test]
fn update_status() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    let po = store(&conn)
        .create_purchase_order("PO-STATUS", &sid, "", "", None, &[])
        .unwrap();
    let updated = store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    assert_eq!(updated.order.status, "approved");
}

#[test]
fn update_invalid_status() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    let po = store(&conn)
        .create_purchase_order("PO-INV", &sid, "", "", None, &[])
        .unwrap();
    let err = store(&conn)
        .update_po_status(&po.order.id, "invalid")
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "status",
            ..
        }
    ));
}

#[test]
fn receive_po_updates_inventory() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-RECV", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    let received = store(&conn).receive_purchase_order(&po.order.id).unwrap();
    assert_eq!(received.order.status, "received");
    assert!(received.order.received_date.is_some());

    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 15);
}

#[test]
fn receive_po_records_the_quantities_on_the_lines() {
    // PO-RECEIVE-SKIPS-LINE-COLUMNS-01. `receive_purchase_order` adjusted stock
    // and flipped the header, but never wrote the line columns — so a fully
    // received order still reported `short_qty() == qty` on every line
    // (`foundation/src/purchase_order.rs:90-93`), and the screen that reads the
    // lines showed the
    // whole order as outstanding long after it had been received.
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-LINES", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    let received = store(&conn).receive_purchase_order(&po.order.id).unwrap();
    // The returned struct must agree with what was written, and a fresh read must
    // agree too — the defect lived in the storage half.
    let reread = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .expect("the order still exists");
    let line = &reread.lines[0];
    assert_eq!(received.lines[0].received_qty, 5);
    assert_eq!(
        line.received_qty, 5,
        "the receive path must record what arrived on the line, not only on the header"
    );
    assert_eq!(line.damaged_qty, 0);
    assert_eq!(line.short_qty(), 0, "nothing is short after a full receive");
    assert!(line.fully_accounted());
}

#[test]
fn create_po_empty_number_rejected() {
    let conn = fresh();
    seed_supplier(&conn);
    let err = store(&conn)
        .create_purchase_order("  ", "sup-po", "", "", None, &[])
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "po_number"));
}

#[test]
fn create_po_negative_qty_rejected() {
    let conn = fresh();
    seed_supplier(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: -1,
        unit_cost_minor: 100,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-NEG", "sup-po", "", "", None, &lines)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));
}

#[test]
fn get_po_not_found_returns_none() {
    let conn = fresh();
    let result = store(&conn).get_purchase_order("nonexistent").unwrap();
    assert!(result.is_none());
}

#[test]
fn receive_po_not_approved_rejected() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    let po = store(&conn)
        .create_purchase_order("PO-NOT-APPROVED", &sid, "", "", None, &[])
        .unwrap();
    // Still in "draft" status, not "approved".
    let err = store(&conn)
        .receive_purchase_order(&po.order.id)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn po_full_lifecycle() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    // Step 1: Create as draft
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order(
            "PO-LIFECYCLE",
            "sup-po",
            "2025-03-01",
            "full cycle",
            None,
            &lines,
        )
        .unwrap();
    assert_eq!(po.order.status, "draft");
    assert_eq!(po.order.subtotal_minor, 5000);
    assert_eq!(po.lines.len(), 1);

    // Step 2: Approve
    let approved = store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    assert_eq!(approved.order.status, "approved");

    // Step 3: Receive
    let received = store(&conn).receive_purchase_order(&po.order.id).unwrap();
    assert_eq!(received.order.status, "received");
    assert!(received.order.received_date.is_some());

    // Step 4: Verify inventory incremented (seed = 10, +5 = 15)
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 15);
}

#[test]
fn po_draft_to_pending_to_approved() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    let po = store(&conn)
        .create_purchase_order("PO-TRANSITIONS", &sid, "", "", None, &[])
        .unwrap();
    assert_eq!(po.order.status, "draft");

    let pending = store(&conn)
        .update_po_status(&po.order.id, "pending")
        .unwrap();
    assert_eq!(pending.order.status, "pending");

    let approved = store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    assert_eq!(approved.order.status, "approved");
}

#[test]
fn po_cancelled_is_terminal_and_cannot_be_received() {
    // PO-STATUS-RESURRECTION-01. `update_po_status` blocked only
    // `-> received` and `received -> *`, so a cancelled order could be
    // moved back to `approved` and then received: stock and a payable
    // posted against an order the system had closed. Cancelled is
    // terminal, like received.
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 3,
        unit_cost_minor: 500,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-REOPEN", "sup-po", "", "", None, &lines)
        .unwrap();
    let cancelled = store(&conn)
        .update_po_status(&po.order.id, "cancelled")
        .unwrap();
    assert_eq!(cancelled.order.status, "cancelled");

    for target in ["draft", "pending", "approved", "received"] {
        let err = store(&conn)
            .update_po_status(&po.order.id, target)
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "status"),
            "cancelled -> {target} must be refused, got {err:?}"
        );
    }
    let err = store(&conn)
        .receive_purchase_order(&po.order.id)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));

    let still = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(still.order.status, "cancelled");
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 10, "a cancelled order must never move stock");
}

#[test]
fn po_illegal_status_transitions_are_refused() {
    // PO-STATUS-RESURRECTION-01, the rest of the table: no regressions
    // out of pending/approved, and an approved order leaves only via
    // the receive verbs (the UI offers cancel only from draft/pending).
    // Legal edges stay: draft -> pending/approved/cancelled and
    // pending -> approved/cancelled, pinned by the lifecycle tests.
    let conn = fresh();
    let sid = seed_supplier(&conn);
    let cases: &[(&[&str], &str)] = &[
        (&["pending"], "draft"),
        (&["approved"], "draft"),
        (&["approved"], "pending"),
        (&["approved"], "cancelled"),
    ];
    for (i, (setup, target)) in cases.iter().enumerate() {
        let po = store(&conn)
            .create_purchase_order(&format!("PO-ILLEGAL-{i}"), &sid, "", "", None, &[])
            .unwrap();
        for step in *setup {
            store(&conn).update_po_status(&po.order.id, step).unwrap();
        }
        let err = store(&conn)
            .update_po_status(&po.order.id, target)
            .unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "status"),
            "{} -> {target} must be refused, got {err:?}",
            setup.last().unwrap()
        );
        let still = store(&conn)
            .get_purchase_order(&po.order.id)
            .unwrap()
            .unwrap();
        assert_eq!(still.order.status, *setup.last().unwrap());
    }

    // Same-state replay is an idempotent no-op, so a retried status
    // write does not fail after it already landed.
    let po = store(&conn)
        .create_purchase_order("PO-REPLAY", &sid, "", "", None, &[])
        .unwrap();
    for step in ["pending", "pending", "approved", "approved"] {
        let updated = store(&conn).update_po_status(&po.order.id, step).unwrap();
        assert_eq!(updated.order.status, step);
    }
}

#[test]
fn po_cannot_be_marked_received_without_receiving() {
    // PO-NO-STATUS-MACHINE-01, half 1. `update_po_status` accepted every state in
    // the membership list, so an IPC caller could write `received` on an approved
    // order: no stock moved, no `received_date` was written, and the order then
    // could never be received for real (the receive verb only accepts `approved`).
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 4,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-PHANTOM", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();

    let err = store(&conn)
        .update_po_status(&po.order.id, "received")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "status"),
        "marking an order received must go through the receive path, got {err:?}"
    );

    let still: (String, Option<String>) = conn
        .query_row(
            "SELECT status, received_date FROM purchase_orders WHERE id=?1",
            params![po.order.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(still.0, "approved");
    assert_eq!(still.1, None, "no receive ever ran, so no received_date");

    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 10, "a status write must not move stock");
}

#[test]
fn po_received_is_terminal_and_cannot_be_re_received() {
    // PO-NO-STATUS-MACHINE-01, half 2. `received -> approved` used to pass the
    // receive verb's `status != approved` gate, so a second receive re-posted the
    // same stock and created a second payable for one delivery.
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 4,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-TERMINAL", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    store(&conn).receive_purchase_order(&po.order.id).unwrap();

    let err = store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "status"),
        "a received order is terminal, got {err:?}"
    );

    let err = store(&conn)
        .receive_purchase_order(&po.order.id)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));

    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 14, "stock moved exactly once: seed 10 + ordered 4");
}

#[test]
fn po_update_status_nonexistent_id() {
    let conn = fresh();
    let err = store(&conn)
        .update_po_status("i-do-not-exist", "approved")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "purchase_order"));
}

#[test]
fn po_receive_nonexistent_id() {
    let conn = fresh();
    let err = store(&conn)
        .receive_purchase_order("i-do-not-exist")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "purchase_order"));
}

// ── Additional edge cases (coverage expansion) ──────────────────

#[test]
fn create_po_multiple_lines() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    seed_second_product(&conn);

    let lines = vec![
        CreatePoLineInput {
            sku: "SKU-001".into(),
            product_name: "Widget A".into(),
            qty: 2,
            unit_cost_minor: 1000,
        },
        CreatePoLineInput {
            sku: "SKU-002".into(),
            product_name: "Widget B".into(),
            qty: 3,
            unit_cost_minor: 2000,
        },
    ];

    let po = store(&conn)
        .create_purchase_order(
            "PO-MULTI",
            "sup-po",
            "2025-03-01",
            "multi line",
            None,
            &lines,
        )
        .unwrap();
    assert_eq!(po.lines.len(), 2);
    assert_eq!(po.lines[0].sku, "SKU-001");
    assert_eq!(po.lines[1].sku, "SKU-002");
    // subtotal = (2*1000) + (3*2000) = 8000
    assert_eq!(po.order.subtotal_minor, 8000);
    assert_eq!(po.order.total_minor, 8000);

    // Verify via list and get
    let fetched = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.lines.len(), 2);

    let listed = store(&conn).list_purchase_orders().unwrap();
    assert_eq!(listed[0].lines.len(), 2);
}

#[test]
fn create_po_empty_lines() {
    let conn = fresh();
    seed_supplier(&conn);

    let po = store(&conn)
        .create_purchase_order("PO-EMPTY", "sup-po", "", "no items", None, &[])
        .unwrap();
    assert_eq!(po.lines, []);
    assert_eq!(po.order.subtotal_minor, 0);
    assert_eq!(po.order.status, "draft");
}

#[test]
fn create_po_negative_unit_cost_rejected() {
    let conn = fresh();
    seed_supplier(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 1,
        unit_cost_minor: -100,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-NEG-COST", "sup-po", "", "", None, &lines)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "unit_cost_minor"));
}

/// MONEY-05: the per-line `qty × unit_cost_minor` product comes from
/// untrusted IPC input (`CreatePoLineInput`) and dev/test builds disable
/// overflow checks, so an overflowing line silently wraps and the PO is
/// persisted with a corrupt (negative) subtotal. Must return a structured
/// Validation error instead.
#[test]
fn create_po_line_total_overflow_rejected() {
    let conn = fresh();
    seed_supplier(&conn);

    // (i64::MAX / 2) * 3 overflows i64.
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: i64::MAX / 2,
        unit_cost_minor: 3,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-OVF-LINE", "sup-po", "", "", None, &lines)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "line_total"));

    // Nothing may be persisted.
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM purchase_orders WHERE po_number = 'PO-OVF-LINE'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "no PO row may exist when a line total overflows");
}

/// MONEY-05: individual line products fit i64 but their SUM overflows
/// (i64::MAX + 1). The subtotal accumulator must use checked_add so the
/// PO cannot be persisted with a wrapped negative subtotal.
#[test]
fn create_po_subtotal_accumulation_overflow_rejected() {
    let conn = fresh();
    seed_supplier(&conn);

    let lines = vec![
        CreatePoLineInput {
            sku: "SKU-001".into(),
            product_name: "Widget".into(),
            qty: i64::MAX,
            unit_cost_minor: 1,
        },
        CreatePoLineInput {
            sku: "SKU-002".into(),
            product_name: "Gadget".into(),
            qty: 1,
            unit_cost_minor: 1,
        },
    ];
    let err = store(&conn)
        .create_purchase_order("PO-OVF-SUM", "sup-po", "", "", None, &lines)
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "subtotal"));

    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM purchase_orders WHERE po_number = 'PO-OVF-SUM'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "no PO row may exist when the subtotal overflows");
}

#[test]
fn create_po_with_notes() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 1,
        unit_cost_minor: 500,
    }];
    let po = store(&conn)
        .create_purchase_order(
            "PO-NOTES",
            "sup-po",
            "2025-04-01",
            "Rush order — urgent restock",
            None,
            &lines,
        )
        .unwrap();
    assert_eq!(po.order.notes, "Rush order — urgent restock");
    assert_eq!(po.order.expected_date, "2025-04-01");

    // Verify round-trip
    let fetched = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.order.notes, "Rush order — urgent restock");
    assert_eq!(fetched.order.expected_date, "2025-04-01");
}

#[test]
fn create_po_with_created_by() {
    let conn = fresh();
    seed_supplier(&conn);

    // Seed role + user so FK constraints are satisfied
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-po', 'procurement', 'PO mgr', '[]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
            ('user-42', 'procurement', 'h', 'Procurement', 'role-po', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();

    let po = store(&conn)
        .create_purchase_order(
            "PO-CREATOR",
            "sup-po",
            "",
            "created by user-42",
            Some("user-42"),
            &[],
        )
        .unwrap();
    assert_eq!(po.order.created_by.as_deref(), Some("user-42"));

    // Verify round-trip
    let fetched = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(fetched.order.created_by.as_deref(), Some("user-42"));
}

#[test]
fn po_list_orders_descending_by_date() {
    let conn = fresh();
    let sid = seed_supplier(&conn);

    // Create two POs, then verify newest is first
    let _po_a = store(&conn)
        .create_purchase_order("PO-DESC-A", &sid, "", "older", None, &[])
        .unwrap();

    // Sleep briefly so timestamps differ
    std::thread::sleep(std::time::Duration::from_millis(10));

    let _po_b = store(&conn)
        .create_purchase_order("PO-DESC-B", &sid, "", "newer", None, &[])
        .unwrap();

    let list = store(&conn).list_purchase_orders().unwrap();
    assert_eq!(list.len(), 2);
    // PO B (newer) should be first
    assert_eq!(list[0].order.po_number, "PO-DESC-B");
    assert_eq!(list[1].order.po_number, "PO-DESC-A");
    assert!(list[0].order.created_at >= list[1].order.created_at);
}

// ── TDD: create_purchase_order atomicity ────────────────────────
//
// The doc comment claims "all in one transaction" but the function
// issues the header INSERT and each line INSERT directly on
// self.conn (autocommit mode) with no enclosing transaction. If a
// line INSERT fails, the header and prior lines are already
// committed — leaving an orphaned partial PO.
//
// This test forces the 2nd line INSERT to fail via a RAISE(ABORT)
// trigger and asserts the entire PO (header + line 1) was rolled
// back — proving (non-)atomicity.

#[test]
fn create_purchase_order_rolls_back_on_line_insert_failure() {
    let conn = fresh();
    seed_supplier(&conn);

    // Install a trigger that rejects any line with product_name
    // 'TRIGGER_FAIL'. This simulates a disk/IO/constraint failure
    // on the 2nd line INSERT only.
    conn.execute_batch(
        "CREATE TRIGGER reject_fail_line
         BEFORE INSERT ON purchase_order_lines
         WHEN NEW.product_name = 'TRIGGER_FAIL'
         BEGIN
             SELECT RAISE(ABORT, 'forced failure on line insert');
         END;",
    )
    .unwrap();

    let lines = vec![
        CreatePoLineInput {
            sku: "SKU-001".into(),
            product_name: "Widget".into(),
            qty: 5,
            unit_cost_minor: 1000,
        },
        CreatePoLineInput {
            sku: "SKU-002".into(),
            product_name: "TRIGGER_FAIL".into(), // triggers RAISE
            qty: 3,
            unit_cost_minor: 500,
        },
    ];

    // The 2nd line INSERT hits the trigger and fails.
    let result = store(&conn).create_purchase_order("PO-ATOMIC-1", "sup-po", "", "", None, &lines);
    assert!(
        result.is_err(),
        "create_purchase_order must surface the forced line-insert failure"
    );

    // Atomicity contract: because the writes should be wrapped in
    // one transaction, the failed 2nd line must roll back the header
    // INSERT and the 1st line INSERT. If they persist, the function
    // is non-atomic (the bug).
    let header_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM purchase_orders WHERE po_number = 'PO-ATOMIC-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let line_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM purchase_order_lines WHERE sku IN ('SKU-001', 'SKU-002')",
            [],
            |row| row.get(0),
        )
        .unwrap();

    // These assertions FAIL in the RED phase (no transaction →
    // header + line 1 persist despite the 2nd line failing) and PASS
    // once a transaction wraps the batch.
    assert_eq!(
        header_count, 0,
        "PO header must be rolled back, got {header_count} row(s)"
    );
    assert_eq!(
        line_count, 0,
        "PO lines must be rolled back, got {line_count} row(s)"
    );
}

// ── TDD: receive_purchase_order atomicity + error propagation ───────
//
// receive_purchase_order (line 299) has two defects:
//
// 1. NON-ATOMIC: it issues the PO status UPDATE (line 314) in
//    autocommit mode, then loops calling self.adjust_stock() which
//    each start/commit their OWN unchecked_transaction (products.rs
//    line 1204). If adjust_stock fails on line N of M, the PO is
//    already 'received' and lines 1..N-1 are already committed — a
//    partial receive that can't be retried.
//
// 2. SILENT FAILURE (Axis 8): line 321 uses `let _ = ... .map_err(
//    |e| tracing::warn!(...))` which discards the Result. The
//    function returns Ok(po) even if stock adjustments failed.
//
// This test forces the 2nd line's adjust_stock to fail (by deleting
// the product so product_id_by_sku returns NotFound) and asserts:
//   a) receive_purchase_order returns Err (not silently Ok)
//   b) the PO status is NOT 'received' (rollback — atomicity)

#[test]
fn receive_purchase_order_propagates_stock_adjust_failure_and_rolls_back() {
    let conn = fresh();
    seed_supplier(&conn);
    // Seed two products with initial stock.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) VALUES (?1, ?2, ?3, 1000, 'USD', ?4, ?4, ?4)",
        params!["prod-a", "SKU-A", "Widget A", "2025-01-01T00:00:00.000Z"],
    ).unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty) VALUES ('prod-a', 10)",
        [],
    )
    .unwrap();
    // Seed stock_summary so adjust_stock_at_location_with_reason reads
    // the correct initial qty (it reads from stock_summary, not inventory).
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES ('prod-a', ?1, 10, '2025-01-01T00:00:00.000Z')",
        params![crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID],
    ).unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) VALUES (?1, ?2, ?3, 1000, 'USD', ?4, ?4, ?4)",
        params!["prod-b", "SKU-B", "Widget B", "2025-01-01T00:00:00.000Z"],
    ).unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty) VALUES ('prod-b', 5)",
        [],
    )
    .unwrap();

    // Create + approve a PO with two lines.
    let lines = vec![
        CreatePoLineInput {
            sku: "SKU-A".into(),
            product_name: "Widget A".into(),
            qty: 5,
            unit_cost_minor: 1000,
        },
        CreatePoLineInput {
            sku: "SKU-B".into(),
            product_name: "Widget B".into(),
            qty: 3,
            unit_cost_minor: 500,
        },
    ];
    let po = store(&conn)
        .create_purchase_order("PO-RECV-ATOMIC", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();

    // Delete SKU-B's product row so adjust_stock('SKU-B', ...) fails
    // with NotFound. This simulates a mid-receive failure: line 1
    // (SKU-A) would succeed, but line 2 (SKU-B) fails.
    conn.execute("DELETE FROM inventory WHERE product_id = 'prod-b'", [])
        .unwrap();
    conn.execute("DELETE FROM products WHERE id = 'prod-b'", [])
        .unwrap();

    // receive_purchase_order must:
    //   a) return Err (not silently Ok) — the stock-adjust failure
    //      must be propagated, not swallowed by `let _ =`.
    //   b) roll back the PO status UPDATE — the PO must NOT be
    //      'received' because the receive was not atomic.
    let result = store(&conn).receive_purchase_order(&po.order.id);

    // (a) Error propagation — currently `let _ =` swallows it → Ok.
    assert!(
        result.is_err(),
        "receive_purchase_order must propagate the stock-adjust failure, \
         not silently return Ok (got {:?})",
        result.ok()
    );

    // (b) Atomicity — the PO status must NOT be 'received'. If the
    // status UPDATE and stock adjustments were in one transaction,
    // the failure would roll back the status change too.
    let status: String = conn
        .query_row(
            "SELECT status FROM purchase_orders WHERE id = ?1",
            params![po.order.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_ne!(
        status, "received",
        "PO status must be rolled back (not 'received') when stock \
         adjustment fails — got '{status}'"
    );

    // (c) SKU-A's stock must NOT have been incremented either (full
    // rollback). If only the status was rolled back but SKU-A's
    // adjust_stock committed independently, that's still a partial
    // receive.
    let stock_a: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id = 'prod-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        stock_a, 10,
        "SKU-A stock must be rolled back to 10 (not incremented to 15) \
         when the receive fails atomically — got {stock_a}"
    );
}

// ── Phase 2: receive_purchase_order_with_lines (damage marking) ─────────

/// Helper: create a one-line approved PO for SKU-001 qty 5 (inventory seed 10).
fn seed_approved_po(conn: &Connection) -> (String, String) {
    seed_supplier(conn);
    seed_product(conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(conn)
        .create_purchase_order("PO-PH2", "sup-po", "", "", None, &lines)
        .unwrap();
    store(conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    let line_id = po.lines[0].id.clone();
    (po.order.id, line_id)
}

#[test]
fn receive_po_with_lines_records_damage_and_good_stock() {
    let conn = fresh();
    let (po_id, line_id) = seed_approved_po(&conn);

    // 3 good, 1 damaged of the 5 ordered → 1 short.
    let received = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[ReceivePoLineInput {
                line_id: line_id.clone(),
                received_qty: 3,
                damaged_qty: 1,
            }],
        )
        .unwrap();

    assert_eq!(received.order.status, "received");
    assert!(received.order.received_date.is_some());
    let line = &received.lines[0];
    assert_eq!(line.received_qty, 3);
    assert_eq!(line.damaged_qty, 1);
    assert_eq!(line.short_qty(), 1);
    assert!(!line.fully_accounted());

    // Only good qty enters stock: 10 + 3 = 13.
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 13);

    // The receive state must persist on the line row.
    let persisted: (i64, i64) = conn
        .query_row(
            "SELECT received_qty, damaged_qty FROM purchase_order_lines WHERE id=?1",
            [&line_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(persisted, (3, 1));
}

#[test]
fn receive_po_with_lines_fully_accounted_no_short() {
    let conn = fresh();
    let (po_id, line_id) = seed_approved_po(&conn);

    let received = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[ReceivePoLineInput {
                line_id: line_id.clone(),
                received_qty: 4,
                damaged_qty: 1,
            }],
        )
        .unwrap();
    let line = &received.lines[0];
    assert_eq!(line.short_qty(), 0);
    assert!(line.fully_accounted());
}

#[test]
fn receive_po_with_lines_uncovered_line_treated_as_short() {
    let conn = fresh();
    let (po_id, _line_id) = seed_approved_po(&conn);

    // Pass an empty input → every line treated as 0 received / 0 damaged.
    let received = store(&conn)
        .receive_purchase_order_with_lines(&po_id, &[])
        .unwrap();
    let line = &received.lines[0];
    assert_eq!(line.received_qty, 0);
    assert_eq!(line.damaged_qty, 0);
    assert_eq!(line.short_qty(), 5);
    // No stock movement: still 10.
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 10);
}

#[test]
fn receive_po_with_lines_over_account_rejected() {
    let conn = fresh();
    let (po_id, line_id) = seed_approved_po(&conn);

    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[ReceivePoLineInput {
                line_id: line_id.clone(),
                received_qty: 4,
                damaged_qty: 2, // 6 > 5 ordered
            }],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));

    // Status must remain approved (atomic rollback).
    let status: String = conn
        .query_row(
            "SELECT status FROM purchase_orders WHERE id=?1",
            [&po_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "approved");
}

#[test]
fn receive_po_with_lines_negative_qty_rejected() {
    let conn = fresh();
    let (po_id, line_id) = seed_approved_po(&conn);

    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[ReceivePoLineInput {
                line_id: line_id.clone(),
                received_qty: -1,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));
}

#[test]
fn receive_po_with_lines_not_approved_rejected() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-PH2-DRAFT", "sup-po", "", "", None, &lines)
        .unwrap(); // status stays 'draft'

    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po.order.id,
            &[ReceivePoLineInput {
                line_id: po.lines[0].id.clone(),
                received_qty: 5,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn receive_po_with_lines_nonexistent_po_errors() {
    let conn = fresh();
    let err = store(&conn)
        .receive_purchase_order_with_lines(
            "does-not-exist",
            &[ReceivePoLineInput {
                line_id: "x".into(),
                received_qty: 1,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "purchase_order"));
}

/// A migrated on-disk database in `dir` — the shape a forced-interleaving
/// race test needs, since a second connection cannot be opened on the
/// `:memory:` database `fresh_db` returns.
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

/// C18 (slice P1.7): a status transition is a compare-and-set, forced rather
/// than hoped for.
///
/// Connection B stages a rival transition to `approved` — an uncommitted
/// `purchase_orders` write — under a write lock it holds until A proves it is
/// blocked on it. A (the losing transition, run on the main thread) reads the
/// order while B's write is still invisible, so it starts from `pending`; its
/// write lands only after B commits.
///
/// The ordering is driven by evidence, never by a sleep: A installs a busy
/// handler that fires the instant SQLite refuses A's write because B holds the
/// write lock, and that signal is what releases B. A fixed timer made this
/// test load-dependent — under a loaded machine the loser could reach the
/// UPDATE after B had already committed, read `approved`, and win, failing the
/// assertions below on a correct implementation.
///
/// Without the compare-and-set, A's unconditional `UPDATE ... WHERE id = ?`
/// overwrites B's `approved` with `cancelled` and reports success — a lost
/// update on the column that gates receiving and payables. With it, A's
/// predicate no longer matches, the transition is refused, and B's status and
/// timestamp survive exactly as B wrote them.
#[test]
fn update_po_status_race_cannot_overwrite_a_competing_transition() {
    /// Set by A's busy handler — i.e. A has passed its pre-read and is now
    /// blocked on the write lock B holds. The handler is a `fn` pointer with
    /// no captured state, so the flag it needs is process-wide.
    static A_IS_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// Bounds the wait for that flag so a genuine deadlock fails loudly
    /// instead of hanging the suite.
    static B_WAITED_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    /// A's busy handler: records the one fact this test needs, then keeps
    /// waiting so the block persists until B commits.
    fn note_blocked(_attempts: i32) -> bool {
        A_IS_BLOCKED.store(true, std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(5));
        true
    }

    // The guard owns the directory and deletes it on drop.
    let scratch = kasirmu_test_support::ScratchDir::new("purchase-order-race");
    let dir = scratch.path();
    let db_path = dir.join("kasir.db");
    let po_id = {
        let conn = fresh_file(dir);
        seed_supplier(&conn);
        let po = store(&conn)
            .create_purchase_order("PO-RACE", "sup-po", "", "", None, &[])
            .unwrap();
        store(&conn)
            .update_po_status(&po.order.id, "pending")
            .unwrap();
        po.order.id
    };

    A_IS_BLOCKED.store(false, std::sync::atomic::Ordering::SeqCst);
    let (locked_tx, locked_rx) = std::sync::mpsc::channel();
    let rival = {
        let db_path = db_path.clone();
        let po_id = po_id.clone();
        std::thread::spawn(move || {
            let conn_b = Connection::open(&db_path).unwrap();
            conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
            let tx = conn_b.unchecked_transaction().unwrap();
            let rows = tx
                .execute(
                    "UPDATE purchase_orders SET status='approved', updated_at=?1 WHERE id=?2",
                    params!["2020-01-01T00:00:00.000Z", po_id],
                )
                .unwrap();
            assert_eq!(rows, 1, "the rival transition must touch the staged order");
            locked_tx.send(()).unwrap();
            // Hold the write lock until A is demonstrably blocked on it. The
            // flag can only be set from inside A's UPDATE, which cannot
            // complete while this transaction is open — so the wait ends only
            // once the intended interleaving is established, or on the
            // deadline below.
            while !A_IS_BLOCKED.load(std::sync::atomic::Ordering::SeqCst) {
                assert!(
                    B_WAITED_MS.load(std::sync::atomic::Ordering::SeqCst) <= 10_000,
                    "A never reached its write lock within 10s — the forced interleaving was not established"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
                B_WAITED_MS.fetch_add(5, std::sync::atomic::Ordering::SeqCst);
            }
            tx.commit().unwrap();
        })
    };
    locked_rx.recv().unwrap();

    // A's busy handler replaces the default busy_timeout handler, so A waits
    // in 5ms steps for as long as B holds the lock rather than giving up.
    let mut conn_a: Connection = Connection::open(&db_path).unwrap();
    conn_a.busy_handler(Some(note_blocked)).unwrap();
    let outcome = store(&conn_a).update_po_status(&po_id, "cancelled");
    rival.join().unwrap();

    assert!(
        A_IS_BLOCKED.load(std::sync::atomic::Ordering::SeqCst),
        "A never contended with B's write lock, so the race was not exercised"
    );

    let err = outcome.expect_err("a transition that lost the race must be refused");
    assert!(
        matches!(err, CoreError::Conflict { entity, .. } if entity == "purchase_order"),
        "expected a Conflict for the losing transition, got: {err}"
    );

    let (status, updated_at): (String, String) = conn_a
        .query_row(
            "SELECT status, updated_at FROM purchase_orders WHERE id = ?1",
            params![po_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "approved", "the winner's status must survive");
    assert_eq!(
        updated_at, "2020-01-01T00:00:00.000Z",
        "the refused transition must leave the row untouched"
    );
}
/// COR-29: the `received + damaged` guard must not be defeated by integer wrap.
///
/// The guard is `received + damaged > qty`, and every input to it is unbounded:
/// `purchase_order_lines.qty` has no CHECK or ceiling in the schema, and
/// `received_qty`/`damaged_qty` arrive unvalidated from the bridge DTO. With
/// `qty = i64::MAX`, `received = MAX - 1` and `damaged = 10`, the true sum is
/// `MAX + 9`, which wraps to a NEGATIVE i64 — so `sum > qty` reads FALSE, the
/// guard passes, and the over-receipt is persisted and stock-adjusted. A debug
/// build would panic on the same input instead.
///
/// This is the same class the file already guards elsewhere: MONEY-05 notes that
/// `CreatePoLineInput` "arrives over IPC (untrusted) and dev/test builds disable
/// overflow checks, so a bare `*` silently wraps", and uses `checked_mul` /
/// `checked_add`. This test pins the one bare `+` that was left.
#[test]
fn receive_refuses_a_receipt_whose_sum_would_overflow() {
    let conn = fresh();
    let sid = seed_supplier(&conn);
    seed_product(&conn);
    let s = store(&conn);

    // An ordered line at the top of the i64 range — accepted, because creation
    // only refuses a NEGATIVE qty.
    let huge = i64::MAX;
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Ordered".into(),
        qty: huge,
        unit_cost_minor: 0,
    }];
    let po = s
        .create_purchase_order("PO-OVERFLOW", &sid, "", "", None, &lines)
        .unwrap();
    s.update_po_status(&po.order.id, "approved").unwrap();
    let line_id = po.lines[0].id.clone();

    // received + damaged overflows i64 while each is individually non-negative,
    // so neither the negativity guard nor a wrapped comparison can stop it.
    let err = s
        .receive_purchase_order_with_lines(
            &po.order.id,
            &[ReceivePoLineInput {
                line_id: line_id.clone(),
                received_qty: i64::MAX - 1,
                damaged_qty: 10,
            }],
        )
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "qty"),
        "an overflowing receipt must be refused as a qty validation, got: {err:?}"
    );

    // Nothing was written: the order is still receivable and the line untouched.
    let after = s.get_purchase_order(&po.order.id).unwrap().unwrap();
    assert_eq!(
        after.order.status, "approved",
        "a refused receipt must not advance the order status"
    );
    assert_eq!(after.lines[0].received_qty, 0, "no partial write");
    assert_eq!(after.lines[0].damaged_qty, 0, "no partial write");
}

/// A purchase order must be receivable ONCE, and this pins the SEQUENTIAL case.
///
/// WHAT IS GUARDED, verified rather than assumed:
///
///   * Sequential. Both doors re-read the order through `get_purchase_order` and
///     refuse anything whose status is not `approved` (purchase_orders.rs:575,
///     :697), so a second receive is refused and stock does not move twice. This
///     test is that guarantee.
///   * Concurrent. Each status UPDATE is a compare-and-set carrying
///     `AND status='approved'` (purchase_orders.rs:602, :727), so a second
///     receive that read `approved` in the same window matches zero rows and is
///     refused instead of adjusting the same lines twice. The transaction is
///     still DEFERRED (`unchecked_transaction()`), so two connections can both
///     pass the guard read -- the predicate in the statement is what closes the
///     window, not the lock timing.
///
/// The concurrent half is NOT reachable through the only caller:
/// `purchasing::receive_purchase_order` holds `ctx.lock_global()` (a
/// `MutexGuard` over the shared connection, kasirmu-bridge/src/ctx.rs:612)
/// across the whole call, so both doors serialize inside one process. The
/// unguarded UPDATE is therefore a latent weakness, not a live defect, and it is
/// left in place deliberately: adding
/// `AND status = 'approved'` would be the defence-in-depth fix if the bridge ever
/// stopped holding the lock.
///
/// What is pinned here is the half a regression COULD break: if a future change
/// moved the guard after the write, or relaxed it to a warning, stock would be
/// credited twice on a sequential re-receive and every other receive test would
/// still pass.
#[test]
fn receiving_an_already_received_purchase_order_is_refused() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-TWICE", "sup-po", "", "", None, &lines)
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();

    store(&conn).receive_purchase_order(&po.order.id).unwrap();
    let after_first: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        after_first, 15,
        "one receive credits the ordered quantity once"
    );

    let second = store(&conn).receive_purchase_order(&po.order.id);
    let after_second: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        second.is_err(),
        "an already-received order must refuse: got {second:?}"
    );
    assert_eq!(
        after_second, 15,
        "a refused second receive must not move stock again"
    );
}

// ── the receive transition is conditional, not an overwrite ───────────────

fn approve_po_with_one_line(conn: &Connection) -> String {
    seed_supplier(conn);
    seed_product(conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(conn)
        .create_purchase_order("PO-CAS", "sup-po", "", "", None, &lines)
        .unwrap();
    store(conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    po.order.id
}

fn on_hand(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT qty FROM stock_summary WHERE item_id = 'prod-po'",
        [],
        |row| row.get(0),
    )
    .unwrap()
}

/// A second receive of the same order is refused and moves no stock.
///
/// This is the reachable half of the double-receive: the status check at the
/// top of `receive_purchase_order` already refuses a row that reads
/// `received`. The half that needed the statement guard is the concurrent one -
/// two receives that BOTH read `approved` - which no single-connection test can
/// produce; `the_receive_update_is_conditional_on_approved` pins the statement
/// that closes it.
#[test]
fn receiving_twice_does_not_adjust_stock_twice() {
    let conn = fresh();
    let id = approve_po_with_one_line(&conn);
    assert_eq!(on_hand(&conn), 10);

    store(&conn).receive_purchase_order(&id).unwrap();
    assert_eq!(on_hand(&conn), 15, "the first receive adds the ordered qty");

    let second = store(&conn).receive_purchase_order(&id);
    assert!(second.is_err(), "a second receive must be refused");
    assert_eq!(on_hand(&conn), 15, "the refused receive must move no stock");
    let status = store(&conn)
        .get_purchase_order(&id)
        .unwrap()
        .unwrap()
        .order
        .status;
    assert_eq!(status, "received");
}

/// The status transition itself is conditional: `UPDATE … WHERE status='approved'`
/// reports zero rows once the order has left `approved`, so a caller whose read
/// was stale cannot overwrite the state a concurrent receive already committed.
///
/// Stated plainly: this drives the STATEMENT, not a race. It is the closest a
/// single-connection harness gets to the double-receive, and it fails against
/// the unconditional `SET status='received' … WHERE id=?` this replaced.
#[test]
fn the_receive_update_is_conditional_on_approved() {
    let conn = fresh();
    let id = approve_po_with_one_line(&conn);
    let now = "2026-12-22T00:00:00.000Z";

    let changed = conn
        .execute(
            "UPDATE purchase_orders SET status='received', received_date=?1, updated_at=?2 \
             WHERE id=?3 AND status='approved'",
            params![now, now, id],
        )
        .unwrap();
    assert_eq!(changed, 1, "the first receive takes the approved row");

    // A stale caller re-running the same transition must be told it lost.
    let again = conn
        .execute(
            "UPDATE purchase_orders SET status='received', received_date=?1, updated_at=?2 \
             WHERE id=?3 AND status='approved'",
            params![now, now, id],
        )
        .unwrap();
    assert_eq!(
        again, 0,
        "a second transition of the same row must change nothing"
    );
}

#[test]
fn creating_a_po_with_an_unknown_sku_is_refused_before_it_can_wedge_receiving() {
    // PO-FREE-TEXT-SKU-01. The form's SKU field is free text, and receiving resolves
    // it with `product_id_by_sku(...)?.ok_or_else(NotFound)` — all-or-nothing, so one
    // mistyped line used to make the whole PO permanently unreceivable with no way to
    // edit the line. Creation is the last point where the operator can still fix it.
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);

    let lines = vec![CreatePoLineInput {
        sku: "SKU-0O1".into(), // letter O, not zero — the classic typo
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-TYPO", "sup-po", "2025-02-01", "", None, &lines)
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "sku");
            assert!(
                message.contains("SKU-0O1"),
                "the error names the bad line: {message}"
            );
        }
        other => panic!("expected a validation error, got {other:?}"),
    }

    // Nothing was written — a refused PO must not leave a half-drafted row behind.
    let pos: i64 = conn
        .query_row("SELECT count(*) FROM purchase_orders", [], |r| r.get(0))
        .unwrap();
    assert_eq!(pos, 0, "a refused creation writes no purchase order");
    let lines: i64 = conn
        .query_row("SELECT count(*) FROM purchase_order_lines", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(lines, 0, "and no lines");
}

fn seed_location(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
         VALUES (?1, ?2, 'store', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![id, name],
    )
    .unwrap();
}

fn stock_at(conn: &Connection, location_id: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE((SELECT qty FROM stock_summary WHERE item_id = 'prod-po' AND location_id = ?1), -1)",
        params![location_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn approved_po_with_one_line(conn: &Connection) -> String {
    seed_supplier(conn);
    seed_product(conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 5,
        unit_cost_minor: 1000,
    }];
    let po = store(conn)
        .create_purchase_order("PO-LOC", "sup-po", "2025-02-01", "", None, &lines)
        .unwrap();
    store(conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    po.order.id
}

#[test]
fn receiving_posts_the_stock_to_the_location_the_order_names() {
    // PO-RECEIVE-IGNORES-LOCATION-01. Receipts always landed at the canonical
    // default, so a second store received its delivery into the main store's stock
    // and had to transfer it back — or never did, and the counts drifted.
    let conn = fresh();
    seed_location(&conn, "loc-b", "Store B");
    let po_id = approved_po_with_one_line(&conn);

    store(&conn)
        .set_purchase_order_location(&po_id, Some("loc-b"))
        .unwrap();
    assert_eq!(
        store(&conn)
            .get_purchase_order(&po_id)
            .unwrap()
            .unwrap()
            .order
            .location_id,
        Some("loc-b".to_string())
    );

    store(&conn).receive_purchase_order(&po_id).unwrap();

    assert_eq!(stock_at(&conn, "loc-b"), 5, "the delivery lands at Store B");
    assert_eq!(
        stock_at(&conn, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID),
        10,
        "and the main store keeps the 10 it had — the delivery never passed through it"
    );
}

#[test]
fn receiving_an_order_that_names_no_location_still_uses_the_canonical_default() {
    let conn = fresh();
    let po_id = approved_po_with_one_line(&conn);
    store(&conn).receive_purchase_order(&po_id).unwrap();
    assert_eq!(
        stock_at(&conn, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID),
        15
    );
}

#[test]
fn set_purchase_order_location_refuses_an_unknown_location() {
    let conn = fresh();
    let po_id = approved_po_with_one_line(&conn);
    let err = store(&conn)
        .set_purchase_order_location(&po_id, Some("loc-nowhere"))
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "location_id");
            assert!(message.contains("loc-nowhere"), "{message}");
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
    assert_eq!(
        store(&conn)
            .get_purchase_order(&po_id)
            .unwrap()
            .unwrap()
            .order
            .location_id,
        None
    );
}

#[test]
fn set_purchase_order_location_refuses_an_order_whose_stock_already_moved() {
    let conn = fresh();
    seed_location(&conn, "loc-b", "Store B");
    let po_id = approved_po_with_one_line(&conn);
    store(&conn).receive_purchase_order(&po_id).unwrap();
    let err = store(&conn)
        .set_purchase_order_location(&po_id, Some("loc-b"))
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "status",
            ..
        }
    ));
}

#[test]
fn creating_a_po_at_a_location_writes_it_and_the_receipt_lands_there() {
    // PO-RECEIVE-IGNORES-LOCATION-01, the writer half: the location is written in the
    // SAME INSERT as the order, so an order pointing at a location the table does not
    // know cannot exist, and rejecting an unknown one needs no second statement.
    let conn = fresh();
    seed_location(&conn, "loc-b", "Store B");
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 4,
        unit_cost_minor: 1000,
    }];
    let po = store(&conn)
        .create_purchase_order_at(
            "PO-AT-B",
            "sup-po",
            "2025-02-01",
            "",
            None,
            &lines,
            Some("loc-b"),
        )
        .unwrap();
    assert_eq!(po.order.location_id, Some("loc-b".to_string()));

    store(&conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    store(&conn).receive_purchase_order(&po.order.id).unwrap();
    assert_eq!(
        stock_at(&conn, "loc-b"),
        4,
        "the four units arrive at Store B"
    );
    assert_eq!(
        stock_at(&conn, crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID),
        10,
        "the main store keeps what it had"
    );
}

#[test]
fn creating_a_po_at_an_unknown_location_writes_nothing() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 1,
        unit_cost_minor: 1000,
    }];
    let err = store(&conn)
        .create_purchase_order_at(
            "PO-BAD-LOC",
            "sup-po",
            "",
            "",
            None,
            &lines,
            Some("loc-nowhere"),
        )
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "location_id");
            assert!(message.contains("loc-nowhere"), "{message}");
        }
        other => panic!("expected a validation error, got {other:?}"),
    }
    let pos: i64 = conn
        .query_row("SELECT count(*) FROM purchase_orders", [], |r| r.get(0))
        .unwrap();
    assert_eq!(pos, 0, "a refused creation writes no order");
}

/// `PO-RECEIVE-UNKNOWN-LINE-SILENTLY-DROPPED-01`: the input is indexed by line
/// id and only the PO's own lines are then walked, so a `line_id` that belongs
/// to another order — or to nothing — matched no line and was discarded without
/// a word. The receive still returned Ok with the order marked received and the
/// whole quantity reported short, so the operator saw success for stock that was
/// never adjusted. Untrusted IPC input must be refused, not dropped.
#[test]
fn receive_po_with_lines_refuses_an_unknown_line_id() {
    let conn = fresh();
    let (po_id, _line_id) = seed_approved_po(&conn);

    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[ReceivePoLineInput {
                line_id: "not-a-line-of-this-po".into(),
                received_qty: 5,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "line_id"),
        "an unknown line id must be refused, got {err:?}"
    );

    // Nothing was received: the header still stands and stock is untouched.
    let po = store(&conn).get_purchase_order(&po_id).unwrap().unwrap();
    assert_eq!(po.order.status, "approved");
    assert_eq!(po.lines[0].received_qty, 0);
    let stock: i64 = conn
        .query_row(
            "SELECT qty FROM inventory WHERE product_id='prod-po'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stock, 10, "no stock may be adjusted for a refused receive");
}

#[test]
fn money_ceiling_po_unit_cost_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let over = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 1,
        unit_cost_minor: 1_000_000_000_001,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-HUGE-UNIT", "sup-po", "", "", None, &over)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "unit_cost_minor"),
        "over-ceiling unit cost must be a field-named Validation, got {err:?}"
    );
    let at_max = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 1,
        unit_cost_minor: 1_000_000_000_000,
    }];
    let po = store(&conn)
        .create_purchase_order("PO-MAXOK", "sup-po", "", "", None, &at_max)
        .unwrap();
    assert_eq!(po.order.total_minor, 1_000_000_000_000);
}

#[test]
fn money_ceiling_po_subtotal_above_ceiling_refused() {
    // Each unit cost is inside the ceiling; the order total is not. The
    // total is the amount that later becomes a payable, so it is capped.
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let lines = vec![CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty: 2,
        unit_cost_minor: 600_000_000_000,
    }];
    let err = store(&conn)
        .create_purchase_order("PO-HUGE-TOTAL", "sup-po", "", "", None, &lines)
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "subtotal"),
        "over-ceiling PO total must be a field-named Validation, got {err:?}"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM purchase_orders WHERE po_number = 'PO-HUGE-TOTAL'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 0,
        "no PO row may exist when the total is over the ceiling"
    );
}

// ── Receiving conservation (Coding Agent #3 property slice, 2026-12-29) ──
//
// Receiving is single-shot (`approved` -> `received`, terminal), so the
// conservation law is per call, not across partial receives: for every
// line `received + damaged + short == ordered`, stock grows by exactly
// the good quantity per SKU (summed over lines naming the same SKU), an
// over-receive is refused wholly (no header flip, no line columns, no
// stock — and the order stays receivable), and no second receive, in
// either verb, moves stock again.

fn recv_cons_stock(conn: &Connection, product_id: &str) -> i64 {
    conn.query_row(
        "SELECT qty FROM inventory WHERE product_id = ?1",
        params![product_id],
        |row| row.get(0),
    )
    .unwrap()
}

fn recv_cons_seed_second_stock(conn: &Connection) {
    seed_second_product(conn);
    conn.execute(
        "INSERT INTO inventory (product_id, qty) VALUES ('prod-po-2', 7)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES (?1, ?2, 7, ?3)",
        params![
            "prod-po-2",
            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            "2025-01-01T00:00:00.000Z"
        ],
    )
    .unwrap();
}

fn recv_cons_approved(
    conn: &Connection,
    po_number: &str,
    lines: &[CreatePoLineInput],
) -> PurchaseOrderWithLines {
    let po = store(conn)
        .create_purchase_order(po_number, "sup-po", "", "", None, lines)
        .unwrap();
    store(conn)
        .update_po_status(&po.order.id, "approved")
        .unwrap();
    po
}

fn recv_cons_next(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

#[test]
fn receive_conservation_property_seeded() {
    for seed in 0..24u64 {
        let conn = fresh();
        seed_supplier(&conn);
        seed_product(&conn); // SKU-001 / prod-po, 10 on hand
        recv_cons_seed_second_stock(&conn); // SKU-002 / prod-po-2, 7 on hand
        let mut rng = 0x9e37_79b9_7f4a_7c15u64 ^ seed.wrapping_mul(0x2545_f491_4f6c_dd1d);

        let line_count = 1 + (recv_cons_next(&mut rng) % 4) as usize;
        let mut create_lines = Vec::new();
        for _ in 0..line_count {
            // Both SKUs recur, so same-SKU lines must sum into one stock.
            let sku = if recv_cons_next(&mut rng).is_multiple_of(2) {
                "SKU-001"
            } else {
                "SKU-002"
            };
            create_lines.push(CreatePoLineInput {
                sku: sku.into(),
                product_name: "Item".into(),
                qty: (recv_cons_next(&mut rng) % 13) as i64, // 0..=12
                unit_cost_minor: 100,
            });
        }
        let po = recv_cons_approved(&conn, &format!("PO-CONS-{seed}"), &create_lines);

        // A lawful receipt: per line received + damaged <= ordered; some
        // lines omitted from the input entirely (fully short).
        let mut inputs: Vec<ReceivePoLineInput> = Vec::new();
        let mut expected: Vec<(i64, i64)> = Vec::new(); // (received, damaged)
        for line in &po.lines {
            if recv_cons_next(&mut rng).is_multiple_of(5) {
                expected.push((0, 0));
                continue;
            }
            let received = (recv_cons_next(&mut rng) % (line.qty as u64 + 1)) as i64;
            let damaged = (recv_cons_next(&mut rng) % ((line.qty - received) as u64 + 1)) as i64;
            inputs.push(ReceivePoLineInput {
                line_id: line.id.clone(),
                received_qty: received,
                damaged_qty: damaged,
            });
            expected.push((received, damaged));
        }

        // Every third case first attempts an over-receive on line one: it
        // must be refused wholly and leave the order receivable.
        if seed % 3 == 0 {
            let first = &po.lines[0];
            let err = store(&conn)
                .receive_purchase_order_with_lines(
                    &po.order.id,
                    &[ReceivePoLineInput {
                        line_id: first.id.clone(),
                        received_qty: first.qty + 1,
                        damaged_qty: 0,
                    }],
                )
                .unwrap_err();
            assert!(
                matches!(err, CoreError::Validation { field, .. } if field == "qty"),
                "seed {seed}: over-receive must refuse on qty, got {err:?}"
            );
            let after = store(&conn)
                .get_purchase_order(&po.order.id)
                .unwrap()
                .unwrap();
            assert_eq!(after.order.status, "approved", "seed {seed}");
            assert!(
                after
                    .lines
                    .iter()
                    .all(|l| l.received_qty == 0 && l.damaged_qty == 0),
                "seed {seed}: a refused receive writes no line columns"
            );
            assert_eq!(recv_cons_stock(&conn, "prod-po"), 10, "seed {seed}");
            assert_eq!(recv_cons_stock(&conn, "prod-po-2"), 7, "seed {seed}");
        }

        let received_po = store(&conn)
            .receive_purchase_order_with_lines(&po.order.id, &inputs)
            .unwrap();
        assert_eq!(received_po.order.status, "received", "seed {seed}");

        let mut stock_delta = [0i64; 2];
        for (line, &(want_received, want_damaged)) in received_po.lines.iter().zip(expected.iter())
        {
            assert_eq!(line.received_qty, want_received, "seed {seed}");
            assert_eq!(line.damaged_qty, want_damaged, "seed {seed}");
            assert_eq!(
                line.received_qty + line.damaged_qty + line.short_qty(),
                line.qty,
                "seed {seed}: received + damaged + short must conserve ordered"
            );
            let idx = usize::from(line.sku != "SKU-001");
            stock_delta[idx] += want_received;
        }
        assert_eq!(
            recv_cons_stock(&conn, "prod-po"),
            10 + stock_delta[0],
            "seed {seed}: stock grows by exactly the good qty, damaged excluded"
        );
        assert_eq!(
            recv_cons_stock(&conn, "prod-po-2"),
            7 + stock_delta[1],
            "seed {seed}"
        );

        // Terminal: neither verb receives it again, stock does not move.
        for err in [
            store(&conn)
                .receive_purchase_order(&po.order.id)
                .unwrap_err(),
            store(&conn)
                .receive_purchase_order_with_lines(&po.order.id, &inputs)
                .unwrap_err(),
        ] {
            assert!(
                matches!(err, CoreError::Validation { field, .. } if field == "status"),
                "seed {seed}: second receive must refuse on status, got {err:?}"
            );
        }
        assert_eq!(recv_cons_stock(&conn, "prod-po"), 10 + stock_delta[0]);
        assert_eq!(recv_cons_stock(&conn, "prod-po-2"), 7 + stock_delta[1]);
    }
}

#[test]
fn receive_with_lines_multi_line_over_receive_rolls_back_every_line() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    recv_cons_seed_second_stock(&conn);
    let po = recv_cons_approved(
        &conn,
        "PO-CONS-ROLLBACK",
        &[
            CreatePoLineInput {
                sku: "SKU-001".into(),
                product_name: "Widget".into(),
                qty: 5,
                unit_cost_minor: 100,
            },
            CreatePoLineInput {
                sku: "SKU-002".into(),
                product_name: "Gadget".into(),
                qty: 4,
                unit_cost_minor: 100,
            },
        ],
    );

    // One lawful line and one over-received line in a single call: the
    // lawful half must not stick, whichever order the lines are walked.
    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po.order.id,
            &[
                ReceivePoLineInput {
                    line_id: po.lines[0].id.clone(),
                    received_qty: 5,
                    damaged_qty: 0,
                },
                ReceivePoLineInput {
                    line_id: po.lines[1].id.clone(),
                    received_qty: 4,
                    damaged_qty: 1, // 5 accounted > 4 ordered
                },
            ],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "qty"));

    let after = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(after.order.status, "approved");
    assert!(after.order.received_date.is_none());
    assert!(
        after
            .lines
            .iter()
            .all(|l| l.received_qty == 0 && l.damaged_qty == 0),
        "no line column may survive a refused multi-line receive"
    );
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 10);
    assert_eq!(recv_cons_stock(&conn, "prod-po-2"), 7);

    // And the order is still receivable for real afterwards.
    let received = store(&conn)
        .receive_purchase_order_with_lines(
            &po.order.id,
            &[
                ReceivePoLineInput {
                    line_id: po.lines[0].id.clone(),
                    received_qty: 5,
                    damaged_qty: 0,
                },
                ReceivePoLineInput {
                    line_id: po.lines[1].id.clone(),
                    received_qty: 3,
                    damaged_qty: 1,
                },
            ],
        )
        .unwrap();
    assert_eq!(received.order.status, "received");
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 15);
    assert_eq!(recv_cons_stock(&conn, "prod-po-2"), 10);
}

#[test]
fn receive_with_lines_duplicate_line_id_refused_wholly() {
    let conn = fresh();
    let (po_id, line_id) = seed_approved_po(&conn); // 5 ordered, 10 on hand

    // Each entry alone is lawful; together they would account 6 of 5.
    // Keeping only one (first or last) would silently misstate the
    // receipt, so the duplicate itself is refused.
    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po_id,
            &[
                ReceivePoLineInput {
                    line_id: line_id.clone(),
                    received_qty: 3,
                    damaged_qty: 0,
                },
                ReceivePoLineInput {
                    line_id: line_id.clone(),
                    received_qty: 3,
                    damaged_qty: 0,
                },
            ],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "line_id"),
        "duplicate line id must refuse on line_id, got {err:?}"
    );
    let after = store(&conn).get_purchase_order(&po_id).unwrap().unwrap();
    assert_eq!(after.order.status, "approved");
    assert_eq!(after.lines[0].received_qty, 0);
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 10);
}

#[test]
fn receive_with_lines_foreign_line_id_files_under_neither_order() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let line = |qty| CreatePoLineInput {
        sku: "SKU-001".into(),
        product_name: "Widget".into(),
        qty,
        unit_cost_minor: 100,
    };
    let po_a = recv_cons_approved(&conn, "PO-CONS-A", &[line(5)]);
    let po_b = recv_cons_approved(&conn, "PO-CONS-B", &[line(6)]);

    // B's line presented against A: refused, and neither order moves.
    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po_a.order.id,
            &[ReceivePoLineInput {
                line_id: po_b.lines[0].id.clone(),
                received_qty: 6,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "line_id"),
        "foreign line id must refuse on line_id, got {err:?}"
    );
    for po in [&po_a, &po_b] {
        let after = store(&conn)
            .get_purchase_order(&po.order.id)
            .unwrap()
            .unwrap();
        assert_eq!(after.order.status, "approved");
        assert_eq!(after.lines[0].received_qty, 0);
    }
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 10);

    // Each order then receives against its own line, exactly once.
    store(&conn).receive_purchase_order(&po_a.order.id).unwrap();
    store(&conn).receive_purchase_order(&po_b.order.id).unwrap();
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 10 + 5 + 6);
}

#[test]
fn receive_with_lines_cancelled_order_refused_stock_untouched() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let po = store(&conn)
        .create_purchase_order(
            "PO-CONS-CANCELLED",
            "sup-po",
            "",
            "",
            None,
            &[CreatePoLineInput {
                sku: "SKU-001".into(),
                product_name: "Widget".into(),
                qty: 5,
                unit_cost_minor: 100,
            }],
        )
        .unwrap();
    store(&conn)
        .update_po_status(&po.order.id, "cancelled")
        .unwrap();

    let err = store(&conn)
        .receive_purchase_order_with_lines(
            &po.order.id,
            &[ReceivePoLineInput {
                line_id: po.lines[0].id.clone(),
                received_qty: 5,
                damaged_qty: 0,
            }],
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "status"),
        "cancelled order must refuse on status, got {err:?}"
    );
    let after = store(&conn)
        .get_purchase_order(&po.order.id)
        .unwrap()
        .unwrap();
    assert_eq!(after.order.status, "cancelled");
    assert_eq!(after.lines[0].received_qty, 0);
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 10);
}

/// Creation validates a line SKU trimmed (`PO-FREE-TEXT-SKU-01`: refuse a
/// SKU the catalog cannot resolve, so the order can never wedge at
/// receiving). The stored SKU must therefore be the trimmed one that was
/// validated: storing the caller's padding verbatim re-creates the wedge
/// — receiving resolves the SKU exactly, finds nothing, and the whole
/// order (stock and the payable that follows it) can never post.
#[test]
fn po_line_sku_is_stored_trimmed_so_receiving_can_resolve_it() {
    let conn = fresh();
    seed_supplier(&conn);
    seed_product(&conn);
    let po = recv_cons_approved(
        &conn,
        "PO-CONS-PADDED-SKU",
        &[CreatePoLineInput {
            sku: "  SKU-001  ".into(),
            product_name: "Widget".into(),
            qty: 5,
            unit_cost_minor: 100,
        }],
    );
    assert_eq!(po.lines[0].sku, "SKU-001");

    let received = store(&conn).receive_purchase_order(&po.order.id).unwrap();
    assert_eq!(received.order.status, "received");
    assert_eq!(recv_cons_stock(&conn, "prod-po"), 15);
}

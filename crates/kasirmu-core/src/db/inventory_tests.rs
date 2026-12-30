use super::*;
use crate::migrations;
use crate::subscription::SubscriptionTier;
use rusqlite::Connection;

/// A provisioned store. See `migrations::seed_provisioned_baseline` for why
/// the baseline rows are seeded here rather than shipped by the migration
/// (ADR #56 §2.6).
fn fresh() -> Connection {
    // O-T01: `fresh_db` clones a pre-migrated snapshot (~3 ms) rather than
    // replaying all 68 migrations (~305 ms). It sets foreign_keys=ON itself.
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

// ── MSL-46: a UNIQUE name index that whitespace defeats ─────────

/// `name` is stored untrimmed, so the UNIQUE index on it treats values that
/// render identically as distinct rows.
///
/// The column carries `idx_inventory_locations_name_unique ON
/// inventory_locations(name) WHERE is_active = 1`, which exists to stop two
/// active locations sharing a name. But both writers bind the caller's raw
/// string, so `"Back Room"`, `"Back Room "` and `"  Back Room"` are three rows
/// — measured, all three create successfully.
///
/// The impact is that the duplicate the index exists to prevent is still
/// reachable, and it renders invisibly: `listInventoryLocations` feeds the
/// cashier-facing `LocationPicker` and `ShiftBar`, where two entries display
/// as the same name and the operator has no way to tell which one they chose.
/// The same class as MSL-45, one table over — the constraint is defeated not
/// by a bad value but by an unstripped one.
#[test]
fn a_location_name_is_stored_trimmed_so_the_unique_index_holds() {
    let conn = fresh();
    let s = store(&conn);

    s.create_inventory_location("Back Room", "store", "")
        .unwrap();

    // The same display name with padding must be refused, not stored as a
    // second row the picker renders identically.
    for padded in ["Back Room ", "  Back Room", "\tBack Room"] {
        let err = s
            .create_inventory_location(padded, "store", "")
            .expect_err("a padded duplicate must not slip past the unique index");
        // The conflict must name the field, not surface as an opaque DB error.
        assert!(
            matches!(err, CoreError::Conflict { .. }),
            "expected a Conflict for {padded:?}, got {err:?}"
        );
    }

    // Count the NAME under test, not the table: the base migration seeds two
    // system locations ('Default Inventory', 'In Transit', 20260813_init.sql
    // :1525/:1531), so a bare COUNT would measure the seed.
    let named: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM inventory_locations WHERE name LIKE 'Back Room%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        named, 1,
        "exactly the one location the operator named — no padded siblings"
    );
}

/// A padded name is still a legal name once trimmed, and the update path agrees
/// with the create path.
#[test]
fn a_padded_name_is_trimmed_and_stored() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .create_inventory_location("  Front Room  ", "store", "")
        .unwrap();

    let name: String = conn
        .query_row(
            "SELECT name FROM inventory_locations WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Front Room", "stored trimmed");

    // And the update path is held to the same rule.
    s.update_inventory_location(&id, "  Front Room  ", "store", "")
        .unwrap();
    let after: String = conn
        .query_row(
            "SELECT name FROM inventory_locations WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after, "Front Room", "an update must trim too");
}

#[test]
fn test_locations_crud() {
    let conn = fresh();
    let s = store(&conn);

    let id1 = s
        .create_inventory_location("Warehouse A", "warehouse", "Primary warehouse")
        .unwrap();
    let _id2 = s
        .create_inventory_location("Store Front", "store", "POS register floor")
        .unwrap();

    let locs = s.list_inventory_locations().unwrap();
    assert_eq!(locs.len(), 4); // 2 seeded default/transit + 2 new
    assert_eq!(locs[2].name, "Store Front");
    assert_eq!(locs[3].name, "Warehouse A");

    s.update_inventory_location(&id1, "Warehouse A Updated", "warehouse", "Updated desc")
        .unwrap();
    let locs = s.list_inventory_locations().unwrap();
    let updated = locs.iter().find(|l| l.id == id1).unwrap();
    assert_eq!(updated.name, "Warehouse A Updated");
    assert_eq!(updated.description, "Updated desc");

    s.deactivate_inventory_location(&id1).unwrap();
    let locs = s.list_inventory_locations().unwrap();
    let deactivated = locs.iter().find(|l| l.id == id1).unwrap();
    assert!(!deactivated.is_active);
}

#[test]
fn test_workspace_locations() {
    let conn = fresh();
    // Seed workspace type and instance
    conn.execute(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name) VALUES ('ws-1', 'retail', 'default', 'Main POS')",
        []
    ).unwrap();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Warehouse A", "warehouse", "")
        .unwrap();
    let bindings = vec![WorkspaceInventoryLocation {
        id: String::default(),
        instance_id: "ws-1".to_owned(),
        location_id: loc_id.clone(),
        is_primary: true,
        allow_negative_stock: true,
        sort_order: 1,
    }];

    s.set_workspace_inventory_locations("ws-1", &bindings)
        .unwrap();
    let retrieved = s.get_workspace_inventory_locations("ws-1").unwrap();
    assert_eq!(retrieved.len(), 1);
    assert_eq!(retrieved[0].location_id, loc_id);
    assert!(retrieved[0].allow_negative_stock);
}

#[test]
fn test_shifts() {
    let conn = fresh();
    // Seed a role and user
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-1', 'Role', 'Desc', '[]')",
        []
    ).unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('u-1', 'user', 'hash', 'User', 'r-1')",
        []
    ).unwrap();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Warehouse A", "warehouse", "")
        .unwrap();

    // Start shift
    let shift = s
        .start_inventory_shift("u-1", &loc_id, None, "shift notes")
        .unwrap();
    assert_eq!(shift.status, "active");
    assert!(shift.ended_at.is_none());

    // Attempting to open another active shift at the same location should error
    let err = s
        .start_inventory_shift("u-1", &loc_id, None, "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));

    let active = s.get_active_inventory_shift("u-1").unwrap();
    assert_eq!(active.unwrap().id, shift.id);

    s.end_inventory_shift(&shift.id).unwrap();
    let active = s.get_active_inventory_shift("u-1").unwrap();
    assert!(active.is_none());
}

#[test]
fn test_thresholds() {
    let conn = fresh();
    // Seed a product
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('p-1', 'SKU-1', 'Prod 1', 100, 'USD')",
        []
    ).unwrap();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Warehouse A", "warehouse", "")
        .unwrap();

    s.set_stock_threshold("p-1", Some(&loc_id), 10, true)
        .unwrap();
    let list = s.get_stock_thresholds(Some(&loc_id)).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].threshold, 10);

    s.delete_stock_threshold(&list[0].id).unwrap();
    let list = s.get_stock_thresholds(Some(&loc_id)).unwrap();
    assert_eq!(list.len(), 0);
}

// ── Validation & Error Paths ──────────────────────────────────────

#[test]
fn create_inventory_location_invalid_type_errors() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .create_inventory_location("Bad", "invalid_type", "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "type", .. }));
}

#[test]
fn create_inventory_location_empty_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.create_inventory_location("", "store", "").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_inventory_location_whitespace_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.create_inventory_location("   ", "store", "").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn update_inventory_location_nonexistent_errors() {
    let conn = fresh();
    let s = store(&conn);
    let err = s
        .update_inventory_location("nonexistent-id", "New", "store", "")
        .unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "inventory_location",
            ..
        }
    ));
}

#[test]
fn deactivate_inventory_location_with_stock_errors() {
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Test Loc", "store", "")
        .unwrap();
    // Seed a product with stock at this location
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-1', 'SKU-1', 'Prod', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-1', ?1, 5)",
        params![loc_id],
    )
    .unwrap();

    let err = s.deactivate_inventory_location(&loc_id).unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "location",
            ..
        }
    ));
    assert!(
        err.to_string().contains("non-zero stock balance"),
        "expected non-zero stock balance message, got: {err}"
    );
}

#[test]
fn deactivate_inventory_location_with_legacy_stock_errors() {
    // LOCATION-DEACTIVATE-MISSES-LEGACY-01. A product whose quantity lives ONLY in
    // the legacy `inventory` aggregate (no stock_summary rows anywhere) still has
    // stock, and the adjust path treats that aggregate as the stock at every
    // location — so deactivation must refuse it for the same reason it refuses a
    // summary balance.
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Legacy Loc", "store", "")
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-legacy', 'SKU-LEGACY', 'Legacy Prod', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty, updated_at) \
         VALUES ('prod-legacy', 7, '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let err = s.deactivate_inventory_location(&loc_id).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "location",
                ..
            }
        ),
        "expected a validation refusal, got {err:?}"
    );
    assert!(
        err.to_string().contains("non-zero stock balance"),
        "expected the balance message, got: {err}"
    );
}

#[test]
fn deactivate_inventory_location_ignores_a_legacy_row_at_zero() {
    // The legacy half of the balance check must not block a location just because
    // an empty aggregate row exists (products_tests seeds those shapes).
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Legacy Empty", "store", "")
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-zero', 'SKU-ZERO', 'Zero Prod', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO inventory (product_id, qty, updated_at) \
         VALUES ('prod-zero', 0, '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    s.deactivate_inventory_location(&loc_id).unwrap();
}

#[test]
fn deactivate_inventory_location_with_negative_stock_errors() {
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Negative Loc", "store", "")
        .unwrap();
    // Seed a product with a NEGATIVE balance at this location — a negative
    // balance must block deactivation just like a positive one (LOC-02).
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-neg', 'SKU-NEG', 'Prod', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-neg', ?1, -3)",
        params![loc_id],
    )
    .unwrap();

    let err = s.deactivate_inventory_location(&loc_id).unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "location",
            ..
        }
    ));
    assert!(
        err.to_string().contains("non-zero stock balance"),
        "expected non-zero stock balance message, got: {err}"
    );
    // The location must still be active afterwards.
    let active: i64 = conn
        .query_row(
            "SELECT is_active FROM inventory_locations WHERE id = ?1",
            params![loc_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        active, 1,
        "location must remain active after failed deactivation"
    );
}

#[test]
fn deactivate_inventory_location_with_zero_balance_succeeds() {
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Zero Loc", "store", "")
        .unwrap();
    // A zero-balance row must NOT block deactivation.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-zero', 'SKU-ZERO', 'Prod', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-zero', ?1, 0)",
        params![loc_id],
    )
    .unwrap();

    s.deactivate_inventory_location(&loc_id).unwrap();
    let active: i64 = conn
        .query_row(
            "SELECT is_active FROM inventory_locations WHERE id = ?1",
            params![loc_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active, 0, "zero-balance location should deactivate");
}

#[test]
fn deactivate_inventory_location_nonexistent_errors() {
    let conn = fresh();
    let s = store(&conn);
    // A missing ID must surface a NotFound error rather than a silent no-op (LOC-03).
    let err = s.deactivate_inventory_location("nonexistent").unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "inventory_location",
            ..
        }
    ));
}

#[test]
fn deactivate_inventory_location_already_inactive_errors() {
    let conn = fresh();
    let s = store(&conn);

    let loc_id = s
        .create_inventory_location("Inactive Loc", "store", "")
        .unwrap();
    s.deactivate_inventory_location(&loc_id).unwrap();

    // Deactivating an already-inactive location should report a clear error.
    let err = s.deactivate_inventory_location(&loc_id).unwrap_err();
    assert!(matches!(
        err,
        CoreError::Validation {
            field: "location",
            ..
        }
    ));
    assert!(
        err.to_string().contains("already inactive"),
        "expected already-inactive message, got: {err}"
    );
}

#[test]
fn get_workspace_locations_empty_for_unbound_workspace() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name) \
         VALUES ('ws-empty', 'retail', 'default', 'Empty')",
        [],
    )
    .unwrap();

    let locs = s.get_workspace_inventory_locations("ws-empty").unwrap();
    assert_eq!(locs, []);
}

#[test]
fn end_inventory_shift_nonexistent_errors() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.end_inventory_shift("nonexistent-shift").unwrap_err();
    assert!(matches!(
        err,
        CoreError::NotFound {
            entity: "active_inventory_shift",
            ..
        }
    ));
}

#[test]
fn list_inventory_shifts_empty_returns_empty() {
    let conn = fresh();
    let s = store(&conn);
    let shifts = s.list_inventory_shifts().unwrap();
    assert_eq!(shifts, []);
}
#[test]
fn test_inventory_transaction_lifecycle() {
    let conn = fresh();
    let s = store(&conn);

    // Seed FK rows: role + user for staff_id constraint
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-inv', 'InvRole', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-1', 'staff1', 'hash', 'Staff 1', 'r-inv')",
        [],
    )
    .unwrap();

    // Seed a location and product with stock
    let loc_id = s.create_inventory_location("Store", "store", "").unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-stock', 'STOCK-SKU', 'Stocked', 1000, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-stock', ?1, 100)",
        params![loc_id],
    )
    .unwrap();

    // Create a stock-count transaction with one line (no delta change, just audit)
    let lines = vec![InventoryTransactionLineInput {
        sku: "STOCK-SKU".into(),
        product_name: "Stocked Product".into(),
        qty: 50,
        delta: 0,
        barcode_scanned: None,
    }];
    let tx_id = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_id,
            "staff-1",
            "audit notes",
            &lines,
        )
        .unwrap();
    assert_ne!(tx_id, "");

    // Verify it appears in list
    let txns = s.list_inventory_transactions().unwrap();
    assert_eq!(txns.len(), 1);
    assert_eq!(txns[0].id.as_str(), tx_id);
    assert_eq!(txns[0].notes, "audit notes");

    // Verify we can get the full transaction with lines
    let (header, detail_lines) = s.get_inventory_transaction(&tx_id).unwrap().unwrap();
    assert_eq!(header.id.as_str(), tx_id);
    assert_eq!(detail_lines.len(), 1);
    assert_eq!(detail_lines[0].sku, "STOCK-SKU");
    assert_eq!(detail_lines[0].qty, 50);
}

#[test]
fn get_inventory_transaction_not_found_returns_none() {
    let conn = fresh();
    let s = store(&conn);
    let result = s.get_inventory_transaction("nonexistent-tx").unwrap();
    assert!(result.is_none());
}

#[test]
fn list_inventory_transactions_empty() {
    let conn = fresh();
    let s = store(&conn);
    let txns = s.list_inventory_transactions().unwrap();
    assert_eq!(txns, []);
}

/// An unknown stored `type` must FAIL the read, not be relabelled.
///
/// `InventoryTransactionType::from_stored_str` documents that an unknown value
/// returns `None` "so a future migration adding a new type fails LOUDLY rather
/// than silently truncating audit history". The read mappers used to contradict
/// that: `.unwrap_or(ManualAdjustment)` relabelled a future-migration row as a
/// manager override, so an audit report would show the wrong type for a real
/// event. The mappers now surface `ParseError` instead, honouring the contract.
#[test]
fn an_unknown_transaction_type_fails_the_read_instead_of_relabelling_it() {
    let conn = fresh();
    let s = store(&conn);
    // The shipped table has a CHECK constraint limiting `type` to the current
    // variants, so the only way to seed a value a FUTURE migration might add is
    // to rebuild the table without it — precisely the scenario the enum's
    // 'fails LOUDLY' contract is written for.
    conn.execute_batch(
        "DROP TABLE inventory_transactions; \
         CREATE TABLE inventory_transactions ( \
             id TEXT PRIMARY KEY, \
             type TEXT NOT NULL, \
             location_id TEXT NOT NULL, \
             staff_id TEXT NOT NULL, \
             transfer_id TEXT, \
             purchase_order_id TEXT, \
             notes TEXT NOT NULL DEFAULT '', \
             created_at TEXT NOT NULL DEFAULT '2026-01-01T00:00:00.000Z', \
             inventory_shift_id TEXT \
         );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO inventory_transactions (id, type, location_id, staff_id, notes) \
         VALUES ('tx-future', 'layaway-hold', 'loc-x', 'staff-x', '')",
        [],
    )
    .unwrap();

    // Both the list mapper and the single-row mapper must fail loudly.
    assert!(
        s.list_inventory_transactions().is_err(),
        "an unknown type must not be coerced to a known variant in the list"
    );
    assert!(
        s.get_inventory_transaction("tx-future").is_err(),
        "an unknown type must not be coerced to a known variant when fetched"
    );
}

#[test]
fn list_inventory_transactions_for_shift_filters_by_staff_location_and_time() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-inv3', 'InvRole3', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-a', 'a', 'hash', 'A', 'r-inv3')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-b', 'b', 'hash', 'B', 'r-inv3')",
        [],
    )
    .unwrap();

    let loc_a = s.create_inventory_location("Loc A", "store", "").unwrap();
    let loc_b = s
        .create_inventory_location("Loc B", "warehouse", "")
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('p-shift', 'SKU-SHIFT', 'Shift Item', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-shift', ?1, 100)",
        params![loc_a],
    )
    .unwrap();

    let line = InventoryTransactionLineInput {
        sku: "SKU-SHIFT".into(),
        product_name: "Shift".into(),
        qty: 1,
        delta: 0,
        barcode_scanned: None,
    };

    // Create a transaction for staff-a at loc-a (within window).
    let tx_a = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_a,
            "staff-a",
            "staff-a at loc-a",
            std::slice::from_ref(&line),
        )
        .unwrap();

    // Create a transaction for staff-a at loc-b (different location).
    let _tx_a_loc_b = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_b,
            "staff-a",
            "staff-a at loc-b",
            std::slice::from_ref(&line),
        )
        .unwrap();

    // Create a transaction for staff-b at loc-a (different staff).
    let _tx_b = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_a,
            "staff-b",
            "staff-b at loc-a",
            std::slice::from_ref(&line),
        )
        .unwrap();

    let since = "2020-01-01T00:00:00.000Z";

    // Should only return staff-a at loc-a.
    let filtered = s
        .list_inventory_transactions_for_shift("staff-a", &loc_a, since)
        .unwrap();
    assert_eq!(filtered.len(), 1, "should only find the matching tx");
    assert_eq!(filtered[0].id.as_str(), tx_a);

    // Empty result for a different staff.
    let none = s
        .list_inventory_transactions_for_shift("staff-b", &loc_b, since)
        .unwrap();
    assert!(none.is_empty(), "no transactions for staff-b at loc-b");
}

#[test]
fn test_stock_threshold_upsert_updates_existing() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('p-upsert', 'SKU-U', 'Upsert', 100, 'USD')",
        [],
    )
    .unwrap();

    // Create initial threshold
    s.set_stock_threshold("p-upsert", None, 10, true).unwrap();
    let list = s.get_stock_thresholds(None).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].threshold, 10);
    assert!(list[0].enabled);

    // Upsert: update threshold value and disable
    s.set_stock_threshold("p-upsert", None, 25, false).unwrap();
    let list = s.get_stock_thresholds(None).unwrap();
    assert_eq!(list.len(), 1, "upsert should not create duplicate");
    assert_eq!(list[0].threshold, 25);
    assert!(!list[0].enabled);
}

#[test]
fn test_stock_threshold_global_vs_per_location() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('p-glob', 'SKU-G', 'Global', 100, 'USD')",
        [],
    )
    .unwrap();
    let loc_id = s
        .create_inventory_location("Test Loc", "store", "")
        .unwrap();

    // Set a global threshold (null location_id)
    s.set_stock_threshold("p-glob", None, 5, true).unwrap();
    // Set a per-location threshold
    s.set_stock_threshold("p-glob", Some(&loc_id), 15, true)
        .unwrap();

    let global_list = s.get_stock_thresholds(None).unwrap();
    assert_eq!(global_list.len(), 1);
    assert_eq!(global_list[0].threshold, 5);

    let loc_list = s.get_stock_thresholds(Some(&loc_id)).unwrap();
    assert_eq!(loc_list.len(), 1);
    assert_eq!(loc_list[0].threshold, 15);
}

#[test]
fn set_workspace_locations_replaces_existing_bindings() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name) \
         VALUES ('ws-replace', 'retail', 'default', 'Replace')",
        [],
    )
    .unwrap();

    let loc_a = s.create_inventory_location("Loc A", "store", "").unwrap();
    let loc_b = s
        .create_inventory_location("Loc B", "warehouse", "")
        .unwrap();

    // Set initial binding
    let initial = vec![WorkspaceInventoryLocation {
        id: String::default(),
        instance_id: "ws-replace".into(),
        location_id: loc_a.clone(),
        is_primary: true,
        allow_negative_stock: false,
        sort_order: 0,
    }];
    s.set_workspace_inventory_locations("ws-replace", &initial)
        .unwrap();

    // Replace with two bindings (different locations, different settings)
    let replacement = vec![
        WorkspaceInventoryLocation {
            id: String::default(),
            instance_id: "ws-replace".into(),
            location_id: loc_b.clone(),
            is_primary: true,
            allow_negative_stock: true,
            sort_order: 0,
        },
        WorkspaceInventoryLocation {
            id: String::default(),
            instance_id: "ws-replace".into(),
            location_id: loc_a.clone(),
            is_primary: false,
            allow_negative_stock: false,
            sort_order: 1,
        },
    ];
    s.set_workspace_inventory_locations("ws-replace", &replacement)
        .unwrap();

    let retrieved = s.get_workspace_inventory_locations("ws-replace").unwrap();
    assert_eq!(retrieved.len(), 2);
    // First should be primary (loc_b)
    assert_eq!(retrieved[0].location_id, loc_b);
    assert!(retrieved[0].is_primary);
    assert!(retrieved[0].allow_negative_stock);
    // Second should be secondary (loc_a)
    assert_eq!(retrieved[1].location_id, loc_a);
    assert!(!retrieved[1].is_primary);
    assert!(!retrieved[1].allow_negative_stock);
}

/// COR-32: a rebind must invalidate the 30s location cache.
///
/// `resolve_primary_location` caches the resolved location for 30 seconds.
/// The write path `set_workspace_inventory_locations` replaces the bindings
/// in one transaction, so a cached entry from before the write is stale the
/// moment the transaction commits. If the mutation does not clear the cache,
/// the next sale keeps deducting from the OLD location for up to 30s after
/// the operator rebound the workspace.
///
/// This pins the fix: the mutator must invalidate the cache so the very next
/// resolve sees the new binding.
#[test]
fn set_workspace_inventory_locations_invalidates_the_location_cache() {
    use crate::location_resolver::{invalidate_location_cache, resolve_primary_location};

    // Start from a clean cache so a leftover entry from another test cannot
    // mask the defect (the cache is process-global).
    invalidate_location_cache();

    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('store-pos', 'Store POS')",
        [],
    )
    .unwrap();
    // No bound_location_id: a store-pos workspace resolves through the
    // workspace_inventory_locations rows, and a bound id would trip the
    // split-brain guard once bindings exist.
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name) \
         VALUES ('ws-inv', 'store-pos', 'default', 'Invalidate')",
        [],
    )
    .unwrap();

    let loc_a = s.create_inventory_location("Loc A", "store", "").unwrap();
    let loc_b = s
        .create_inventory_location("Loc B", "warehouse", "")
        .unwrap();

    let bind = |loc: &str| {
        vec![WorkspaceInventoryLocation {
            id: String::default(),
            instance_id: "ws-inv".into(),
            location_id: loc.to_owned(),
            is_primary: true,
            allow_negative_stock: false,
            sort_order: 0,
        }]
    };

    // Bind A, then resolve: this populates the 30s cache with A.
    s.set_workspace_inventory_locations("ws-inv", &bind(&loc_a))
        .unwrap();
    let resolved = resolve_primary_location(&conn, "ws-inv", None).unwrap();
    assert_eq!(resolved.as_str(), loc_a);

    // Rebind to B. The write path must drop the cached A.
    s.set_workspace_inventory_locations("ws-inv", &bind(&loc_b))
        .unwrap();
    let resolved_after = resolve_primary_location(&conn, "ws-inv", None).unwrap();
    assert_eq!(
        resolved_after.as_str(),
        loc_b,
        "a rebind must invalidate the location cache, not serve the stale binding"
    );

    invalidate_location_cache();
}

#[test]
fn update_inventory_location_invalid_type_errors() {
    let conn = fresh();
    let s = store(&conn);
    let loc_id = s.create_inventory_location("Valid", "store", "").unwrap();
    let err = s
        .update_inventory_location(&loc_id, "Bad", "invalid_type", "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field: "type", .. }));
}

#[test]
fn update_inventory_location_empty_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let loc_id = s.create_inventory_location("Valid", "store", "").unwrap();
    let err = s
        .update_inventory_location(&loc_id, "", "store", "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_inventory_transaction_adjusts_stock() {
    let conn = fresh();
    let s = store(&conn);

    // Seed FK rows: role + user for staff_id constraint
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-inv2', 'InvRole2', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-2', 'staff2', 'hash', 'Staff 2', 'r-inv2')",
        [],
    )
    .unwrap();

    let loc_id = s
        .create_inventory_location("Warehouse", "warehouse", "")
        .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('prod-delta', 'DELTA', 'Delta Item', 500, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-delta', ?1, 50)",
        params![loc_id],
    )
    .unwrap();

    // Create a manual adjustment: add 10 units
    let lines = vec![InventoryTransactionLineInput {
        sku: "DELTA".into(),
        product_name: "Delta Item".into(),
        qty: 10,
        delta: 10, // positive = credit
        barcode_scanned: None,
    }];
    s.create_inventory_transaction(
        crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
        &loc_id,
        "staff-2",
        "added 10 units",
        &lines,
    )
    .unwrap();

    // Verify stock increased
    let stock: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = 'prod-delta' AND location_id = ?1",
            params![loc_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock, 60, "stock should have increased by 10");
}

// ── Extended edge cases (coverage 19→30) ──────────────────────────

#[test]
fn start_shift_nonexistent_user_fk_errors() {
    let conn = fresh();
    let s = store(&conn);
    let loc_id = s
        .create_inventory_location("Test Loc", "store", "")
        .unwrap();
    let err = s
        .start_inventory_shift("nonexistent-user", &loc_id, None, "")
        .unwrap_err();
    // FK violation on users(id) returns a rusqlite error wrapped in CoreError::Db
    assert!(matches!(err, CoreError::Db(_)));
}

#[test]
fn end_already_ended_shift_errors() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-eae', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         VALUES ('u-eae', 'user', 'hash', 'User', 'r-eae')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();

    let shift = s.start_inventory_shift("u-eae", &loc_id, None, "").unwrap();
    s.end_inventory_shift(&shift.id).unwrap();

    // Ending again should error
    let err = s.end_inventory_shift(&shift.id).unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "active_inventory_shift")
    );
}

#[test]
fn list_shifts_orders_by_started_at_desc() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-ord', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         VALUES ('u-ord', 'user', 'hash', 'User', 'r-ord')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();

    let shift1 = s
        .start_inventory_shift("u-ord", &loc_id, None, "first")
        .unwrap();
    // End shift1 first so we can start shift2
    s.end_inventory_shift(&shift1.id).unwrap();

    std::thread::sleep(std::time::Duration::from_millis(10));
    let _shift2 = s
        .start_inventory_shift("u-ord", &loc_id, None, "second")
        .unwrap();

    let all = s.list_inventory_shifts().unwrap();
    assert_eq!(all.len(), 2);
    // Most recent first
    assert_eq!(all[0].notes, "second");
    assert_eq!(all[1].notes, "first");
}

#[test]
fn deactivate_location_with_pending_transfers_errors() {
    let conn = fresh();
    let s = store(&conn);
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();

    // Seed user + transfer referencing this location
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) \
         VALUES ('r-deact', 'Role', '', '[]', 'now', 'now')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) \
         VALUES ('u-deact', 'user', 'hash', 'User', 'r-deact', 'now', 'now')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_transfers (id, transfer_number, status, source_location_id, destination_location_id, \
         created_by, created_at, updated_at) \
         VALUES ('tr-pend', 'TRF-1', 'in_transit', ?1, ?1, 'u-deact', 'now', 'now')",
        params![loc_id],
    )
    .unwrap();

    let err = s.deactivate_inventory_location(&loc_id).unwrap_err();
    assert!(
        err.to_string().contains("pending stock transfers"),
        "expected pending transfer message, got: {err}"
    );
}

#[test]
fn create_transaction_with_multiple_lines_and_barcode() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-ml', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-ml', 's', 'hash', 'S', 'r-ml')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('p-a', 'SKU-A', 'A', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('p-b', 'SKU-B', 'B', 200, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-a', ?1, 20)",
        params![loc_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-b', ?1, 30)",
        params![loc_id],
    )
    .unwrap();

    let lines = vec![
        InventoryTransactionLineInput {
            sku: "SKU-A".into(),
            product_name: "Product A".into(),
            qty: 10,
            delta: -5,
            barcode_scanned: Some("BARCODE-A".into()),
        },
        InventoryTransactionLineInput {
            sku: "SKU-B".into(),
            product_name: "Product B".into(),
            qty: 5,
            delta: 3,
            barcode_scanned: None,
        },
    ];
    let tx_id = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
            &loc_id,
            "staff-ml",
            "multi-line + barcode",
            &lines,
        )
        .unwrap();

    let (_, detail_lines) = s.get_inventory_transaction(&tx_id).unwrap().unwrap();
    assert_eq!(detail_lines.len(), 2);
    // Lines ordered by sort_order
    assert_eq!(detail_lines[0].sku, "SKU-A");
    assert_eq!(detail_lines[0].qty, 10);
    assert_eq!(
        detail_lines[0].barcode_scanned.as_deref(),
        Some("BARCODE-A")
    );
    assert_eq!(detail_lines[1].sku, "SKU-B");
    assert_eq!(detail_lines[1].qty, 5);
    assert!(detail_lines[1].barcode_scanned.is_none());
}

#[test]
fn list_transactions_orders_by_created_at_desc() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-tord', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         VALUES ('staff-tord', 's', 'hash', 'S', 'r-tord')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('p-tord', 'SKU-T', 'T', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-tord', ?1, 100)",
        params![loc_id],
    )
    .unwrap();

    let line = vec![InventoryTransactionLineInput {
        sku: "SKU-T".into(),
        product_name: "T".into(),
        qty: 1,
        delta: 0,
        barcode_scanned: None,
    }];
    let tx1 = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_id,
            "staff-tord",
            "first",
            &line,
        )
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(10));
    let tx2 = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc_id,
            "staff-tord",
            "second",
            &line,
        )
        .unwrap();

    let all = s.list_inventory_transactions().unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].id.as_str(), tx2, "most recent first");
    assert_eq!(all[1].id.as_str(), tx1);
}

#[test]
fn delete_nonexistent_threshold_succeeds() {
    let conn = fresh();
    let s = store(&conn);
    // Deleting a non-existent threshold should not error (DELETE with no match is a no-op)
    s.delete_stock_threshold("nonexistent-id").unwrap();
}

#[test]
fn get_thresholds_for_location_with_none_returns_empty() {
    let conn = fresh();
    let s = store(&conn);
    let loc_id = s
        .create_inventory_location("Empty Loc", "store", "")
        .unwrap();
    let list = s.get_stock_thresholds(Some(&loc_id)).unwrap();
    assert_eq!(list, []);
}

#[test]
fn create_transaction_without_stock_change_preserves_qty() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-d0', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-d0', 's', 'hash', 'S', 'r-d0')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES ('p-d0', 'SKU-D0', 'D0', 100, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-d0', ?1, 40)",
        params![loc_id],
    )
    .unwrap();

    let lines = vec![InventoryTransactionLineInput {
        sku: "SKU-D0".into(),
        product_name: "D0".into(),
        qty: 10,
        delta: 0, // zero delta — no stock change
        barcode_scanned: None,
    }];
    s.create_inventory_transaction(
        crate::inventory_transaction::InventoryTransactionType::StockCount,
        &loc_id,
        "staff-d0",
        "zero delta audit",
        &lines,
    )
    .unwrap();

    // Stock should be unchanged
    let stock: i64 = conn
        .query_row(
            "SELECT COALESCE(qty, 0) FROM stock_summary \
             WHERE item_id = 'p-d0' AND location_id = ?1",
            params![loc_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stock, 40, "zero-delta transaction should not change stock");
}

#[test]
fn start_shift_with_terminal_id_stores_terminal() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-term', 'Role', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         VALUES ('u-term', 'user', 'hash', 'User', 'r-term')",
        [],
    )
    .unwrap();
    let loc_id = s.create_inventory_location("Loc", "store", "").unwrap();

    // Seed a terminal for the FK reference
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active, created_at, updated_at) \
         VALUES ('term-1', 'Terminal 1', 'dev-term', 1, 'now', 'now')",
        [],
    )
    .unwrap();

    let shift = s
        .start_inventory_shift("u-term", &loc_id, Some("term-1"), "with terminal")
        .unwrap();
    assert_eq!(shift.terminal_id.as_deref(), Some("term-1"));
    assert_eq!(shift.notes, "with terminal");
}

#[test]
fn list_locations_returns_in_order_by_name() {
    let conn = fresh();
    let s = store(&conn);
    let _c = s.create_inventory_location("Zebra", "store", "").unwrap();
    let _a = s
        .create_inventory_location("Alpha", "warehouse", "")
        .unwrap();
    let _m = s.create_inventory_location("Mike", "store", "").unwrap();

    let locs = s.list_inventory_locations().unwrap();
    // 2 seeded (canonical default + transit) + 3 new = 5
    assert_eq!(locs.len(), 5);
    // Our custom ones should be ordered: Alpha, Mike, Zebra (among the seeded ones)
    let names: Vec<&str> = locs.iter().map(|l| l.name.as_str()).collect();
    let alpha_pos = names.iter().position(|n| *n == "Alpha").unwrap();
    let mike_pos = names.iter().position(|n| *n == "Mike").unwrap();
    let zebra_pos = names.iter().position(|n| *n == "Zebra").unwrap();
    assert!(alpha_pos < mike_pos, "Alpha should come before Mike");
    assert!(mike_pos < zebra_pos, "Mike should come before Zebra");
}

// ── Warehouse quota enforcement ─────────────────────────────────

#[test]
fn count_warehouse_locations_starts_at_zero() {
    let conn = fresh();
    let s = store(&conn);
    assert_eq!(s.count_warehouse_locations().unwrap(), 0);
}

#[test]
fn count_warehouse_locations_counts_only_warehouses() {
    let conn = fresh();
    let s = store(&conn);
    s.create_inventory_location("Main Store", "store", "")
        .unwrap();
    s.create_inventory_location("WH A", "warehouse", "")
        .unwrap();
    s.create_inventory_location("WH B", "warehouse", "")
        .unwrap();
    s.create_inventory_location("Transit", "transit", "")
        .unwrap();
    assert_eq!(s.count_warehouse_locations().unwrap(), 2);
}

#[test]
fn enforce_warehouse_quota_allows_non_warehouse_types() {
    let conn = fresh();
    let s = store(&conn);
    // Free allows 1 warehouse; store/transit types bypass the check.
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Free, "store")
            .is_ok()
    );
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Free, "transit")
            .is_ok()
    );
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Free, "damaged")
            .is_ok()
    );
}

#[test]
fn enforce_warehouse_quota_blocks_free_at_limit() {
    let conn = fresh();
    let s = store(&conn);
    s.create_inventory_location("WH A", "warehouse", "")
        .unwrap();
    // Free allows 1 warehouse; we have 1 → must be blocked.
    let err = s
        .enforce_warehouse_quota(&SubscriptionTier::Free, "warehouse")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Free with 1 warehouse must be blocked: {err:?}"
    );
}

#[test]
fn enforce_warehouse_quota_blocks_plus_at_zero() {
    let conn = fresh();
    let s = store(&conn);
    // Plus has had no warehouse entitlement since 2026-09-29 (Premium+), so the
    // FIRST warehouse is refused — this test used to fill up to two first.
    let err = s
        .enforce_warehouse_quota(&SubscriptionTier::Plus, "warehouse")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Plus at zero warehouses must be blocked: {err:?}"
    );
    // A legacy tenant that already holds one is OVER the moved cap, not under it.
    s.create_inventory_location("WH A", "warehouse", "")
        .unwrap();
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Plus, "warehouse")
            .is_err()
    );
}

#[test]
fn enforce_warehouse_quota_error_message_includes_tier() {
    let conn = fresh();
    let s = store(&conn);
    s.create_inventory_location("WH A", "warehouse", "")
        .unwrap();
    let err = s
        .enforce_warehouse_quota(&SubscriptionTier::Free, "warehouse")
        .unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("Free"), "message should name the tier: {msg}");
}

#[test]
fn enforce_warehouse_quota_blocks_pro_at_zero() {
    let conn = fresh();
    let s = store(&conn);
    // Pro moved with Plus: the warehouse workspace is Premium+, so Pro is refused
    // at zero and the entitlement test is the PREMIUM one below.
    let err = s
        .enforce_warehouse_quota(&SubscriptionTier::Pro, "warehouse")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Pro at zero warehouses must be blocked: {err:?}"
    );
}

#[test]
fn enforce_warehouse_quota_premium_unlimited() {
    let conn = fresh();
    let s = store(&conn);
    for i in 0..5 {
        s.create_inventory_location(&format!("WH {i}"), "warehouse", "")
            .unwrap();
    }
    // Premium has no warehouse limit — always passes.
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Premium, "warehouse")
            .is_ok()
    );
}

#[test]
fn enforce_warehouse_quota_enterprise_unlimited() {
    let conn = fresh();
    let s = store(&conn);
    for i in 0..10 {
        s.create_inventory_location(&format!("WH {i}"), "warehouse", "")
            .unwrap();
    }
    // Enterprise has no warehouse limit — always passes.
    assert!(
        s.enforce_warehouse_quota(&SubscriptionTier::Enterprise, "warehouse")
            .is_ok()
    );
}

#[test]
fn warehouse_tx_veto_closes_limit_race_and_ignores_other_types() {
    // W7-B: the warehouse door. Two things are pinned: an armed warehouse create
    // OVER the cap is refused in-tx and does not persist; and a NON-warehouse
    // location neither consumes nor honours the arm, because stores are not
    // counted by this dimension — vetoing one would refuse a row the cap never
    // measured. The body explains why the fixture starts over the cap instead of
    // filling up to it.
    let conn = fresh();
    let s = store(&conn);
    let tier = SubscriptionTier::Free;
    let limit = QuotaDimension::Warehouses.limit_for(&tier).unwrap();
    let warehouses = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT COUNT(*) FROM inventory_locations WHERE type = ?1 AND is_active = 1",
            params!["warehouse"],
            |r| r.get(0),
        )
        .unwrap()
    };
    // The warehouse dimension caps at ZERO below Premium since the 2026-09-29
    // ruling, so no tier can "fill up to the cap" and then arm: Premium and
    // Enterprise are unlimited (`None`) and cannot arm at all. The surviving
    // shape is the one that matters in production — a LEGACY tenant whose rows
    // predate the move, already over the cap, meeting an armed downgrade.
    // `create_inventory_location` is tier-blind (only the arm makes the cap live
    // in-tx), so the fixture can build that tenant directly.
    assert_eq!(limit, 0, "no tier below Premium may open a warehouse");
    s.create_inventory_location("WH A", "warehouse", "")
        .unwrap();
    s.create_inventory_location("WH B", "warehouse", "")
        .unwrap();
    let baseline = warehouses(&conn);
    assert!(
        baseline > limit,
        "the fixture is over the moved cap (baseline {baseline}, limit {limit})"
    );
    s.arm_creation_quota(QuotaDimension::Warehouses, tier.clone());
    let err = s
        .create_inventory_location("WH over", "warehouse", "")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "an over-cap warehouse create must be refused in-tx: {err:?}"
    );
    assert_eq!(
        warehouses(&conn),
        baseline,
        "the over-cap warehouse must not persist"
    );
    s.arm_creation_quota(QuotaDimension::Warehouses, tier.clone());
    s.create_inventory_location("Store two", "store", "")
        .unwrap();
    assert_eq!(
        warehouses(&conn),
        baseline,
        "a store row must not move the warehouse count"
    );
}

#[test]
fn a_zero_quantity_line_is_refused_by_name_not_by_the_schema_check() {
    // The schema refuses `qty = 0` with `CHECK (qty > 0)`, which arrives as a bare
    // `CoreError::Db` — unreadable for the operator and unusable for the caller. The
    // guard names the field instead, and does it before the header row is written, so
    // a refused call leaves no half-recorded session.
    let conn = fresh();
    conn.execute(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
         VALUES ('loc-z', 'Zero Store', 'store', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let lines = vec![InventoryTransactionLineInput {
        sku: "SKU-Z".into(),
        product_name: "Zero".into(),
        qty: 0,
        delta: 0,
        barcode_scanned: None,
    }];
    let err = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
            "loc-z",
            "staff-z",
            "",
            &lines,
        )
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "qty");
            assert!(message.contains("positive"), "{message}");
        }
        other => panic!("expected a named validation error, got {other:?}"),
    }
    let sessions: i64 = conn
        .query_row("SELECT count(*) FROM inventory_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sessions, 0, "a refused line writes no session header");
}

#[test]
fn a_back_office_deduction_honours_the_locations_negative_stock_opt_in() {
    // STOCK-ALLOW-NEGATIVE-IGNORED-01. A stock-count/inventory-transaction caller
    // has no terminal, so the old flag read left `allow_negative` false and refused
    // the deduction — while the location's own binding had opted in and the SQL
    // trigger (`20261012`) would have accepted the same write. Back office and
    // terminal now answer the question the same way.
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
         VALUES ('loc-neg', 'Neg Store', 'store', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_types (key, name) VALUES ('retail', 'Retail POS')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name)
         VALUES ('ws-neg', 'retail', 'default', 'Neg Store')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO workspace_inventory_locations
             (id, instance_id, location_id, is_primary, allow_negative_stock, sort_order)
         VALUES ('b-neg', 'ws-neg', 'loc-neg', 0, 1, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('r-neg', 'admin', '[\"stock:write\"]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-neg', 'neg', 'hash', 'Neg Staff', 'r-neg')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
         VALUES ('p-neg', 'SKU-NEG', 'Neg', 1000, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-neg', 'loc-neg', 10)",
        [],
    )
    .unwrap();

    let lines = vec![InventoryTransactionLineInput {
        sku: "SKU-NEG".into(),
        product_name: "Neg".into(),
        qty: 15,
        delta: -15,
        barcode_scanned: None,
    }];
    s.create_inventory_transaction(
        crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
        "loc-neg",
        "staff-neg",
        "oversell by back office",
        &lines,
    )
    .unwrap();

    let qty: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'p-neg' AND location_id = 'loc-neg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        qty, -5,
        "the opted-in location may go below zero from back office"
    );
}

#[test]
fn a_back_office_deduction_still_refuses_a_location_with_no_opt_in() {
    // The counterpart of the opt-in test: aligning Layer 1 with the trigger predicate
    // must NOT open every location. A location with no binding has no opt-out to
    // violate, so it stays strict (the trigger's own rule).
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
         VALUES ('loc-plain', 'Plain', 'store', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('r-plain', 'admin', '[\"stock:write\"]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('staff-plain', 'plain', 'hash', 'Plain', 'r-plain')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
         VALUES ('p-plain', 'SKU-PLAIN', 'Plain', 1000, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('p-plain', 'loc-plain', 10)",
        [],
    )
    .unwrap();
    let lines = vec![InventoryTransactionLineInput {
        sku: "SKU-PLAIN".into(),
        product_name: "Plain".into(),
        qty: 15,
        delta: -15,
        barcode_scanned: None,
    }];
    let err = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
            "loc-plain",
            "staff-plain",
            "",
            &lines,
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::InsufficientStockAtLocation { .. }),
        "expected the stock guard, got {err:?}"
    );
    let sessions: i64 = conn
        .query_row("SELECT count(*) FROM inventory_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(sessions, 0, "the refused session rolls back its header");
}

/// The threshold door takes the quantity that decides when the shop reorders,
/// and the schema already refuses a negative one (`CHECK (threshold >= 0)`,
/// `20260813_init.sql:752`) — but it refuses it as
/// `Db(SqliteFailure { ConstraintViolation, 275 })`, so a slipped digit in the
/// threshold field reaches the operator as an internal database error naming a
/// SQL constraint. The other quantity doors answer a bad value with a field-named
/// `Validation` at entry (`stock_transfers.rs` `qty`, `sales_checkout.rs`
/// line quantity); this one must too.
#[test]
fn set_stock_threshold_refuses_a_negative_threshold() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('p-neg', 'SKU-N', 'Neg', 100, 'USD')",
        [],
    )
    .unwrap();

    for bad in [-1, -25] {
        let err = s
            .set_stock_threshold("p-neg", None, bad, true)
            .expect_err("negative threshold refused");
        match err {
            CoreError::Validation { field, .. } => {
                assert_eq!(field, "threshold", "threshold {bad}");
            }
            other => {
                panic!("threshold {bad}: expected Validation{{field: threshold}}, got {other:?}")
            }
        }
    }

    // Nothing was written, global or per-location.
    assert_eq!(s.get_stock_thresholds(None).unwrap(), []);
}

#[test]
fn start_shift_with_a_stale_location_id_is_a_named_refusal() {
    // INV-SHIFT-STALE-LOCATION-01. `start_inventory_shift` takes `location_id`
    // from the caller (bridge `crates/kasirmu-bridge/src/inventory.rs:403`
    // passes it straight to the core INSERT), and `inventory_shifts.location_id`
    // references `inventory_locations(id)` — so a location deleted in another
    // session left the operator facing `CoreError::Db("FOREIGN KEY constraint
    // failed")` from a registered IPC command, naming neither the field nor the
    // fix. The user_id arm beside it stays a raw `Db`: the bridge revalidates
    // the session account before this call, so it is not reachable with a stale
    // id, and a data fault is not a caller error.
    let conn = fresh();
    let s = store(&conn);
    let valid = s.create_inventory_location("Front", "store", "").unwrap();
    // A user must exist so the ONLY failing reference is the location.
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-inv', 'Inventory', '', '[]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id)
             VALUES ('u-inv', 'inv', 'hash', 'Inv', 'r-inv');",
    )
    .unwrap();
    let _ = valid;

    match s.start_inventory_shift("u-inv", "no-such-location", None, "") {
        Ok(shift) => panic!("a nonexistent location must not open a shift: {shift:?}"),
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "location_id");
            assert!(
                message.contains("no-such-location"),
                "the refusal must name the id that failed: {message}"
            );
        }
        Err(other) => panic!("expected a named refusal, got {other:?}"),
    }
}

// ── Wave-2: location/shift/transaction/threshold refusals and atomicity ──

fn wave2_seed_staff(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-wave2', 'Wave2', '', '[]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id)
             VALUES ('staff-wave2', 'wave2', 'hash', 'Wave2', 'r-wave2');",
    )
    .unwrap();
}

fn wave2_seed_product(conn: &Connection, loc_id: &str, qty: i64) {
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
         VALUES ('prod-wave2', 'WAVE2-SKU', 'Wave2 Item', 500, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES ('prod-wave2', ?1, ?2)",
        params![loc_id, qty],
    )
    .unwrap();
}

fn wave2_stock(conn: &Connection, loc_id: &str) -> i64 {
    conn.query_row(
        "SELECT qty FROM stock_summary WHERE item_id = 'prod-wave2' AND location_id = ?1",
        params![loc_id],
        |r| r.get(0),
    )
    .unwrap()
}

fn wave2_line(sku: &str, qty: i64, delta: i64) -> InventoryTransactionLineInput {
    InventoryTransactionLineInput {
        sku: sku.into(),
        product_name: sku.into(),
        qty,
        delta,
        barcode_scanned: None,
    }
}

/// Renaming a location onto another active location's name is a named
/// Conflict (the update twin of the create rule), and a failing update
/// leaves the stored row exactly as it was.
#[test]
fn renaming_a_location_onto_an_existing_name_conflicts() {
    let conn = fresh();
    let s = store(&conn);
    let _a = s
        .create_inventory_location("Alpha Room", "store", "")
        .unwrap();
    let b = s
        .create_inventory_location("Beta Room", "store", "")
        .unwrap();

    match s
        .update_inventory_location(&b, "Alpha Room", "store", "")
        .unwrap_err()
    {
        CoreError::Conflict { entity, field } => {
            assert_eq!(entity, "inventory_location");
            assert_eq!(field, "name");
        }
        other => panic!("expected Conflict on name, got {other:?}"),
    }
    let name: String = conn
        .query_row(
            "SELECT name FROM inventory_locations WHERE id = ?1",
            params![b],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Beta Room", "a refused rename keeps the old name");

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_location_update BEFORE UPDATE ON inventory_locations
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        s.update_inventory_location(&b, "Beta Room 2", "store", "")
            .unwrap_err(),
        CoreError::Db(_)
    ));
    // Deactivation's final write failing likewise leaves the location active.
    assert!(matches!(
        s.deactivate_inventory_location(&b).unwrap_err(),
        CoreError::Db(_)
    ));
    let active: i64 = conn
        .query_row(
            "SELECT is_active FROM inventory_locations WHERE id = ?1",
            params![b],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(active, 1, "a failed deactivation must not half-apply");
}

/// Deactivation checks fail as Db — never as a pass — when the balance
/// table, the transfer table, or the stored active flag is unreadable.
#[test]
fn deactivate_check_failures_are_db_not_a_pass() {
    // Unreadable active flag.
    let conn = fresh();
    let s = store(&conn);
    let loc = s
        .create_inventory_location("Blob Room", "store", "")
        .unwrap();
    // Boolean B CHECK refuses planting the BLOB flag; bypass it to
    // prove deactivation still fails as Db on the unreadable value.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "UPDATE inventory_locations SET is_active = x'00ff' WHERE id = ?1",
        params![loc],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    assert!(matches!(
        s.deactivate_inventory_location(&loc).unwrap_err(),
        CoreError::Db(_)
    ));

    // Balance check cannot run.
    let conn = fresh();
    let s = store(&conn);
    let loc = s
        .create_inventory_location("Balance Room", "store", "")
        .unwrap();
    conn.execute_batch("DROP TABLE stock_summary;").unwrap();
    assert!(matches!(
        s.deactivate_inventory_location(&loc).unwrap_err(),
        CoreError::Db(_)
    ));

    // Pending-transfer check cannot run.
    let conn = fresh();
    let s = store(&conn);
    let loc = s
        .create_inventory_location("Transfer Room", "store", "")
        .unwrap();
    conn.execute_batch("DROP TABLE stock_transfers;").unwrap();
    assert!(matches!(
        s.deactivate_inventory_location(&loc).unwrap_err(),
        CoreError::Db(_)
    ));
    let active: i64 = conn
        .query_row(
            "SELECT is_active FROM inventory_locations WHERE id = ?1",
            params![loc],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        active, 1,
        "the location stays active when a check cannot run"
    );
}

/// Replacing workspace bindings is atomic: a binding set containing a
/// bogus location rolls back the delete of the previous bindings, and
/// caller-supplied binding ids are preserved as given.
#[test]
fn workspace_binding_replace_is_atomic_and_preserves_ids() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute_batch(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS');
         INSERT INTO workspace_instances (id, type_key, location_id, name)
             VALUES ('ws-wave2', 'retail', 'default', 'Wave2 POS');",
    )
    .unwrap();
    let loc_a = s.create_inventory_location("Bind A", "store", "").unwrap();
    let loc_b = s.create_inventory_location("Bind B", "store", "").unwrap();
    let binding = |id: &str, location_id: &str, sort_order: i64| WorkspaceInventoryLocation {
        id: id.into(),
        instance_id: "ws-wave2".into(),
        location_id: location_id.into(),
        is_primary: sort_order == 0,
        allow_negative_stock: false,
        sort_order,
    };

    s.set_workspace_inventory_locations("ws-wave2", &[binding("bind-1", &loc_a, 0)])
        .unwrap();
    let stored = s.get_workspace_inventory_locations("ws-wave2").unwrap();
    assert_eq!(
        stored[0].id, "bind-1",
        "a supplied binding id is kept, not regenerated"
    );

    let err = s
        .set_workspace_inventory_locations(
            "ws-wave2",
            &[binding("", &loc_b, 0), binding("", "no-such-location", 1)],
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    let stored = s.get_workspace_inventory_locations("ws-wave2").unwrap();
    assert_eq!(
        stored.len(),
        1,
        "the previous bindings must survive a failed replace"
    );
    assert_eq!(stored[0].id, "bind-1");
    assert_eq!(stored[0].location_id, loc_a);

    conn.execute_batch("DROP TABLE workspace_inventory_locations;")
        .unwrap();
    assert!(matches!(
        s.set_workspace_inventory_locations("ws-wave2", &[binding("", &loc_a, 0)])
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.get_workspace_inventory_locations("ws-wave2").unwrap_err(),
        CoreError::Db(_)
    ));
}

/// Shift doors fail as Db when their reads/writes cannot run, and a
/// failed end-of-shift leaves the shift active.
#[test]
fn shift_failures_are_db_and_leave_the_shift_active() {
    let conn = fresh();
    let s = store(&conn);
    wave2_seed_staff(&conn);
    let loc = s
        .create_inventory_location("Shift Room", "store", "")
        .unwrap();
    let shift = s
        .start_inventory_shift("staff-wave2", &loc, None, "")
        .unwrap();

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_shift_update BEFORE UPDATE ON inventory_shifts
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        s.end_inventory_shift(&shift.id).unwrap_err(),
        CoreError::Db(_)
    ));
    assert_eq!(
        s.get_active_inventory_shift("staff-wave2")
            .unwrap()
            .unwrap()
            .id,
        shift.id,
        "a failed end must not close the shift"
    );
    conn.execute_batch("DROP TRIGGER wave2_fail_shift_update;")
        .unwrap();

    // An unreadable stored column fails the active-shift read as Db
    // (the row still matches status = 'active', so this is the mapper).
    conn.execute(
        "UPDATE inventory_shifts SET notes = x'00ff' WHERE id = ?1",
        params![shift.id],
    )
    .unwrap();
    assert!(matches!(
        s.get_active_inventory_shift("staff-wave2").unwrap_err(),
        CoreError::Db(_)
    ));

    conn.execute_batch("DROP TABLE inventory_shifts;").unwrap();
    assert!(matches!(
        s.list_inventory_shifts().unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.start_inventory_shift("staff-wave2", &loc, None, "")
            .unwrap_err(),
        CoreError::Db(_)
    ));

    // The location-existence check failing is Db, not a named refusal:
    // the location may well exist, the store simply cannot tell.
    let conn = fresh();
    let s = store(&conn);
    wave2_seed_staff(&conn);
    let loc = s
        .create_inventory_location("Gone Room", "store", "")
        .unwrap();
    conn.execute_batch("DROP TABLE inventory_locations;")
        .unwrap();
    assert!(matches!(
        s.start_inventory_shift("staff-wave2", &loc, None, "")
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.count_warehouse_locations().unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.list_inventory_locations().unwrap_err(),
        CoreError::Db(_)
    ));
}

/// An inventory transaction is atomic across header, lines, and stock:
/// a bad staff reference, a failing line insert, and an unknown SKU on
/// a later line each leave no header and unmoved stock.
#[test]
fn inventory_transaction_failures_roll_back_header_lines_and_stock() {
    let conn = fresh();
    let s = store(&conn);
    wave2_seed_staff(&conn);
    let loc = s
        .create_inventory_location("Txn Room", "store", "")
        .unwrap();
    wave2_seed_product(&conn, &loc, 50);
    let create = |staff: &str, lines: &[InventoryTransactionLineInput]| {
        s.create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::ManualAdjustment,
            &loc,
            staff,
            "wave2",
            lines,
        )
    };

    let err = create("no-such-staff", &[wave2_line("WAVE2-SKU", 10, 10)]).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(s.list_inventory_transactions().unwrap(), Vec::new());
    assert_eq!(wave2_stock(&conn, &loc), 50);

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_txn_line BEFORE INSERT ON inventory_transaction_lines
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    let err = create("staff-wave2", &[wave2_line("WAVE2-SKU", 10, 10)]).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert!(
        s.list_inventory_transactions().unwrap().is_empty(),
        "the header rolls back with its lines"
    );
    assert_eq!(wave2_stock(&conn, &loc), 50);
    conn.execute_batch("DROP TRIGGER wave2_fail_txn_line;")
        .unwrap();

    // First line would credit +10; the second names an unknown SKU, so
    // the credit must roll back with the header.
    let err = create(
        "staff-wave2",
        &[wave2_line("WAVE2-SKU", 10, 10), wave2_line("NO-SKU", 1, 1)],
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::NotFound {
                entity: "product",
                ..
            }
        ),
        "got {err:?}"
    );
    assert_eq!(s.list_inventory_transactions().unwrap(), Vec::new());
    assert_eq!(
        wave2_stock(&conn, &loc),
        50,
        "the first line's credit must roll back"
    );
}

/// The shift-window list mapper honours the same fail-loudly contract
/// for an unknown stored type as the other two transaction mappers,
/// and a missing table is Db on both list doors.
#[test]
fn unknown_transaction_type_fails_the_shift_list_read() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute_batch(
        "DROP TABLE inventory_transactions;
         CREATE TABLE inventory_transactions (
             id TEXT PRIMARY KEY,
             type TEXT NOT NULL,
             location_id TEXT NOT NULL,
             staff_id TEXT NOT NULL,
             transfer_id TEXT,
             purchase_order_id TEXT,
             notes TEXT NOT NULL DEFAULT '',
             created_at TEXT NOT NULL DEFAULT '2026-01-01T00:00:00.000Z',
             inventory_shift_id TEXT
         );
         INSERT INTO inventory_transactions (id, type, location_id, staff_id, notes)
             VALUES ('tx-future', 'layaway-hold', 'loc-x', 'staff-x', '');",
    )
    .unwrap();
    assert!(
        matches!(
            s.list_inventory_transactions_for_shift("staff-x", "loc-x", "2025-01-01")
                .unwrap_err(),
            CoreError::Db(_)
        ),
        "an unknown type must not be relabelled in the shift list"
    );

    conn.execute_batch("DROP TABLE inventory_transactions;")
        .unwrap();
    assert!(matches!(
        s.list_inventory_transactions().unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.list_inventory_transactions_for_shift("staff-x", "loc-x", "2025-01-01")
            .unwrap_err(),
        CoreError::Db(_)
    ));
}

/// Fetching a transaction whose lines cannot be read is Db, not a
/// header with silently empty lines.
#[test]
fn get_transaction_with_unreadable_lines_is_db() {
    let conn = fresh();
    let s = store(&conn);
    wave2_seed_staff(&conn);
    let loc = s
        .create_inventory_location("Detail Room", "store", "")
        .unwrap();
    wave2_seed_product(&conn, &loc, 50);
    let tx_id = s
        .create_inventory_transaction(
            crate::inventory_transaction::InventoryTransactionType::StockCount,
            &loc,
            "staff-wave2",
            "wave2",
            &[wave2_line("WAVE2-SKU", 50, 0)],
        )
        .unwrap();

    conn.execute_batch("DROP TABLE inventory_transaction_lines;")
        .unwrap();
    assert!(matches!(
        s.get_inventory_transaction(&tx_id).unwrap_err(),
        CoreError::Db(_)
    ));
}

/// Threshold upserts update in place per location, failing writes keep
/// the prior threshold, and a missing table is Db on every door —
/// including both the per-location and global arms.
#[test]
fn threshold_upsert_and_failures_keep_prior_state() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) VALUES ('p-wave2', 'SKU-W2', 'Wave2', 100, 'USD')",
        [],
    )
    .unwrap();
    let loc = s
        .create_inventory_location("Threshold Room", "store", "")
        .unwrap();

    s.set_stock_threshold("p-wave2", Some(&loc), 10, true)
        .unwrap();
    s.set_stock_threshold("p-wave2", Some(&loc), 20, false)
        .unwrap();
    let list = s.get_stock_thresholds(Some(&loc)).unwrap();
    assert_eq!(
        list.len(),
        1,
        "a per-location upsert updates, never duplicates"
    );
    assert_eq!(list[0].threshold, 20);
    assert!(!list[0].enabled);

    conn.execute_batch(
        "CREATE TRIGGER wave2_fail_threshold_update BEFORE UPDATE ON stock_thresholds
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;
         CREATE TRIGGER wave2_fail_threshold_insert BEFORE INSERT ON stock_thresholds
         BEGIN SELECT RAISE(ABORT, 'wave2'); END;",
    )
    .unwrap();
    assert!(matches!(
        s.set_stock_threshold("p-wave2", Some(&loc), 99, true)
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.set_stock_threshold("p-wave2", None, 99, true)
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert_eq!(s.get_stock_thresholds(Some(&loc)).unwrap()[0].threshold, 20);
    assert!(
        s.get_stock_thresholds(None).unwrap().is_empty(),
        "no global row may survive a failed insert"
    );

    conn.execute_batch("DROP TABLE stock_thresholds;").unwrap();
    assert!(matches!(
        s.set_stock_threshold("p-wave2", Some(&loc), 1, true)
            .unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.set_stock_threshold("p-wave2", None, 1, true).unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.get_stock_thresholds(Some(&loc)).unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.get_stock_thresholds(None).unwrap_err(),
        CoreError::Db(_)
    ));
    assert!(matches!(
        s.delete_stock_threshold("any").unwrap_err(),
        CoreError::Db(_)
    ));
}

/// Replacing workspace bindings validates every identity — the
/// instance, each location, and each supplied binding id — BEFORE the
/// delete, so a padded or control spelling anywhere in the request
/// refuses as Validation and the prior bindings survive untouched. An
/// empty binding id is the one exception: it still mints.
#[test]
fn set_workspace_inventory_locations_refuses_inexact_identities_and_keeps_bindings() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute_batch(
        "INSERT OR IGNORE INTO workspace_types (key, name) VALUES ('retail', 'Retail POS');
         INSERT INTO workspace_instances (id, type_key, location_id, name)
             VALUES ('ws-id', 'retail', 'default', 'Identity POS');",
    )
    .unwrap();
    let loc_a = s
        .create_inventory_location("Id Loc A", "store", "")
        .unwrap();
    let loc_b = s
        .create_inventory_location("Id Loc B", "store", "")
        .unwrap();
    let binding = |id: &str, location_id: &str, sort_order: i64| WorkspaceInventoryLocation {
        id: id.into(),
        instance_id: "ws-id".into(),
        location_id: location_id.into(),
        is_primary: sort_order == 0,
        allow_negative_stock: false,
        sort_order,
    };

    s.set_workspace_inventory_locations("ws-id", &[binding("bind-1", &loc_a, 0)])
        .unwrap();
    let snapshot = |s: &Store<'_>| -> Vec<(String, String, bool, i64)> {
        s.get_workspace_inventory_locations("ws-id")
            .unwrap()
            .into_iter()
            .map(|b| (b.id, b.location_id, b.is_primary, b.sort_order))
            .collect()
    };
    let before = snapshot(&s);
    assert_eq!(before, vec![("bind-1".to_string(), loc_a.clone(), true, 0)]);

    // (expected field, instance_id, bindings). The bad location sits
    // second in its list: validating only up to the delete, or only
    // the first entry, would already have replaced the bindings by
    // the time it was seen.
    let padded_loc = format!(" {loc_a} ");
    let control_loc = format!("{loc_a}\u{7}");
    let cases: Vec<(&str, &str, Vec<WorkspaceInventoryLocation>)> = vec![
        ("instance_id", " ws-id ", vec![binding("", &loc_b, 0)]),
        ("instance_id", "ws-id\u{7}", vec![binding("", &loc_b, 0)]),
        ("instance_id", "", vec![binding("", &loc_b, 0)]),
        (
            "location_id",
            "ws-id",
            vec![binding("", &loc_b, 0), binding("", &padded_loc, 1)],
        ),
        ("location_id", "ws-id", vec![binding("", &control_loc, 0)]),
        ("location_id", "ws-id", vec![binding("", "", 0)]),
        ("id", "ws-id", vec![binding(" bind-2 ", &loc_b, 0)]),
        ("id", "ws-id", vec![binding("bind\u{7}2", &loc_b, 0)]),
        ("id", "ws-id", vec![binding("   ", &loc_b, 0)]),
    ];
    for (field, instance_id, bindings) in &cases {
        match s.set_workspace_inventory_locations(instance_id, bindings) {
            Err(CoreError::Validation { field: got, .. }) => {
                assert_eq!(got, *field, "refusal must name the {field} field");
            }
            other => panic!("inexact {field} must refuse as Validation, got {other:?}"),
        }
        assert_eq!(
            snapshot(&s),
            before,
            "refused replacement ({field}) must keep prior bindings"
        );
    }

    // Empty binding id still mints a fresh one.
    s.set_workspace_inventory_locations("ws-id", &[binding("", &loc_b, 0)])
        .unwrap();
    let after = snapshot(&s);
    assert_eq!(after.len(), 1);
    assert!(!after[0].0.is_empty(), "empty binding id must mint");
    assert_eq!(after[0].1, loc_b);
}

/// Stored location `is_active` outside {0, 1} (CHECKed 20261229): list
/// projected it inactive (`== 1`, like quota/name-unique) while
/// deactivate treated it as active (only `== 0` refused). Both doors
/// must refuse the corrupt value instead of disagreeing.
#[test]
fn non_boolean_location_is_active_refuses_on_list_and_deactivate() {
    let conn = fresh();
    let s = store(&conn);
    let id = s
        .create_inventory_location("Back Room", "store", "")
        .unwrap();
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute(
            "UPDATE inventory_locations SET is_active = ?1 WHERE id = ?2",
            rusqlite::params![bad, id],
        )
        .unwrap();
        for err in [
            s.list_inventory_locations().unwrap_err(),
            s.deactivate_inventory_location(&id).unwrap_err(),
        ] {
            assert!(
                matches!(&err, CoreError::Validation { field, .. } if *field == "is_active"),
                "stored is_active={bad} must refuse, got {err:?}"
            );
        }
        let stored: i64 = conn
            .query_row(
                "SELECT is_active FROM inventory_locations WHERE id = ?1",
                rusqlite::params![id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, bad, "refused deactivate must not rewrite the row");
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    conn.execute(
        "UPDATE inventory_locations SET is_active = 1 WHERE id = ?1",
        rusqlite::params![id],
    )
    .unwrap();
    assert!(
        s.list_inventory_locations()
            .unwrap()
            .iter()
            .any(|l| l.id == id && l.is_active)
    );
    s.deactivate_inventory_location(&id).unwrap();
    assert!(
        s.list_inventory_locations()
            .unwrap()
            .iter()
            .any(|l| l.id == id && !l.is_active)
    );
}

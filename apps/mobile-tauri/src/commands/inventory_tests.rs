//! Tablet inventory shim tests — the twenty-four doors of `inventory.rs`.
//!
//! `inventory.rs` is generated from `scripts/shell-shims/manifest.json`; every
//! body is a one-line delegation to `kasirmu_bridge::inventory`. The bridge is
//! well covered by its own suite, but no test ever entered the shell surface, so
//! the module measured 0 / 356 lines on BOTH shells. These cases drive the REAL
//! a mock Tauri app against a provisioned store, so the wiring each shim exists
//! for (session token, permission gate, store scope, argument order) is exercised
//! rather than assumed. The tablet twin is the same generated module, so this
//! file is the desktop suite ported: same doors, same fixture shape.
//!
//! Four cases, grouped by the flow a cashier or stock clerk actually walks:
//! locations and workspace bindings, the inventory-shift lifecycle, the
//! transaction log, and finally thresholds, alerts and the two sale doors.
//! Every assertion is on behaviour the bridge decided through the shell — a
//! refusal names the door that refused.

use super::*;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const INVENTORY_TOKEN: &str = "tok-inventory-shim";
const STORE: &str = "store-a";
const PRODUCT: &str = "p-inv";
const SKU: &str = "SKU-INV";

/// A provisioned global db plus one provisioned store db, and a session whose
/// role holds all three permissions the inventory doors gate on.
fn inventory_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-inventory', 'Inventory', 'Every inventory door',
                   '["inventory:view","inventory:locations_manage","sales:process"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-inventory', 'inventory', 'hash-not-a-real-pin', 'Inventory',
                   'role-inventory', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        Store::new(&db).seed_default_roles().unwrap();
        db.execute_batch(
            r#"INSERT INTO products (id, sku, name, price_minor, currency)
               VALUES ('p-inv', 'SKU-INV', 'Widget', 1000, 'IDR');
               INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
               VALUES ('user-inventory', 'inventory', 'hash', 'Inventory', 'role-owner', 1,
                       '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
               INSERT INTO terminals (id, name, device_id, is_active, created_at, updated_at)
               VALUES ('terminal-1', 'Front Counter', 'dev-1', 1,
                       '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
        )
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        INVENTORY_TOKEN.into(),
        SessionContext::new(
            "user-inventory".into(),
            "role-inventory".into(),
            "terminal-1".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn line(sku: &str, qty: i64, delta: i64) -> InventoryTransactionLineInput {
    InventoryTransactionLineInput {
        sku: sku.into(),
        product_name: "Widget".into(),
        qty,
        delta,
        barcode_scanned: None,
    }
}

#[tokio::test]
async fn location_and_binding_shims_delegate() {
    let (state, _temp_dir) = inventory_state();
    let app = mock_app(state);
    let t = INVENTORY_TOKEN.to_string();

    let depot = ok(
        "create_inventory_location",
        create_inventory_location(
            t.clone(),
            "Round Depot".into(),
            "store".into(),
            "opened by the shim test".into(),
            app.state(),
        )
        .await,
    );
    let all = ok(
        "list_inventory_locations",
        list_inventory_locations(t.clone(), app.state()).await,
    );
    assert!(
        all.iter().any(|location| location.id == depot),
        "the freshly created location must be in the list: {all:?}"
    );

    ok(
        "update_inventory_location",
        update_inventory_location(
            t.clone(),
            depot.clone(),
            "Round Depot II".into(),
            "store".into(),
            "renamed".into(),
            app.state(),
        )
        .await,
    );

    let binding = WorkspaceInventoryLocation {
        id: String::default(),
        instance_id: "default-store-pos".into(),
        location_id: depot.clone(),
        is_primary: true,
        allow_negative_stock: false,
        sort_order: 0,
    };
    ok(
        "set_workspace_inventory_locations",
        set_workspace_inventory_locations(
            t.clone(),
            "default-store-pos".into(),
            vec![binding],
            app.state(),
        )
        .await,
    );
    let bound = ok(
        "get_workspace_inventory_locations",
        get_workspace_inventory_locations(t.clone(), "default-store-pos".into(), app.state()).await,
    );
    assert_eq!(bound.len(), 1, "one binding was written: {bound:?}");
    assert_eq!(bound[0].location_id, depot);

    let _ = ok(
        "get_workspace_locations_scoped",
        get_workspace_locations_scoped(
            t.clone(),
            "default-store-pos".into(),
            "store-pos".into(),
            app.state(),
        )
        .await,
    );
    ok(
        "invalidate_location_cache_scoped",
        invalidate_location_cache_scoped(t.clone(), app.state()).await,
    );

    let spare = ok(
        "create_inventory_location (spare)",
        create_inventory_location(
            t.clone(),
            "Round Spare".into(),
            "store".into(),
            String::default(),
            app.state(),
        )
        .await,
    );
    ok(
        "deactivate_inventory_location",
        deactivate_inventory_location(t.clone(), spare.clone(), app.state()).await,
    );
    assert!(
        deactivate_inventory_location(t, spare, app.state())
            .await
            .is_err(),
        "deactivating twice must refuse"
    );
}

#[tokio::test]
async fn inventory_shift_lifecycle_shims_delegate() {
    let (state, _temp_dir) = inventory_state();
    let app = mock_app(state);
    let t = INVENTORY_TOKEN.to_string();

    let location = ok(
        "create_inventory_location",
        create_inventory_location(
            t.clone(),
            "Shift Room".into(),
            "store".into(),
            String::default(),
            app.state(),
        )
        .await,
    );
    let shift = ok(
        "start_inventory_shift",
        start_inventory_shift(t.clone(), location.clone(), "recount".into(), app.state()).await,
    );
    let active = ok(
        "get_active_inventory_shift",
        get_active_inventory_shift(t.clone(), app.state()).await,
    );
    assert_eq!(
        active.as_ref().map(|open| open.id.clone()),
        Some(shift.id.clone()),
        "the shift that was just started must be the active one"
    );
    let history = ok(
        "list_inventory_shifts",
        list_inventory_shifts(t.clone(), app.state()).await,
    );
    assert!(
        history.iter().any(|row| row.id == shift.id),
        "the active shift must appear in the history: {history:?}"
    );

    ok(
        "end_inventory_shift",
        end_inventory_shift(t.clone(), shift.id.clone(), app.state()).await,
    );
    let closed = ok(
        "get_active_inventory_shift (after end)",
        get_active_inventory_shift(t.clone(), app.state()).await,
    );
    assert!(closed.is_none(), "no shift may stay active after end");
    assert!(
        end_inventory_shift(t, shift.id, app.state()).await.is_err(),
        "ending a shift twice must refuse"
    );
}

#[tokio::test]
async fn transaction_shims_delegate() {
    let (state, _temp_dir) = inventory_state();
    let app = mock_app(state);
    let t = INVENTORY_TOKEN.to_string();

    let location = ok(
        "create_inventory_location",
        create_inventory_location(
            t.clone(),
            "Tx Room".into(),
            "store".into(),
            String::default(),
            app.state(),
        )
        .await,
    );
    let tx = ok(
        "create_inventory_transaction",
        create_inventory_transaction(
            t.clone(),
            "manual-adjustment".into(),
            location.clone(),
            "recount".into(),
            vec![line(SKU, 4, 0)],
            app.state(),
        )
        .await,
    );
    let listed = ok(
        "list_inventory_transactions",
        list_inventory_transactions(t.clone(), app.state()).await,
    );
    assert!(
        listed.iter().any(|row| row.id.to_string() == tx),
        "the new transaction must be listed: {listed:?}"
    );
    let for_shift = ok(
        "list_inventory_transactions_for_shift",
        list_inventory_transactions_for_shift(
            t.clone(),
            location.clone(),
            "2026-01-01".into(),
            app.state(),
        )
        .await,
    );
    assert!(
        for_shift.iter().any(|row| row.id.to_string() == tx),
        "the window filter must include a transaction recorded today: {for_shift:?}"
    );

    let detail = ok(
        "get_inventory_transaction",
        get_inventory_transaction(t.clone(), tx.clone(), app.state()).await,
    );
    let (transaction, lines) = detail.expect("the transaction that was just created must exist");
    assert_eq!(transaction.id.to_string(), tx);
    assert_eq!(lines.len(), 1, "one line was written: {lines:?}");
    assert_eq!(lines[0].sku, SKU);

    let ghost = ok(
        "get_inventory_transaction (ghost)",
        get_inventory_transaction(t, "tx-ghost".into(), app.state()).await,
    );
    assert!(
        ghost.is_none(),
        "an unknown id must answer None, not refuse"
    );
}

#[tokio::test]
async fn threshold_alert_and_sale_shims_delegate() {
    let (state, _temp_dir) = inventory_state();
    let t = INVENTORY_TOKEN.to_string();
    let app = mock_app(state);

    let location = ok(
        "create_inventory_location",
        create_inventory_location(
            t.clone(),
            "Alert Room".into(),
            "store".into(),
            String::default(),
            app.state(),
        )
        .await,
    );
    ok(
        "set_stock_threshold",
        set_stock_threshold(
            t.clone(),
            PRODUCT.into(),
            Some(location.clone()),
            5,
            true,
            app.state(),
        )
        .await,
    );
    let thresholds = ok(
        "get_stock_thresholds",
        get_stock_thresholds(t.clone(), Some(location.clone()), app.state()).await,
    );
    let threshold = thresholds
        .iter()
        .find(|row| row.product_id == PRODUCT)
        .expect("the threshold that was just set must read back");
    ok(
        "delete_stock_threshold",
        delete_stock_threshold(t.clone(), threshold.id.clone(), app.state()).await,
    );

    let _ = ok(
        "get_low_stock_alerts_at_location_scoped",
        get_low_stock_alerts_at_location_scoped(t.clone(), location.clone(), 10, app.state()).await,
    );
    let _ = ok(
        "active_stock_alerts_scoped",
        active_stock_alerts_scoped(t.clone(), location.clone(), app.state()).await,
    );
    assert!(
        acknowledge_stock_alert_scoped(t.clone(), "alert-ghost".into(), app.state())
            .await
            .is_err(),
        "acknowledging an unknown alert must refuse"
    );

    // The two sale doors act on rows the checkout flow writes: seed one
    // pending sale to complete and one to void with a deduction to restore.
    {
        let store_conn = app
            .state::<AppState>()
            .db_manager
            .open_store(STORE)
            .unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(&format!(
            "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
             VALUES ('{PRODUCT}', '{location}', 3, '2026-07-31T00:00:00.000Z');
             INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
             VALUES ('sale-shim-p1', 'pending', 2500, 'IDR', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                    ('sale-shim-void', 'pending', 2000, 'IDR', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');"
        ))
        .unwrap();
        let deduction = "{\"lines\":[{\"sku\":\"".to_string()
            + SKU
            + "\",\"deductions\":[{\"location_id\":\""
            + &location
            + "\",\"qty\":2}]}]}";
        db.execute(
            "UPDATE sales SET deduction_locations = ?1 WHERE id = 'sale-shim-void'",
            rusqlite::params![deduction],
        )
        .unwrap();
    }

    ok(
        "finalize_sale",
        finalize_sale(t.clone(), "sale-shim-p1".into(), app.state()).await,
    );
    let sale_status = |id: &str| -> Option<String> {
        let store_conn = app
            .state::<AppState>()
            .db_manager
            .open_store(STORE)
            .unwrap();
        let db = store_conn.lock().unwrap();
        db.query_row("SELECT status FROM sales WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .ok()
    };
    assert_eq!(
        sale_status("sale-shim-p1").as_deref(),
        Some("completed"),
        "finalize moves a pending sale to completed"
    );
    // Finalize is the documented idempotent no-op: a retry and a ghost both
    // answer Ok and change nothing (contrast void, which names the sale).
    ok(
        "finalize_sale (retry)",
        finalize_sale(t.clone(), "sale-shim-p1".into(), app.state()).await,
    );
    ok(
        "finalize_sale (ghost)",
        finalize_sale(t.clone(), "sale-shim-ghost".into(), app.state()).await,
    );
    assert_eq!(sale_status("sale-shim-p1").as_deref(), Some("completed"));
    assert!(
        sale_status("sale-shim-ghost").is_none(),
        "a ghost finalize must not create a row"
    );

    ok(
        "void_pending_sale",
        void_pending_sale(t.clone(), "sale-shim-void".into(), app.state()).await,
    );
    {
        let store_conn = app
            .state::<AppState>()
            .db_manager
            .open_store(STORE)
            .unwrap();
        let db = store_conn.lock().unwrap();
        let qty: i64 = db
            .query_row(
                "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
                rusqlite::params![PRODUCT, location],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(qty, 5, "void must restore the 2 units the sale deducted");
    }
    assert!(
        void_pending_sale(t, "sale-shim-void".into(), app.state())
            .await
            .is_err(),
        "voiding an already voided sale must refuse"
    );
}

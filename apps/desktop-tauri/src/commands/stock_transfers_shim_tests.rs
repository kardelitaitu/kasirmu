//! Stock-transfer shim tests — the ten doors in the generated stock_transfers module.
//!
//! The bridge suite (crates/kasirmu-bridge/src/stock_transfers_tests.rs) proves the
//! lifecycle semantics. What neither shell had was a single test entering these
//! doors: the desktop file carried a prelude comment about a "sibling test module"
//! that did not exist, and the tablet copy's module only pinned DTO shapes. So both
//! generated shims measured zero lines.
//!
//! These cases drive the real commands through a mock Tauri app against a seeded
//! store: session resolution, the inventory:transfer gate, argument plumbing and the
//! bridge answer on the way back. They deliberately do not re-prove core rules the
//! bridge owns — a refusal here is asserted for its TYPE, not for the wording.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const TRANSFER_TOKEN: &str = "tok-stock-transfer-shim";
const STORE: &str = "store-a";
const LOC_A: &str = "loc-shim-a";
const LOC_B: &str = "loc-shim-b";
const SKU: &str = "SKU-SHIM-1";

fn transfer_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-inv-transfer', 'Inventory transfers', 'Moves stock',
                   '["inventory:transfer"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-inv-transfer', 'inv-transfer', 'hash-not-a-real-pin', 'Stock Clerk',
                   'role-inv-transfer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        db.execute_batch(&format!(
            r#"INSERT INTO inventory_locations (id, name, type, is_active) VALUES
                   ('{LOC_A}', 'Shim Source', 'store', 1),
                   ('{LOC_B}', 'Shim Destination', 'store', 1);
               INSERT INTO products (id, sku, name, price_minor, currency)
                   VALUES ('p-shim', '{SKU}', 'Shim Widget', 1500, 'IDR');
               INSERT INTO inventory (product_id, qty, updated_at)
                   VALUES ('p-shim', 20, '2026-07-31T00:00:00.000Z');
               INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
                   VALUES ('p-shim', '{LOC_A}', 20, '2026-07-31T00:00:00.000Z');"#
        ))
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        TRANSFER_TOKEN.into(),
        SessionContext::new(
            "user-inv-transfer".into(),
            "role-inv-transfer".into(),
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

fn line(sku: &str, product_name: &str, qty: i64) -> StockTransferLine {
    StockTransferLine {
        id: String::default(),
        transfer_id: String::default(),
        sku: sku.into(),
        product_name: product_name.into(),
        qty,
        received_qty: 0,
    }
}

/// Per-location quantity of the seeded product. The destination has no row until a
/// receive credits it, which is the state the assertions rely on.
fn stock_at(app: &tauri::App<tauri::test::MockRuntime>, location_id: &str) -> i64 {
    let state = app.state::<AppState>();
    let conn = state.db_manager.open_store(STORE).unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT COALESCE((SELECT qty FROM stock_summary
                          WHERE item_id = 'p-shim' AND location_id = ?1), 0)",
        [location_id],
        |row| row.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn the_draft_doors_create_read_list_and_edit_lines() {
    let (state, _temp_dir) = transfer_state();
    let app = mock_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim draft".into(),
            vec![line(SKU, "Shim Widget", 3), line(SKU, "Shim Widget", 1)],
            app.state(),
        )
        .await,
    );
    assert_eq!(created.status, "draft");
    assert!(created.transfer_number.starts_with("TRF-"));
    assert_eq!(created.source_location.as_deref(), Some(LOC_A));
    assert_eq!(created.destination_location.as_deref(), Some(LOC_B));
    assert_eq!(created.created_by, "user-inv-transfer");
    assert!(created.sent_at.is_none());
    // A draft moves no stock on either side.
    assert_eq!(stock_at(&app, LOC_A), 20);
    assert_eq!(stock_at(&app, LOC_B), 0);

    let fetched = ok(
        "get_stock_transfer_scoped",
        get_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    )
    .expect("a created transfer must read back");
    assert_eq!(fetched.transfer.id, created.id);
    assert_eq!(fetched.lines.len(), 2);
    assert_eq!(fetched.lines.iter().map(|l| l.qty).sum::<i64>(), 4);

    let lines = ok(
        "get_stock_transfer_lines_scoped",
        get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].sku, SKU);

    let listed = ok(
        "list_stock_transfers_scoped",
        list_stock_transfers_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    let ghost = ok(
        "get_stock_transfer_scoped",
        get_stock_transfer_scoped(t.clone(), "ghost-transfer".into(), app.state()).await,
    );
    assert!(
        ghost.is_none(),
        "an unknown transfer reads as absent, not an error"
    );

    let extra = ok(
        "add_stock_transfer_line_scoped",
        add_stock_transfer_line_scoped(
            t.clone(),
            created.id.clone(),
            SKU.into(),
            "Shim Widget".into(),
            2,
            app.state(),
        )
        .await,
    );
    assert_eq!(extra.qty, 2);
    assert_eq!(extra.received_qty, 0);
    assert_eq!(
        ok(
            "get_stock_transfer_lines_scoped",
            get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
        )
        .len(),
        3
    );

    ok(
        "remove_stock_transfer_line_scoped",
        remove_stock_transfer_line_scoped(t.clone(), extra.id, app.state()).await,
    );
    assert_eq!(
        ok(
            "get_stock_transfer_lines_scoped",
            get_stock_transfer_lines_scoped(t.clone(), created.id, app.state()).await,
        )
        .len(),
        2
    );
}

#[tokio::test]
async fn sending_deducts_the_source_and_lists_the_transfer_in_transit() {
    let (state, _temp_dir) = transfer_state();
    let app = mock_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim send".into(),
            vec![line(SKU, "Shim Widget", 6)],
            app.state(),
        )
        .await,
    );
    assert!(
        ok(
            "list_in_transit_transfers_scoped",
            list_in_transit_transfers_scoped(t.clone(), app.state()).await,
        )
        .is_empty(),
        "a draft is not in transit"
    );

    let sent = ok(
        "send_stock_transfer_scoped",
        send_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(sent.status, "in_transit");
    assert!(sent.sent_at.is_some());
    assert_eq!(
        stock_at(&app, LOC_A),
        14,
        "send deducts the source location"
    );
    assert_eq!(
        stock_at(&app, LOC_B),
        0,
        "and credits nothing until received"
    );

    let in_transit = ok(
        "list_in_transit_transfers_scoped",
        list_in_transit_transfers_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(in_transit.len(), 1);
    assert_eq!(in_transit[0].transfer.id, created.id);
    assert_eq!(in_transit[0].lines.len(), 1);
    assert_eq!(in_transit[0].lines[0].qty, 6);

    let ghost = send_stock_transfer_scoped(t.clone(), "ghost-transfer".into(), app.state()).await;
    assert!(
        matches!(ghost, Err(AppError::Core { .. })),
        "sending an unknown transfer must be a typed Core refusal, got {ghost:?}"
    );
}

#[tokio::test]
async fn receiving_credits_the_destination_and_attributes_the_session() {
    let (state, _temp_dir) = transfer_state();
    let app = mock_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim receive".into(),
            vec![line(SKU, "Shim Widget", 6)],
            app.state(),
        )
        .await,
    );
    ok(
        "send_stock_transfer_scoped",
        send_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    let line_id = ok(
        "get_stock_transfer_lines_scoped",
        get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
    )[0]
    .id
    .clone();

    let received = ok(
        "receive_stock_transfer_scoped",
        receive_stock_transfer_scoped(
            t.clone(),
            created.id.clone(),
            vec![ReceivedLineInput {
                line_id: line_id.clone(),
                received_qty: 6,
            }],
            app.state(),
        )
        .await,
    );
    assert_eq!(received.status, "received");
    assert_eq!(received.received_by.as_deref(), Some("user-inv-transfer"));
    assert!(received.received_at.is_some());
    assert_eq!(stock_at(&app, LOC_B), 6, "receive credits the destination");

    let again = receive_stock_transfer_scoped(
        t.clone(),
        created.id,
        vec![ReceivedLineInput {
            line_id,
            received_qty: 1,
        }],
        app.state(),
    )
    .await;
    assert!(
        again.is_err(),
        "a transfer already received may not be received a second time"
    );
}

#[tokio::test]
async fn cancelling_a_draft_and_refusing_an_unknown_location() {
    let (state, _temp_dir) = transfer_state();
    let app = mock_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim cancel".into(),
            vec![line(SKU, "Shim Widget", 2)],
            app.state(),
        )
        .await,
    );
    let cancelled = ok(
        "cancel_stock_transfer_scoped",
        cancel_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(stock_at(&app, LOC_A), 20, "a cancelled draft moved nothing");

    let refused = create_stock_transfer_scoped(
        t.clone(),
        Some("ghost-location".into()),
        Some(LOC_B.into()),
        None,
        None,
        "shim bad location".into(),
        vec![line(SKU, "Shim Widget", 1)],
        app.state(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::Invalid(_))),
        "a location that is not active in this store must be refused, got {refused:?}"
    );
}

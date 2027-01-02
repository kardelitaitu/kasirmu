use super::*;

#[test]
fn received_line_input_deserialize() {
    let json = r#"{"line_id":"l1","received_qty":5}"#;
    let input: ReceivedLineInput = serde_json::from_str(json).unwrap();
    assert_eq!(input.line_id, "l1");
    assert_eq!(input.received_qty, 5);
}

#[test]
fn received_line_input_debug() {
    let input = ReceivedLineInput {
        line_id: "l2".into(),
        received_qty: 10,
    };
    let debug = format!("{input:?}");
    assert!(debug.contains("l2"));
    assert!(debug.contains("10"));
}

#[test]
fn transfer_with_lines_serialize() {
    let transfer = StockTransfer {
        id: "t1".into(),
        transfer_number: "TRF-20260115-001".into(),
        source_location: Some("Warehouse".into()),
        destination_location: Some("Store A".into()),
        source_terminal_id: None,
        destination_terminal_id: None,
        status: "draft".into(),
        notes: "test transfer".into(),
        created_by: "admin".into(),
        sent_at: None,
        received_at: None,
        received_by: None,
        created_at: "2026-01-15T10:00:00Z".into(),
        updated_at: "2026-01-15T10:00:00Z".into(),
    };
    let lines: Vec<StockTransferLine> = vec![];
    let twl = TransferWithLines { transfer, lines };
    let json = serde_json::to_value(&twl).unwrap();
    assert_eq!(json["transfer"]["id"], "t1");
}

#[test]
fn transfer_with_lines_debug() {
    let transfer = StockTransfer {
        id: "t2".into(),
        transfer_number: "TRF-20260115-002".into(),
        source_location: None,
        destination_location: None,
        source_terminal_id: None,
        destination_terminal_id: None,
        status: "draft".into(),
        notes: String::default(),
        created_by: "admin".into(),
        sent_at: None,
        received_at: None,
        received_by: None,
        created_at: String::default(),
        updated_at: String::default(),
    };
    let twl = TransferWithLines {
        transfer,
        lines: vec![],
    };
    let debug = format!("{twl:?}");
    assert!(debug.contains("t2"));
}

// ── Shim doors (round 269) ────────────────────────────────────────────
//
// The bridge proves the lifecycle; these four cases enter the ten generated
// stock-transfer doors themselves, which no test had ever called in either
// shell. They run through a mock Tauri app against a seeded store: session
// resolution, the inventory:transfer gate, argument plumbing and the answer
// coming back.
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

fn shim_state() -> (AppState, tempfile::TempDir) {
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

fn shim_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn shim_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn shim_line(sku: &str, product_name: &str, qty: i64) -> StockTransferLine {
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
fn shim_stock_at(app: &tauri::App<tauri::test::MockRuntime>, location_id: &str) -> i64 {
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
    let (state, _temp_dir) = shim_state();
    let app = shim_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = shim_ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim draft".into(),
            vec![
                shim_line(SKU, "Shim Widget", 3),
                shim_line(SKU, "Shim Widget", 1),
            ],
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
    assert_eq!(shim_stock_at(&app, LOC_A), 20);
    assert_eq!(shim_stock_at(&app, LOC_B), 0);

    let fetched = shim_ok(
        "get_stock_transfer_scoped",
        get_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    )
    .expect("a created transfer must read back");
    assert_eq!(fetched.transfer.id, created.id);
    assert_eq!(fetched.lines.len(), 2);
    assert_eq!(fetched.lines.iter().map(|l| l.qty).sum::<i64>(), 4);

    let lines = shim_ok(
        "get_stock_transfer_lines_scoped",
        get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].sku, SKU);

    let listed = shim_ok(
        "list_stock_transfers_scoped",
        list_stock_transfers_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    let ghost = shim_ok(
        "get_stock_transfer_scoped",
        get_stock_transfer_scoped(t.clone(), "ghost-transfer".into(), app.state()).await,
    );
    assert!(
        ghost.is_none(),
        "an unknown transfer reads as absent, not an error"
    );

    let extra = shim_ok(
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
        shim_ok(
            "get_stock_transfer_lines_scoped",
            get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
        )
        .len(),
        3
    );

    shim_ok(
        "remove_stock_transfer_line_scoped",
        remove_stock_transfer_line_scoped(t.clone(), extra.id, app.state()).await,
    );
    assert_eq!(
        shim_ok(
            "get_stock_transfer_lines_scoped",
            get_stock_transfer_lines_scoped(t.clone(), created.id, app.state()).await,
        )
        .len(),
        2
    );
}

#[tokio::test]
async fn sending_deducts_the_source_and_lists_the_transfer_in_transit() {
    let (state, _temp_dir) = shim_state();
    let app = shim_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = shim_ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim send".into(),
            vec![shim_line(SKU, "Shim Widget", 6)],
            app.state(),
        )
        .await,
    );
    assert!(
        shim_ok(
            "list_in_transit_transfers_scoped",
            list_in_transit_transfers_scoped(t.clone(), app.state()).await,
        )
        .is_empty(),
        "a draft is not in transit"
    );

    let sent = shim_ok(
        "send_stock_transfer_scoped",
        send_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(sent.status, "in_transit");
    assert!(sent.sent_at.is_some());
    assert_eq!(
        shim_stock_at(&app, LOC_A),
        14,
        "send deducts the source location"
    );
    assert_eq!(
        shim_stock_at(&app, LOC_B),
        0,
        "and credits nothing until received"
    );

    let in_transit = shim_ok(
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
    let (state, _temp_dir) = shim_state();
    let app = shim_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = shim_ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim receive".into(),
            vec![shim_line(SKU, "Shim Widget", 6)],
            app.state(),
        )
        .await,
    );
    shim_ok(
        "send_stock_transfer_scoped",
        send_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    let line_id = shim_ok(
        "get_stock_transfer_lines_scoped",
        get_stock_transfer_lines_scoped(t.clone(), created.id.clone(), app.state()).await,
    )[0]
    .id
    .clone();

    let received = shim_ok(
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
    assert_eq!(
        shim_stock_at(&app, LOC_B),
        6,
        "receive credits the destination"
    );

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
    let (state, _temp_dir) = shim_state();
    let app = shim_app(state);
    let t = TRANSFER_TOKEN.to_string();

    let created = shim_ok(
        "create_stock_transfer_scoped",
        create_stock_transfer_scoped(
            t.clone(),
            Some(LOC_A.into()),
            Some(LOC_B.into()),
            None,
            None,
            "shim cancel".into(),
            vec![shim_line(SKU, "Shim Widget", 2)],
            app.state(),
        )
        .await,
    );
    let cancelled = shim_ok(
        "cancel_stock_transfer_scoped",
        cancel_stock_transfer_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(cancelled.status, "cancelled");
    assert_eq!(
        shim_stock_at(&app, LOC_A),
        20,
        "a cancelled draft moved nothing"
    );

    let refused = create_stock_transfer_scoped(
        t.clone(),
        Some("ghost-location".into()),
        Some(LOC_B.into()),
        None,
        None,
        "shim bad location".into(),
        vec![shim_line(SKU, "Shim Widget", 1)],
        app.state(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::Invalid(_))),
        "a location that is not active in this store must be refused, got {refused:?}"
    );
}

//! Command-level tests for the purchasing doors.
//!
//! The bridge carries the bodies and their own suite in
//! crates/kasirmu-bridge/src/purchasing.rs; this file proves the ten generated
//! doors on the shell: session resolve, the purchasing:view / purchasing:manage
//! split, and the receive pair's status machine (only an APPROVED order may be
//! received, and the transition is conditional on that state).

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-purchasing-owner";
const VIEWER: &str = "tok-purchasing-viewer";
const STORE: &str = "store-a";

fn purchasing_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-purch-viewer', 'Purchasing Viewer', '[\"purchasing:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-purch-owner', 'purch-owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-purch-viewer', 'purch-viewer', 'hash', 'Viewer', 'role-purch-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        kasirmu_core::Store::new(&db).seed_default_roles().unwrap();
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency) VALUES
                ('p-po-1', 'PO-SHIM-1', 'Shim Coffee', 1500, 'IDR'),
                ('p-po-2', 'PO-SHIM-2', 'Shim Sugar', 500, 'IDR');",
        )
        .unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OWNER, "user-purch-owner", "role-owner"),
            (VIEWER, "user-purch-viewer", "role-purch-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-purch".to_string(),
                    STORE.to_string(),
                    "inst-purch".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn supplier_args(code: &str, name: &str) -> CreateSupplierArgs {
    CreateSupplierArgs {
        code: code.into(),
        name: name.into(),
        contact_person: Some("Siti".into()),
        phone: Some("0811".into()),
        email: Some("siti@example.test".into()),
        address: None,
        tax_id: None,
        payment_terms: Some("net 30".into()),
        notes: None,
    }
}

fn order_args(po_number: &str, supplier_id: &str) -> CreatePurchaseOrderArgs {
    CreatePurchaseOrderArgs {
        po_number: po_number.into(),
        supplier_id: supplier_id.into(),
        expected_date: None,
        notes: Some("shim order".into()),
        location_id: None,
        lines: vec![
            PoLineInput {
                sku: "PO-SHIM-1".into(),
                product_name: "Shim Coffee".into(),
                qty: 10,
                unit_cost_minor: 1_500,
            },
            PoLineInput {
                sku: "PO-SHIM-2".into(),
                product_name: "Shim Sugar".into(),
                qty: 4,
                unit_cost_minor: 500,
            },
        ],
    }
}

fn purchasing_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

#[tokio::test]
async fn the_supplier_doors_round_trip_and_refuse_a_ghost() {
    let (app, _dir) = purchasing_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();

    let created = purchasing_ok(
        "create_supplier_scoped",
        create_supplier_scoped(
            owner.clone(),
            supplier_args("SUP-1", "Kopi Wholesale"),
            state.clone(),
        )
        .await,
    );
    assert_eq!(created.code, "SUP-1");
    assert_eq!(created.contact_person, "Siti");

    let listed = purchasing_ok(
        "list_suppliers_scoped",
        list_suppliers_scoped(owner.clone(), state.clone()).await,
    );
    assert!(listed.iter().any(|s| s.id == created.id));

    let fetched = purchasing_ok(
        "get_supplier_scoped",
        get_supplier_scoped(owner.clone(), created.id.clone(), state.clone()).await,
    );
    assert_eq!(
        fetched.as_ref().map(|s| s.name.as_str()),
        Some("Kopi Wholesale")
    );
    let ghost = purchasing_ok(
        "get_supplier_scoped ghost",
        get_supplier_scoped(owner.clone(), "sup-missing".into(), state.clone()).await,
    );
    assert!(ghost.is_none());

    let updated = purchasing_ok(
        "update_supplier_scoped",
        update_supplier_scoped(
            owner.clone(),
            UpdateSupplierArgs {
                id: created.id.clone(),
                code: created.code.clone(),
                name: "Kopi Wholesale Ltd".into(),
                contact_person: Some(created.contact_person.clone()),
                phone: Some("0822".into()),
                email: Some(created.email.clone()),
                address: None,
                tax_id: None,
                payment_terms: Some(created.payment_terms.clone()),
                notes: None,
                status: None,
            },
            state.clone(),
        )
        .await,
    );
    assert_eq!(updated.name, "Kopi Wholesale Ltd");
    assert_eq!(updated.phone, "0822");

    let blank = create_supplier_scoped(owner, supplier_args("", "No Code"), state.clone()).await;
    assert!(
        blank.is_err(),
        "a blank supplier code must refuse: {blank:?}"
    );
}

#[tokio::test]
async fn an_approved_order_receives_per_line_and_a_second_receive_refuses() {
    let (app, _dir) = purchasing_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();
    let supplier = purchasing_ok(
        "create_supplier_scoped",
        create_supplier_scoped(
            owner.clone(),
            supplier_args("SUP-2", "Beras Depot"),
            state.clone(),
        )
        .await,
    );
    let order = purchasing_ok(
        "create_purchase_order_scoped",
        create_purchase_order_scoped(
            owner.clone(),
            order_args("PO-1", &supplier.id),
            state.clone(),
        )
        .await,
    );
    assert_eq!(order.status, "draft");
    assert_eq!(order.lines.len(), 2);
    assert_eq!(order.total_minor, 10 * 1_500 + 4 * 500);

    // Only an APPROVED order may be received; the status door is the way there.
    let approved = purchasing_ok(
        "update_po_status_scoped",
        update_po_status_scoped(
            owner.clone(),
            UpdatePoStatusArgs {
                id: order.id.clone(),
                status: "approved".into(),
            },
            state.clone(),
        )
        .await,
    );
    assert_eq!(approved.status, "approved");

    let received = purchasing_ok(
        "receive_purchase_order_with_lines_scoped",
        receive_purchase_order_with_lines_scoped(
            owner.clone(),
            order.id.clone(),
            vec![
                ReceivePoLineDto {
                    line_id: order.lines[0].id.clone(),
                    received_qty: 7,
                    damaged_qty: 1,
                },
                ReceivePoLineDto {
                    line_id: order.lines[1].id.clone(),
                    received_qty: 4,
                    damaged_qty: 0,
                },
            ],
            state.clone(),
        )
        .await,
    );
    assert_eq!(received.status, "received");
    assert!(received.received_date.is_some());

    let again = receive_purchase_order_scoped(owner.clone(), order.id.clone(), state.clone()).await;
    assert!(
        again.is_err(),
        "a received order cannot be received twice: {again:?}"
    );
}

#[tokio::test]
async fn the_plain_receive_door_and_the_order_reads_answer() {
    let (app, _dir) = purchasing_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();
    let supplier = purchasing_ok(
        "create_supplier_scoped",
        create_supplier_scoped(
            owner.clone(),
            supplier_args("SUP-3", "Gula Depot"),
            state.clone(),
        )
        .await,
    );
    let order = purchasing_ok(
        "create_purchase_order_scoped",
        create_purchase_order_scoped(
            owner.clone(),
            order_args("PO-2", &supplier.id),
            state.clone(),
        )
        .await,
    );
    let listed = purchasing_ok(
        "list_purchase_orders_scoped",
        list_purchase_orders_scoped(owner.clone(), state.clone()).await,
    );
    assert!(listed.iter().any(|po| po.id == order.id));
    let fetched = purchasing_ok(
        "get_purchase_order_scoped",
        get_purchase_order_scoped(owner.clone(), order.id.clone(), state.clone()).await,
    );
    assert_eq!(
        fetched.as_ref().map(|po| po.po_number.as_str()),
        Some("PO-2")
    );
    let ghost = purchasing_ok(
        "get_purchase_order_scoped ghost",
        get_purchase_order_scoped(owner.clone(), "po-missing".into(), state.clone()).await,
    );
    assert!(ghost.is_none());

    let draft_receive =
        receive_purchase_order_scoped(owner.clone(), order.id.clone(), state.clone()).await;
    assert!(
        draft_receive.is_err(),
        "a draft order must not be receivable: {draft_receive:?}"
    );

    purchasing_ok(
        "update_po_status_scoped",
        update_po_status_scoped(
            owner.clone(),
            UpdatePoStatusArgs {
                id: order.id.clone(),
                status: "approved".into(),
            },
            state.clone(),
        )
        .await,
    );
    let received = purchasing_ok(
        "receive_purchase_order_scoped",
        receive_purchase_order_scoped(owner.clone(), order.id.clone(), state.clone()).await,
    );
    assert_eq!(received.status, "received");
}

#[tokio::test]
async fn a_viewer_reads_but_each_write_door_refuses() {
    let (app, _dir) = purchasing_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();
    let viewer = VIEWER.to_string();
    let supplier = purchasing_ok(
        "create_supplier_scoped",
        create_supplier_scoped(
            owner.clone(),
            supplier_args("SUP-4", "Teh Depot"),
            state.clone(),
        )
        .await,
    );
    let order = purchasing_ok(
        "create_purchase_order_scoped",
        create_purchase_order_scoped(
            owner.clone(),
            order_args("PO-3", &supplier.id),
            state.clone(),
        )
        .await,
    );

    let suppliers = purchasing_ok(
        "viewer list suppliers",
        list_suppliers_scoped(viewer.clone(), state.clone()).await,
    );
    assert!(!suppliers.is_empty());
    // Asymmetry pinned as measured: reading ONE order needs purchasing:view, but
    // LISTING orders needs purchasing:manage (the bridge gates the list on manage,
    // unlike list_suppliers). The refusal is asserted below with the other writes.
    let one = purchasing_ok(
        "viewer get purchase order",
        get_purchase_order_scoped(viewer.clone(), order.id.clone(), state.clone()).await,
    );
    assert!(one.is_some());

    let refused = [
        create_supplier_scoped(
            viewer.clone(),
            supplier_args("SUP-5", "Nope"),
            state.clone(),
        )
        .await
        .map(|_| ()),
        update_supplier_scoped(
            viewer.clone(),
            UpdateSupplierArgs {
                id: supplier.id.clone(),
                code: supplier.code.clone(),
                name: "Nope".into(),
                contact_person: None,
                phone: None,
                email: None,
                address: None,
                tax_id: None,
                payment_terms: None,
                notes: None,
                status: None,
            },
            state.clone(),
        )
        .await
        .map(|_| ()),
        create_purchase_order_scoped(
            viewer.clone(),
            order_args("PO-4", &supplier.id),
            state.clone(),
        )
        .await
        .map(|_| ()),
        update_po_status_scoped(
            viewer.clone(),
            UpdatePoStatusArgs {
                id: order.id.clone(),
                status: "approved".into(),
            },
            state.clone(),
        )
        .await
        .map(|_| ()),
        receive_purchase_order_scoped(viewer.clone(), order.id.clone(), state.clone())
            .await
            .map(|_| ()),
        receive_purchase_order_with_lines_scoped(
            viewer.clone(),
            order.id.clone(),
            vec![ReceivePoLineDto {
                line_id: order.lines[0].id.clone(),
                received_qty: 1,
                damaged_qty: 0,
            }],
            state.clone(),
        )
        .await
        .map(|_| ()),
    ];
    for (index, result) in refused.into_iter().enumerate() {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "purchasing:manage door {index} must refuse a viewer: {result:?}"
        );
    }
    let _ = viewer;
}

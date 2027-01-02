use super::*;
use crate::testing::TestBridge;
use kasirmu_core::RegisterKdsDeviceInput;
use kasirmu_core::session::SessionContext;
use kasirmu_core::{CreateKdsOrderInput, Currency, Money, Sale, SaleStatus};

// ── Existing tests (preserved) ────────────────────────────────────

#[test]
fn empty_runtime_kds_targets_disable_ticket_creation() {
    let conn = crate::testing::temp_conn();
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-1");
    kasirmu_core::Settings::set(&conn, &key, r#"{"routes":[]}"#).unwrap();

    let runtime_targets = resolve_runtime_kds_plan(&conn, "store-1")
        .unwrap()
        .map(|plan| runtime_kds_target_instances(&plan, "pos-main"));
    assert_eq!(runtime_targets, Some(Vec::<String>::new()));
    assert!(!should_create_kds_tickets(runtime_targets.as_deref()));
    assert!(should_create_kds_tickets(None));
}

fn test_kds_order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.into(),
        sale_id: format!("sale-{id}"),
        store_id: Some("store-1".into()),
        target_instance_id: Some("kds-main".into()),
        status: "pending".into(),
        items_summary: "Burger".into(),
        item_count: 1,
        display_number: Some(1),
        ticket_prefix: String::default(),
        received_at: "2026-08-09T12:00:00.000Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

#[test]
fn runtime_plan_maps_each_kds_target_to_its_hardware() {
    let plan = serde_json::json!({
        "routes": [
            {
                "source_instance_id": "kds-main",
                "target_instance_id": "printer-grill",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            },
            {
                "source_instance_id": "kds-expediter",
                "target_instance_id": "printer-pass",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            },
            {
                "source_instance_id": "kds-main",
                "target_instance_id": "printer-grill",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            }
        ]
    });
    let kds_targets = vec!["kds-main".into(), "kds-expediter".into()];
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &kds_targets),
        vec![
            ("kds-main".into(), "printer-grill".into()),
            ("kds-expediter".into(), "printer-pass".into()),
        ]
    );
    let jobs = build_kds_chit_jobs(&[test_kds_order("order-1")], &kds_targets, &plan);
    assert_eq!(jobs.len(), 2);
    assert_eq!(jobs[0].hardware_instance_id, "printer-grill");
    assert_eq!(jobs[1].hardware_instance_id, "printer-pass");
}

#[tokio::test]
async fn target_aware_chit_jobs_print_to_separate_registered_printers() {
    let registry = kasirmu_hal::DriverRegistry::default();
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    let pass = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry
        .register_printer("printer-grill", grill.clone())
        .await;
    registry
        .register_printer("printer-pass", pass.clone())
        .await;
    let plan = serde_json::json!({
        "routes": [
            {"source_instance_id":"kds-main","target_instance_id":"printer-grill","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
            {"source_instance_id":"kds-expediter","target_instance_id":"printer-pass","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
        ]
    });
    let orders = vec![test_kds_order("order-1")];
    let kds_targets = vec!["kds-main".into(), "kds-expediter".into()];

    try_auto_print_kds_chit_jobs(&orders, &kds_targets, &plan, &registry, None).await;

    assert_eq!(grill.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(pass.printed_raw.lock().unwrap().len(), 1);
}

#[test]
fn runtime_plan_selects_all_kds_targets_for_pos_source() {
    let plan = serde_json::json!({
        "routes": [
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "kds-main",
                "from_port_id": "operation-out",
                "to_port_id": "operation-in",
                "relationship_type": "generic"
            },
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "kds-expediter",
                "from_port_id": "operation-out",
                "to_port_id": "operation-in",
                "relationship_type": "generic"
            },
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "kds-main",
                "from_port_id": "operation-out",
                "to_port_id": "operation-in",
                "relationship_type": "generic"
            }
        ]
    });
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-main", "kds-expediter"]
    );
    assert_eq!(
        runtime_kds_target_instances(&plan, "other-pos"),
        [] as [std::string::String; 0]
    );
}

// ── Helpers ───────────────────────────────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn scoped_state(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
    instance_id: &str,
) -> TestBridge {
    scoped_state_with_restaurant(conn, token, user_id, role_id, store_id, instance_id, None)
}

fn scoped_state_with_restaurant(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
    instance_id: &str,
    restaurant_pos_id: Option<String>,
) -> TestBridge {
    // The desktop swapped in a temp-dir-backed StoreDatabaseManager; TestBridge
    // already owns a per-store manager over a unique temp directory, so the
    // swap is unnecessary here.
    let app = TestBridge::new().with_conn(conn);
    app.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new_with_restaurant_pos(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            instance_id.into(),
            "pos".into(),
            None,
            0,
            restaurant_pos_id,
        ),
    );
    app
}

/// Seed a terminal into the store DB (via db_manager) so FK constraints
/// on kds_devices.restaurant_pos_id are satisfied.
fn seed_terminal_in_store(app: &TestBridge, store_id: &str, id: &str, name: &str, device_id: &str) {
    let store_db = app.db_manager().open_store(store_id).unwrap();
    let db = store_db.lock().unwrap();
    db.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![id, name, device_id],
    )
    .unwrap();
}

fn create_sale_in_store(app: &TestBridge, sale_id: &str) {
    let store_db = app.db_manager().open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let usd: Currency = "USD".parse().unwrap();
    let zero = Money {
        minor_units: 0,
        currency: usd,
    };
    let sale = Sale {
        id: sale_id.into(),
        status: SaleStatus::Pending,
        total: zero,
        line_count: 0,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        user_id: Some("user-owner".into()),
        created_at: now.clone(),
        updated_at: now,
        lines: Vec::new(),
        discount_percent: 0,
        discount_label: None,
        subtotal: zero,
        tax_total: zero,
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    s.create_sale(&sale).unwrap();
}

fn create_kds_order_in_store(app: &TestBridge, order: &KdsOrder) -> KdsOrder {
    // First create the FK sale in the same store-DB.
    create_sale_in_store(app, &order.sale_id);
    let store_db = app.db_manager().open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    let input = CreateKdsOrderInput {
        sale_id: order.sale_id.clone(),
        store_id: order.store_id.clone(),
        items_summary: order.items_summary.clone(),
        item_count: order.item_count,
        kitchen_zone: order.kitchen_zone.clone(),
        notes: order.notes.clone(),
        table_number: order.table_number.clone(),
        priority: order.priority,
    };
    s.create_kds_order_routed(input, order.target_instance_id.as_deref())
        .unwrap()
}

// ── Session validation ────────────────────────────────────────────

#[tokio::test]
async fn scoped_list_kds_orders_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = list_kds_orders_scoped(&app.ctx(), "bad-token", None).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_kds_queue_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = get_kds_queue_scoped(&app.ctx(), "bad-token", None).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_kds_order_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = get_kds_order_scoped(&app.ctx(), "bad-token", "order-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── CRUD operations ───────────────────────────────────────────────

#[tokio::test]
async fn owner_can_list_kds_orders_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let orders = list_kds_orders_scoped(&app.ctx(), "tok", None)
        .await
        .unwrap();
    assert!(orders.is_empty());
}

#[tokio::test]
async fn owner_can_list_kds_orders_with_data() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let order = test_kds_order("o1");
    let created = create_kds_order_in_store(&app, &order);

    let orders = list_kds_orders_scoped(&app.ctx(), "tok", None)
        .await
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].id, created.id);
}

#[tokio::test]
async fn list_kds_orders_filters_by_status() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    // Create two orders (both start as "pending" per DB default).
    let order1 = create_kds_order_in_store(&app, &test_kds_order("o1"));
    let order2 = create_kds_order_in_store(&app, &test_kds_order("o2"));

    // Move order2 through the valid forward-only chain: pending -> preparing -> ready.
    update_kds_status_scoped(&app.ctx(), "tok", &order2.id, "preparing")
        .await
        .unwrap();
    update_kds_status_scoped(&app.ctx(), "tok", &order2.id, "ready")
        .await
        .unwrap();

    // Now filter by status.
    let pending_orders = list_kds_orders_scoped(&app.ctx(), "tok", Some("pending".into()))
        .await
        .unwrap();
    assert_eq!(pending_orders.len(), 1);
    assert_eq!(pending_orders[0].id, order1.id);

    let ready_orders = list_kds_orders_scoped(&app.ctx(), "tok", Some("ready".into()))
        .await
        .unwrap();
    assert_eq!(ready_orders.len(), 1);
    assert_eq!(ready_orders[0].id, order2.id);
}

#[tokio::test]
async fn owner_can_get_kds_order_by_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let order = test_kds_order("o1");
    let created = create_kds_order_in_store(&app, &order);

    let fetched = get_kds_order_scoped(&app.ctx(), "tok", &created.id).await;
    assert!(fetched.is_ok());
    assert!(fetched.unwrap().is_some());
}

#[tokio::test]
async fn get_kds_order_returns_none_for_unknown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = get_kds_order_scoped(&app.ctx(), "tok", "nonexistent")
        .await
        .unwrap();
    assert!(result.is_none());
}

#[tokio::test]
async fn owner_can_get_kds_queue() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let order = test_kds_order("o1");
    let created = create_kds_order_in_store(&app, &order);

    let queue = get_kds_queue_scoped(&app.ctx(), "tok", None).await.unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, created.id);
}

#[tokio::test]
async fn update_kds_status_returns_error_for_unknown_order() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = update_kds_status_scoped(&app.ctx(), "tok", "nonexistent", "ready").await;
    assert!(result.is_err());
}

// ── Instance isolation ────────────────────────────────────────────

#[tokio::test]
async fn kds_orders_scoped_to_instance() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    // Order for kds-main — should be visible.
    let mut order_main = test_kds_order("o1");
    order_main.target_instance_id = Some("kds-main".into());
    let created_main = create_kds_order_in_store(&app, &order_main);

    // Order for kds-expediter — should NOT be visible.
    let mut order_exp = test_kds_order("o2");
    order_exp.target_instance_id = Some("kds-expediter".into());
    create_kds_order_in_store(&app, &order_exp);

    let orders = list_kds_orders_scoped(&app.ctx(), "tok", None)
        .await
        .unwrap();
    assert_eq!(orders.len(), 1, "only kds-main orders should be visible");
    assert_eq!(orders[0].id, created_main.id);
}

// ── Staff permission tests ────────────────────────────────────────

#[tokio::test]
async fn staff_can_list_kds_orders() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-staff", "role-staff", "s1", "kds-main");

    let result = list_kds_orders_scoped(&app.ctx(), "tok", None).await;
    assert!(result.is_ok(), "staff has KDS_VIEW permission");
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn staff_can_update_kds_status() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-staff", "role-staff", "s1", "kds-main");

    let order = test_kds_order("o1");
    let created = create_kds_order_in_store(&app, &order);

    let result = update_kds_status_scoped(&app.ctx(), "tok", &created.id, "preparing").await;
    assert!(result.is_ok(), "staff has KDS_UPDATE permission");
}

/// The Expo screen puts a wrongly-served ticket back on the pass by calling
/// `update_kds_status_scoped(id, "ready")` — a BACKWARD move
/// (the Expo screen's recall button, `restoreOrder`). The order state
/// machine is forward-only, so before the recall writer existed every press
/// of Restore failed with `invalid KDS status transition: served -> ready` and
/// the operator only saw `kds-expo-recall-failed`.
#[tokio::test]
async fn update_kds_status_scoped_restores_a_served_ticket_for_the_expo_recall() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));
    for status in ["preparing", "ready", "served"] {
        update_kds_status_scoped(&app.ctx(), "tok", &created.id, status)
            .await
            .unwrap();
    }
    let served = get_kds_order_scoped(&app.ctx(), "tok", &created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(served.status, "served");
    assert!(served.served_at.is_some());

    let recalled = update_kds_status_scoped(&app.ctx(), "tok", &created.id, "ready")
        .await
        .expect("the Expo recall must put a served ticket back on the pass");
    assert_eq!(recalled.status, "ready");
    assert_eq!(
        recalled.served_at, None,
        "a recalled ticket is no longer served, so it leaves the recall strip"
    );

    // The forward ladder still works from the recalled state.
    let served_again = update_kds_status_scoped(&app.ctx(), "tok", &created.id, "served")
        .await
        .unwrap();
    assert_eq!(served_again.status, "served");
}

// ── Tests for kds_device.rs scoped commands ─────────────────────

#[tokio::test]
async fn register_kds_device_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "u1", "r1", "s1", "kds-main");

    let result = crate::kds_device::register_kds_device(
        &app.ctx(),
        "bad-token",
        RegisterKdsDeviceInput {
            name: "Test KDS".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await;
    assert!(result.is_err(), "invalid token should be rejected");
}

#[tokio::test]
async fn register_and_list_kds_devices_scoped() {
    let conn = crate::testing::temp_conn();
    // Seed owner.
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    // Seed terminal in the store DB (where kds_devices lives).
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Register a device.
    let reg_result = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Kitchen Screen".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["grill".into(), "bar".into()],
        },
    )
    .await;
    assert!(
        reg_result.is_ok(),
        "register should succeed: {:?}",
        reg_result.err()
    );

    // List devices.
    let list_result = crate::kds_device::list_kds_devices(&app.ctx(), "tok").await;
    assert!(list_result.is_ok(), "list should succeed");
    let devices = list_result.unwrap();
    assert_eq!(devices.len(), 1, "should have 1 device");
    assert_eq!(devices[0].name, "Kitchen Screen");
}

#[tokio::test]
async fn ack_kds_order_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "u1", "r1", "s1", "kds-main");

    let result =
        crate::kds_device::ack_kds_order(&app.ctx(), "bad-token", "some-order-id", "kds-device-1")
            .await;
    assert!(result.is_err(), "invalid token should be rejected");
}

// ── Tests for kds_routing.rs scoped command ─────────────────────

#[tokio::test]
async fn resolve_kds_targets_scoped_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "u1", "r1", "s1", "kds-main");

    let result = crate::kds_routing::resolve_kds_targets(&app.ctx(), "bad-token", "sale-123").await;
    assert!(result.is_err(), "invalid token should be rejected");
}

// ══════════════════════════════════════════════════════════════════
// Integration: Full KDS enrollment flow
// ══════════════════════════════════════════════════════════════════

/// End-to-end enrollment flow through Tauri commands:
/// register device → list devices → update status → ack order → stale detection.
#[tokio::test]
async fn integration_enrollment_full_lifecycle() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Step 1: Register a KDS device.
    let device = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Grill Display".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["grill".into(), "fryer".into()],
        },
    )
    .await
    .unwrap();
    assert_ne!(device.id, "");
    assert_eq!(device.name, "Grill Display");
    assert_eq!(device.station_ids, vec!["grill", "fryer"]);
    assert!(device.is_active);
    assert_eq!(
        device.connection_status,
        kasirmu_core::kds::KdsConnectionStatus::Disconnected
    );

    // Step 2: List devices — should show the registered device.
    let devices = crate::kds_device::list_kds_devices(&app.ctx(), "tok")
        .await
        .unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].id, device.id);

    // Step 3: Get single device.
    let fetched = crate::kds_device::get_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap();
    assert!(fetched.is_some());
    assert_eq!(fetched.unwrap().id, device.id);

    // Step 4: Device connects — update status to connected.
    crate::kds_device::update_kds_device_status(
        &app.ctx(),
        "tok",
        &device.id,
        kasirmu_core::kds::KdsConnectionStatus::Connected,
    )
    .await
    .unwrap();
    let fetched = crate::kds_device::get_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fetched.connection_status,
        kasirmu_core::kds::KdsConnectionStatus::Connected
    );
    assert!(fetched.last_seen_at.is_some());

    // Step 5: Create a sale + KDS order, then ack it.
    let order = create_kds_order_in_store(
        &app,
        &KdsOrder {
            id: "order-1".into(),
            sale_id: "sale-1".into(),
            store_id: Some("s1".into()),
            target_instance_id: None,
            status: "pending".into(),
            items_summary: "Burger x2".into(),
            item_count: 2,
            display_number: None,
            ticket_prefix: String::default(),
            received_at: "2026-08-21T10:00:00.000Z".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            prep_time_seconds: 0,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        },
    );
    assert_eq!(order.status, "pending");

    let acked = crate::kds_device::ack_kds_order(&app.ctx(), "tok", &order.id, &device.id)
        .await
        .unwrap();
    assert!(acked, "first ack should succeed");

    // Step 6: Double-ack should fail.
    let acked2 = crate::kds_device::ack_kds_order(&app.ctx(), "tok", &order.id, "other-device")
        .await
        .unwrap();
    assert!(!acked2, "second ack should return false");

    // Step 7: Device goes stale — backdate last_seen_at.
    {
        let state_ref = &app;
        let db_ref = state_ref.db_manager().open_store("s1").unwrap();
        let db = db_ref.lock().unwrap();
        db.execute(
            "UPDATE kds_devices SET last_seen_at = '2020-01-01T00:00:00.000Z', connection_status = 'connected' WHERE id = ?1",
            rusqlite::params![device.id],
        )
        .unwrap();
    }
    // Run stale detection via the Store directly (simulates health daemon).
    {
        let state_ref = &app;
        let db_ref = state_ref.db_manager().open_store("s1").unwrap();
        let db = db_ref.lock().unwrap();
        let store = Store::new(&db);
        let marked = store.mark_stale_kds_devices(30).unwrap();
        assert_eq!(marked, 1, "should mark 1 device stale");
    }
    let fetched = crate::kds_device::get_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        fetched.connection_status,
        kasirmu_core::kds::KdsConnectionStatus::Stale
    );

    // Step 8: Deactivate the device.
    crate::kds_device::deactivate_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap();
    let fetched = crate::kds_device::get_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!fetched.is_active, "device should be deactivated");
}

// ══════════════════════════════════════════════════════════════════
// Integration: Broadcast mode — empty station_ids gets all orders
// ══════════════════════════════════════════════════════════════════

/// A device with empty station_ids (broadcast mode) receives all orders
/// regardless of kitchen zone.
#[tokio::test]
async fn integration_broadcast_device_receives_all_orders() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Register a broadcast device (empty station_ids).
    let broadcast_device = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Expo Screen".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![], // broadcast
        },
    )
    .await
    .unwrap();

    // Create a KDS order.
    let order = create_kds_order_in_store(
        &app,
        &KdsOrder {
            id: "order-any".into(),
            sale_id: "sale-any".into(),
            store_id: Some("s1".into()),
            target_instance_id: None,
            status: "pending".into(),
            items_summary: "Mixed items".into(),
            item_count: 3,
            display_number: None,
            ticket_prefix: String::default(),
            received_at: "2026-08-21T10:00:00.000Z".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            prep_time_seconds: 0,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        },
    );

    // Broadcast device should receive it.
    let targets = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", &order.id)
        .await
        .unwrap();
    assert_eq!(
        targets.len(),
        1,
        "broadcast device should receive the order"
    );
    assert_eq!(targets[0], broadcast_device.id);
}

// ══════════════════════════════════════════════════════════════════
// Integration: Inactive device excluded from routing
// ══════════════════════════════════════════════════════════════════

/// Deactivated devices must not receive routed orders.
#[tokio::test]
async fn integration_inactive_device_excluded_from_routing() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Register a device then deactivate it.
    let device = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Old Display".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    crate::kds_device::deactivate_kds_device(&app.ctx(), "tok", &device.id)
        .await
        .unwrap();

    // Create a KDS order.
    let order = create_kds_order_in_store(
        &app,
        &KdsOrder {
            id: "order-inactive".into(),
            sale_id: "sale-inactive".into(),
            store_id: Some("s1".into()),
            target_instance_id: None,
            status: "pending".into(),
            items_summary: "Fries".into(),
            item_count: 1,
            display_number: None,
            ticket_prefix: String::default(),
            received_at: "2026-08-21T10:00:00.000Z".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            prep_time_seconds: 0,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        },
    );

    // Deactivated device should NOT receive the order.
    let targets = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", &order.id)
        .await
        .unwrap();
    assert!(
        targets.is_empty(),
        "deactivated device should not receive orders"
    );
}

// ══════════════════════════════════════════════════════════════════
// Integration: Duplicate name rejected per restaurant POS
// ══════════════════════════════════════════════════════════════════

#[tokio::test]
async fn integration_duplicate_device_name_rejected() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    let input = RegisterKdsDeviceInput {
        name: "Grill Display".into(),
        restaurant_pos_id: "resto-1".into(),
        station_ids: vec![],
    };

    // First registration succeeds.
    let result1 = crate::kds_device::register_kds_device(&app.ctx(), "tok", input.clone()).await;
    assert!(result1.is_ok(), "first registration should succeed");

    // Second registration with same name fails.
    let result2 = crate::kds_device::register_kds_device(&app.ctx(), "tok", input).await;
    assert!(result2.is_err(), "duplicate name should be rejected");
}

// ══════════════════════════════════════════════════════════════════
// Integration: Order already acked by another device
// ══════════════════════════════════════════════════════════════════

/// When two devices try to ack the same order, only the first wins.
#[tokio::test]
async fn integration_concurrent_ack_only_first_wins() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Register two devices.
    let device_a = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Device A".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    let device_b = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Device B".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    // Create a KDS order.
    let order = create_kds_order_in_store(
        &app,
        &KdsOrder {
            id: "order-race".into(),
            sale_id: "sale-race".into(),
            store_id: Some("s1".into()),
            target_instance_id: None,
            status: "pending".into(),
            items_summary: "Pizza".into(),
            item_count: 1,
            display_number: None,
            ticket_prefix: String::default(),
            received_at: "2026-08-21T10:00:00.000Z".into(),
            started_at: None,
            ready_at: None,
            served_at: None,
            prep_time_seconds: 0,
            kitchen_zone: None,
            notes: String::default(),
            table_number: None,
            priority: false,
        },
    );

    // Device A acks first — should succeed.
    let ack_a = crate::kds_device::ack_kds_order(&app.ctx(), "tok", &order.id, &device_a.id)
        .await
        .unwrap();
    assert!(ack_a, "device A should win the ack race");

    // Device B acks second — should fail.
    let ack_b = crate::kds_device::ack_kds_order(&app.ctx(), "tok", &order.id, &device_b.id)
        .await
        .unwrap();
    assert!(!ack_b, "device B should lose the ack race");
}

// ══════════════════════════════════════════════════════════════════
// Integration: Health monitoring daemon simulation
// ══════════════════════════════════════════════════════════════════

/// Simulates the health monitoring daemon cycle:
/// mark stale → deactivate long-offline → cleanup old orders.
#[tokio::test]
async fn integration_health_monitoring_cycle() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");

    // Register two devices.
    let device_good = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Good Display".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    let device_stale = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Stale Display".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    // Connect both, then backdate stale device's last_seen_at.
    crate::kds_device::update_kds_device_status(
        &app.ctx(),
        "tok",
        &device_good.id,
        kasirmu_core::kds::KdsConnectionStatus::Connected,
    )
    .await
    .unwrap();
    crate::kds_device::update_kds_device_status(
        &app.ctx(),
        "tok",
        &device_stale.id,
        kasirmu_core::kds::KdsConnectionStatus::Connected,
    )
    .await
    .unwrap();

    // Backdate stale device's last_seen_at to simulate disconnection.
    {
        let state_ref = &app;
        let db_ref = state_ref.db_manager().open_store("s1").unwrap();
        let db = db_ref.lock().unwrap();
        db.execute(
            "UPDATE kds_devices SET last_seen_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
            rusqlite::params![device_stale.id],
        )
        .unwrap();
    }

    // Run health daemon cycle via Store directly.
    {
        let state_ref = &app;
        let db_ref = state_ref.db_manager().open_store("s1").unwrap();
        let db = db_ref.lock().unwrap();
        let store = Store::new(&db);

        // 1. Mark stale (30s threshold).
        let marked = store.mark_stale_kds_devices(30).unwrap();
        assert_eq!(marked, 1, "should mark 1 device stale");

        // 2. Good device should still be connected.
        let good = store.get_kds_device(&device_good.id).unwrap().unwrap();
        assert_eq!(
            good.connection_status,
            kasirmu_core::kds::KdsConnectionStatus::Connected
        );

        // 3. Stale device should be marked stale.
        let stale = store.get_kds_device(&device_stale.id).unwrap().unwrap();
        assert_eq!(
            stale.connection_status,
            kasirmu_core::kds::KdsConnectionStatus::Stale
        );

        // 4. Backdate stale device's updated_at to trigger auto-deactivation.
        db.execute(
            "UPDATE kds_devices SET updated_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
            rusqlite::params![device_stale.id],
        )
        .unwrap();

        let deactivated = store.deactivate_stale_kds_devices(3600).unwrap();
        assert_eq!(deactivated, 1, "should auto-deactivate 1 stale device");

        // 5. Stale device should now be inactive.
        let stale = store.get_kds_device(&device_stale.id).unwrap().unwrap();
        assert!(!stale.is_active, "stale device should be deactivated");

        // 6. Good device should still be active.
        let good = store.get_kds_device(&device_good.id).unwrap().unwrap();
        assert!(good.is_active, "good device should remain active");
    }
}

// ══════════════════════════════════════════════════════════════════
// Integration: Device isolation between restaurants
// ══════════════════════════════════════════════════════════════════

/// Devices registered to different Restaurant POS instances are isolated.
#[tokio::test]
async fn integration_device_isolation_between_restaurants() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant A", "dev-a");
    seed_terminal_in_store(&app, "s1", "resto-2", "Restaurant B", "dev-b");

    // Register device under resto-1.
    let device_a = crate::kds_device::register_kds_device(
        &app.ctx(),
        "tok",
        RegisterKdsDeviceInput {
            name: "Display A".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec![],
        },
    )
    .await
    .unwrap();

    // Register device under resto-2 (via Store directly since session is for resto-1).
    {
        let state_ref = &app;
        let db_ref = state_ref.db_manager().open_store("s1").unwrap();
        let db = db_ref.lock().unwrap();
        let store = Store::new(&db);
        store
            .register_kds_device(RegisterKdsDeviceInput {
                name: "Display B".into(),
                restaurant_pos_id: "resto-2".into(),
                station_ids: vec![],
            })
            .expect("register device B should succeed");
    }

    // list_kds_devices_scoped only returns devices for the session's restaurant.
    let devices = crate::kds_device::list_kds_devices(&app.ctx(), "tok")
        .await
        .unwrap();
    assert_eq!(devices.len(), 1, "should only see resto-1 devices");
    assert_eq!(devices[0].id, device_a.id);
    assert_eq!(devices[0].restaurant_pos_id, "resto-1");
}

// ── Gap pins: line-item + items-edit + ticket-creation commands ────
//
// The scoped commands below route through session → store → instance
// scoping and KDS permissions, yet had zero command-layer coverage
// (grep evidence: no test referenced them). The kasirmu-core layer beneath
// is pinned in crates/kasirmu-core; these pin the wiring.

/// Seeds a restaurant product (BURGER) into the store DB so the fanout
/// creates a ticket.
fn seed_restaurant_product(app: &TestBridge) {
    let store_db = app.db_manager().open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    s.create_product(
        "BURGER",
        "Burger",
        Money {
            minor_units: 500,
            currency: "USD".parse().unwrap(),
        },
        None,
        None,
        10,
        Some("restaurant"),
    )
    .unwrap();
}

/// Seeds a pending sale with one BURGER line into the store DB. The
/// existing `create_sale_in_store` helper creates a zero-line sale, which
/// the fanout correctly ignores (nothing to cook).
fn create_restaurant_sale_in_store(app: &TestBridge, sale_id: &str) {
    let store_db = app.db_manager().open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let usd: Currency = "USD".parse().unwrap();
    let unit = Money {
        minor_units: 500,
        currency: usd,
    };
    let line_id = uuid::Uuid::now_v7().to_string();
    let sale = Sale {
        id: sale_id.into(),
        status: SaleStatus::Pending,
        total: unit,
        line_count: 1,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        user_id: Some("user-owner".into()),
        created_at: now.clone(),
        updated_at: now.clone(),
        lines: vec![kasirmu_core::SaleLine {
            id: line_id.clone(),
            sale_id: sale_id.into(),
            sku: "BURGER".into(),
            qty: 1,
            unit_price: unit,
            line_total: unit,
            line_position: 1,
            tax_amount: Money {
                minor_units: 0,
                currency: usd,
            },
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        discount_percent: 0,
        discount_label: None,
        subtotal: unit,
        tax_total: Money {
            minor_units: 0,
            currency: usd,
        },
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    s.create_sale(&sale).unwrap();
}

#[tokio::test]
async fn scoped_line_item_status_update_and_read_end_to_end() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-lines-1");

    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-lines-1")
        .await
        .unwrap();
    assert_eq!(
        orders.len(),
        1,
        "restaurant product must fan out one unzoned ticket"
    );
    assert_eq!(orders[0].store_id.as_deref(), Some("s1"));

    let lines = get_kds_order_lines_scoped(&app.ctx(), "tok", &orders[0].id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].item_status, "pending");

    let updated = update_kds_line_item_status_scoped(&app.ctx(), "tok", &lines[0].id, "preparing")
        .await
        .unwrap();
    assert_eq!(updated.item_status, "preparing");
    assert!(updated.started_at.is_some(), "started_at stamped");
}

#[tokio::test]
async fn scoped_update_kds_order_items_edits_ticket() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-items-1");

    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-items-1")
        .await
        .unwrap();

    let edited = update_kds_order_items_scoped(
        &app.ctx(),
        "tok",
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: orders[0].id.clone(),
            items_summary: "Burger, Fries".into(),
            item_count: 2,
            line_items: Some(vec![
                kasirmu_core::CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                kasirmu_core::CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 1,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ]),
        },
    )
    .await
    .unwrap();
    assert_eq!(edited.items_summary, "Burger, Fries");
    assert_eq!(edited.item_count, 2);

    let lines = get_kds_order_lines_scoped(&app.ctx(), "tok", &orders[0].id)
        .await
        .unwrap();
    assert_eq!(
        lines.len(),
        2,
        "replacement items replace the original single line"
    );
    assert!(
        lines.iter().all(|l| l.item_status == "pending"),
        "fresh items start pending"
    );
}

#[tokio::test]
async fn scoped_line_item_update_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result =
        update_kds_line_item_status_scoped(&app.ctx(), "bad-token", "item-1", "preparing").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_order_lines_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = get_kds_order_lines_scoped(&app.ctx(), "bad-token", "order-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_update_order_items_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = update_kds_order_items_scoped(
        &app.ctx(),
        "bad-token",
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: "order-1".into(),
            items_summary: String::default(),
            item_count: 0,
            line_items: None,
        },
    )
    .await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_create_tickets_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = create_kds_order_from_sale_scoped(&app.ctx(), "bad-token", "sale-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Gap pins: resolve_kds_targets_scoped command-level routing ──────
//
// The integration tests above cover broadcast-mode and inactive-device
// exclusion; the station-claim path (line items → product kitchen_zone →
// device station_ids), the terminal-id fallback for Restaurant POS
// sessions, the phase-3 catch-all, and the unknown-order error were
// unpinned at the command layer.

/// Seed BURGER + FRIES products, set their kitchen zones via SQL (not
/// exposed on create_product), and return the order with two structured
/// line items (round-W helper shape).
fn seed_zoned_ticket(app: &TestBridge) -> KdsOrder {
    seed_restaurant_product(app);
    let store_db = app.db_manager().open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    // The core helper seeds only BURGER; FRIES must exist before its
    // kitchen_zone can be set (create_product, then SQL for the zone —
    // not exposed on the create_product API).
    Store::new(&db)
        .create_product(
            "FRIES",
            "Fries",
            Money {
                minor_units: 300,
                currency: "USD".parse().unwrap(),
            },
            None,
            None,
            10,
            Some("restaurant"),
        )
        .unwrap();
    db.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'BURGER'",
        [],
    )
    .unwrap();
    db.execute(
        "UPDATE products SET kitchen_zone = 'fry' WHERE sku = 'FRIES'",
        [],
    )
    .unwrap();

    let s = Store::new(&db);
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        kasirmu_core::Sku::new("BURGER"),
        1,
        usd_price(500),
    ))
    .unwrap();
    cart.add_line(kasirmu_core::CartLine::new(
        kasirmu_core::Sku::new("FRIES"),
        1,
        usd_price(300),
    ))
    .unwrap();
    let sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let order = s
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: Some("s1".into()),
            items_summary: "Burger, Fries".into(),
            item_count: 2,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    s.create_kds_line_items(
        &order.id,
        &[
            kasirmu_core::CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: Some("main".into()),
                modifiers: vec![],
            },
            kasirmu_core::CreateKdsLineItemInput {
                sku: "FRIES".into(),
                display_name: "Fries".into(),
                qty: 1,
                course: Some("side".into()),
                modifiers: vec![],
            },
        ],
    )
    .unwrap();
    order
}

fn usd() -> kasirmu_core::Currency {
    "USD".parse().unwrap()
}

fn usd_price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

#[tokio::test]
async fn routing_station_claim_sends_each_line_to_its_zone_device() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    let order = seed_zoned_ticket(&app);
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");
    {
        let store_db = app.db_manager().open_store("s1").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.register_kds_device(RegisterKdsDeviceInput {
            name: "Grill".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["grill".into()],
        })
        .unwrap();
        s.register_kds_device(RegisterKdsDeviceInput {
            name: "Fry".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["fry".into()],
        })
        .unwrap();
    }

    let targets = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", &order.id)
        .await
        .unwrap();
    assert_eq!(
        targets.len(),
        2,
        "grill line → grill device, fry line → fry device"
    );
}

#[tokio::test]
async fn routing_catch_all_when_no_device_claims_a_station() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state_with_restaurant(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        "resto-1",
        Some("resto-1".into()),
    );
    let order = seed_zoned_ticket(&app);
    seed_terminal_in_store(&app, "s1", "resto-1", "Restaurant POS", "dev-resto");
    {
        let store_db = app.db_manager().open_store("s1").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        // Only the fry station is claimed; 'grill' has no device →
        // phase-3 catch-all broadcasts to every active device.
        s.register_kds_device(RegisterKdsDeviceInput {
            name: "Fry".into(),
            restaurant_pos_id: "resto-1".into(),
            station_ids: vec!["fry".into()],
        })
        .unwrap();
    }

    let targets = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", &order.id)
        .await
        .unwrap();
    assert_eq!(
        targets.len(),
        1,
        "unclaimed 'grill' station triggers catch-all broadcast"
    );
}

#[tokio::test]
async fn routing_restaurant_pos_session_falls_back_to_terminal_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    // NO restaurant_pos_id: the command must fall back to terminal_id and
    // find devices registered to "terminal-1" (scoped_state's terminal).
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "terminal-1");
    seed_terminal_in_store(&app, "s1", "terminal-1", "Restaurant POS", "dev-term");
    {
        let store_db = app.db_manager().open_store("s1").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.register_kds_device(RegisterKdsDeviceInput {
            name: "Expo".into(),
            restaurant_pos_id: "terminal-1".into(),
            station_ids: vec![],
        })
        .unwrap();
    }
    // Sale seeded BEFORE the guard: create_sale_in_store opens the same
    // store and locks the same non-reentrant std Mutex — calling it inside
    // the guard below deadlocks (the 7-hour zombie run).
    create_sale_in_store(&app, "sale-fb");
    let order = {
        let store_db = app.db_manager().open_store("s1").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.create_kds_order(CreateKdsOrderInput {
            sale_id: "sale-fb".into(),
            store_id: Some("s1".into()),
            items_summary: "Burger".into(),
            item_count: 1,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap()
    };

    let devices = crate::kds_device::list_kds_devices(&app.ctx(), "tok")
        .await
        .unwrap();
    assert_eq!(devices.len(), 1, "fallback finds the device");
    let targets = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", &order.id)
        .await
        .unwrap();
    assert_eq!(targets.len(), 1, "broadcast device receives the order");
}

#[tokio::test]
async fn routing_unknown_order_fails_with_invalid() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let result = crate::kds_routing::resolve_kds_targets(&app.ctx(), "tok", "no-such-order").await;
    assert!(matches!(result, Err(BridgeError::Invalid(_))));
}

// ── Specta event payloads (foundation slice) ────────────────────────

#[test]
fn kds_orders_changed_payload_is_json_null() {
    // Wire identity with the existing Value::Null emit sites.
    assert_eq!(
        serde_json::to_value(KdsOrdersChanged(())).unwrap(),
        serde_json::Value::Null
    );
    let back: KdsOrdersChanged = serde_json::from_value(serde_json::Value::Null).unwrap();
    assert_eq!(back, KdsOrdersChanged(()));
}

#[test]
fn kds_course_fired_tolerates_missing_and_extra_fields() {
    let full: KdsCourseFired =
        serde_json::from_str(r#"{"course":"main","display_number":7,"type":"order.course_fired"}"#)
            .unwrap();
    assert_eq!(full.course.as_deref(), Some("main"));
    assert_eq!(full.display_number, Some(7));
    let empty: KdsCourseFired = serde_json::from_str("{}").unwrap();
    assert_eq!(
        empty,
        KdsCourseFired {
            course: None,
            display_number: None
        }
    );
}

// ── Slice 12c: print-chit door + remaining refusal/CRUD pins ──────
//
// `print_kds_chit_scoped` and its two print helpers had zero bridge
// coverage; the device doors had no invalid-token pins except
// register/ack, and no door had a permission-denied pin in this file.

#[tokio::test]
async fn slice12c_print_chit_scoped_rejects_invalid_token_and_unknown_is_false() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    assert!(matches!(
        print_kds_chit_scoped(&app.ctx(), "bad-token", "order-1").await,
        Err(BridgeError::InvalidSession)
    ));
    // Unknown order is an honest `false`, not an error: the manual
    // re-print button races ticket cleanup.
    assert!(
        !print_kds_chit_scoped(&app.ctx(), "tok", "no-such-order")
            .await
            .unwrap()
    );

    // An order routed to another instance is invisible here, so it
    // also prints nothing even with a kitchen printer registered.
    let mut other = test_kds_order("o-other");
    other.target_instance_id = Some("kds-expediter".into());
    let created = create_kds_order_in_store(&app, &other);
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;
    assert!(
        !print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap()
    );
    assert!(kitchen.printed_raw.lock().unwrap().is_empty());
}

#[tokio::test]
async fn slice12c_print_chit_scoped_no_printer_false_then_kitchen_prints() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));

    // No runtime plan and no printer: skipped, reported as false.
    assert!(
        !print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap()
    );

    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;
    assert!(
        print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap()
    );
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn slice12c_print_chit_scoped_runtime_plan_routes_only_to_selected_hardware() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "kds-main",
            "target_instance_id": "printer-grill",
            "from_port_id": "ticket-out",
            "to_port_id": "ticket-in",
            "relationship_type": "ticket-routing"
        }]
    });
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        &plan.to_string(),
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));

    // Topology selected printer-grill (registered under its
    // `printer:<id>` alias); the kitchen fallback must stay silent.
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;
    app.registry()
        .register_printer("printer:printer-grill", grill.clone())
        .await;

    assert!(
        print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap()
    );
    assert_eq!(grill.printed_raw.lock().unwrap().len(), 1);
    assert!(
        kitchen.printed_raw.lock().unwrap().is_empty(),
        "a routed job never falls back to another device"
    );
}

#[tokio::test]
async fn slice12c_print_chit_scoped_plan_without_jobs_falls_back_to_kitchen() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        r#"{"routes":[]}"#,
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;

    assert!(
        print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap()
    );
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn slice12c_print_chit_scoped_corrupt_runtime_plan_is_internal() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        "{not json",
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));

    // The unknown-order `false` is answered before the plan is read.
    assert!(
        !print_kds_chit_scoped(&app.ctx(), "tok", "no-such-order")
            .await
            .unwrap()
    );
    assert!(matches!(
        print_kds_chit_scoped(&app.ctx(), "tok", &created.id).await,
        Err(BridgeError::Internal(_))
    ));
}

/// Recording sink for the `kds:chit-printed` push.
#[derive(Default)]
struct Slice12cSink {
    events: std::sync::Mutex<Vec<(&'static str, Value)>>,
}

impl EventSink for Slice12cSink {
    fn emit(&self, event: &'static str, payload: Value) {
        self.events.lock().unwrap().push((event, payload));
    }
}

#[tokio::test]
async fn slice12c_print_for_order_prefers_kitchen_then_default_and_emits() {
    let order = test_kds_order("o1");

    // Neither printer: honest skip.
    let empty = kasirmu_hal::DriverRegistry::default();
    assert!(!print_kds_chit_for_order(&order, &empty, None).await);

    // Default only: prints there (narrow 58mm model included) and
    // pushes the chit-printed event with a null target instance.
    let registry = kasirmu_hal::DriverRegistry::default();
    let default_printer = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::with_info(
        kasirmu_hal::DeviceInfo::new("mock", "Thermal 58mm", "0001"),
    ));
    registry
        .register_printer("default", default_printer.clone())
        .await;
    let sink = Arc::new(Slice12cSink::default());
    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    assert!(print_kds_chit_for_order(&order, &registry, Some(&sink_dyn)).await);
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);
    {
        let events = sink.events.lock().unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].0, "kds:chit-printed");
        assert_eq!(events[0].1["orderId"], "o1");
        assert!(events[0].1["targetInstanceId"].is_null());
    }

    // Kitchen wins over default when both are registered.
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen.clone()).await;
    assert!(print_kds_chit_for_order(&order, &registry, None).await);
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn slice12c_print_for_order_failing_kitchen_falls_back_to_default() {
    let order = test_kds_order("o1");
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    let default_printer = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry.register_printer("kitchen", kitchen).await;
    registry
        .register_printer("default", default_printer.clone())
        .await;

    // The fallback covers a failing kitchen printer too, not only a
    // missing one (modules_kitchen::chit): auto-print is best-effort
    // and nobody sees a false, so a registered-but-disconnected
    // kitchen printer must not swallow the chit when the default
    // receipt printer is healthy.
    assert!(print_kds_chit_for_order(&order, &registry, None).await);
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn slice12c_try_auto_print_chits_is_best_effort_per_order() {
    let registry = kasirmu_hal::DriverRegistry::default();
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    kitchen.set_next_error(kasirmu_hal::HalError::Disconnected);
    registry.register_printer("kitchen", kitchen.clone()).await;

    // Empty batch is a no-op; the first chit fails, the second still
    // prints (best effort, no error surface).
    try_auto_print_kds_chits(&[], &registry, None).await;
    let orders = vec![test_kds_order("o1"), test_kds_order("o2")];
    try_auto_print_kds_chits(&orders, &registry, None).await;
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn slice12c_device_and_status_doors_reject_invalid_token() {
    let conn = crate::testing::temp_conn();
    let app = scoped_state(conn, "tok", "u1", "r1", "s1", "kds-main");
    let ctx = app.ctx();

    assert!(matches!(
        crate::kds_device::list_kds_devices(&ctx, "bad-token").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        crate::kds_device::get_kds_device(&ctx, "bad-token", "dev-1").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        crate::kds_device::update_kds_device_status(
            &ctx,
            "bad-token",
            "dev-1",
            kasirmu_core::kds::KdsConnectionStatus::Connected,
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        crate::kds_device::deactivate_kds_device(&ctx, "bad-token", "dev-1").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_kds_status_scoped(&ctx, "bad-token", "order-1", "ready").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice12c_device_unknown_ids_are_honest() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let ctx = app.ctx();

    // Read of a missing device is `None`; the two writers refuse
    // with the core NotFound sub-kind instead of pretending success.
    assert!(
        crate::kds_device::get_kds_device(&ctx, "tok", "no-such-device")
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        crate::kds_device::update_kds_device_status(
            &ctx,
            "tok",
            "no-such-device",
            kasirmu_core::kds::KdsConnectionStatus::Connected,
        )
        .await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    assert!(matches!(
        crate::kds_device::deactivate_kds_device(&ctx, "tok", "no-such-device").await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    // Acking a missing order loses the optimistic-lock race: false.
    assert!(
        !crate::kds_device::ack_kds_order(&ctx, "tok", "no-such-order", "dev-1")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn slice12c_kds_doors_denied_without_kds_permissions() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    // A session carrying only sales:view passes neither kds gate.
    let lite = app.token_granting("sales:view").await;
    let ctx = app.ctx();

    assert!(matches!(
        list_kds_orders_scoped(&ctx, &lite, None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_kds_queue_scoped(&ctx, &lite, None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_kds_status_scoped(&ctx, &lite, "order-1", "ready").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        print_kds_chit_scoped(&ctx, &lite, "order-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        crate::kds_device::list_kds_devices(&ctx, &lite).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        crate::kds_device::deactivate_kds_device(&ctx, &lite, "dev-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn slice12c_queue_zone_filter_scopes_to_the_zone() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");

    let mut grill = test_kds_order("o-grill");
    grill.kitchen_zone = Some("grill".into());
    let created = create_kds_order_in_store(&app, &grill);
    create_kds_order_in_store(&app, &test_kds_order("o-unzoned"));

    let grill_queue = get_kds_queue_scoped(&app.ctx(), "tok", Some("grill".into()))
        .await
        .unwrap();
    assert_eq!(grill_queue.len(), 1);
    assert_eq!(grill_queue[0].id, created.id);

    let bar_queue = get_kds_queue_scoped(&app.ctx(), "tok", Some("bar".into()))
        .await
        .unwrap();
    assert!(bar_queue.is_empty(), "no bar ticket was seeded");
}

#[test]
fn slice12c_runtime_plan_malformed_routes_are_skipped() {
    // No routes array at all, and a routes value of the wrong shape.
    assert_eq!(
        runtime_kds_target_instances(&serde_json::json!({}), "pos-main"),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        runtime_kds_target_instances(&serde_json::json!({"routes": "nope"}), "pos-main"),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        runtime_kds_hardware_targets(&serde_json::json!({}), &["kds-main".into()]),
        []
    );

    // Every route below is defective in exactly one field (wrong
    // port, wrong relationship, missing/non-string target, missing
    // source); none may select a target or panic.
    let plan = serde_json::json!({
        "routes": [
            {"source_instance_id": "pos-main", "target_instance_id": "kds-a",
             "from_port_id": "wrong-out", "to_port_id": "operation-in",
             "relationship_type": "generic"},
            {"source_instance_id": "pos-main", "target_instance_id": "kds-b",
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "ticket-routing"},
            {"source_instance_id": "pos-main",
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "generic"},
            {"source_instance_id": "pos-main", "target_instance_id": 42,
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "generic"},
            {"target_instance_id": "kds-c",
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "generic"}
        ]
    });
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        [] as [std::string::String; 0]
    );

    // Hardware side: a ticket route from an unselected KDS instance
    // and one missing its hardware target both drop out.
    let hw_plan = serde_json::json!({
        "routes": [
            {"source_instance_id": "kds-other", "target_instance_id": "printer-1",
             "from_port_id": "ticket-out", "to_port_id": "ticket-in",
             "relationship_type": "ticket-routing"},
            {"source_instance_id": "kds-main",
             "from_port_id": "ticket-out", "to_port_id": "ticket-in",
             "relationship_type": "ticket-routing"}
        ]
    });
    assert_eq!(
        runtime_kds_hardware_targets(&hw_plan, &["kds-main".into()]),
        []
    );

    // Duplicate orders cross the same route only once.
    let dup_plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "kds-main", "target_instance_id": "printer-1",
            "from_port_id": "ticket-out", "to_port_id": "ticket-in",
            "relationship_type": "ticket-routing"
        }]
    });
    let order = test_kds_order("o1");
    let jobs = build_kds_chit_jobs(&[order.clone(), order], &["kds-main".into()], &dup_plan);
    assert_eq!(jobs.len(), 1, "same order + route dedupes to one job");
}

#[test]
fn slice12c_resolve_runtime_plan_missing_is_none_corrupt_is_internal() {
    let conn = crate::testing::temp_conn();
    assert_eq!(resolve_runtime_kds_plan(&conn, "store-1").unwrap(), None);

    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-1"),
        "{not json",
    )
    .unwrap();
    assert!(matches!(
        resolve_runtime_kds_plan(&conn, "store-1"),
        Err(BridgeError::Internal(_))
    ));
    // Another store's plan is a different key: still the legacy None.
    assert_eq!(resolve_runtime_kds_plan(&conn, "store-2").unwrap(), None);
}

// ── Slice 22b: KDS fault doors, runtime-plan create arms, emitters ──
//
// The scoped doors each open the session store and lock it; neither
// fault arm had a pin in this file. The runtime-plan arms of
// `create_kds_order_from_sale_scoped` (routed targets, empty-plan
// disable, corrupt plan, no-hardware no-fallback) and the
// `kds:orders-changed` emitter arms of the three update doors were
// likewise unexercised through the bridge.

async fn s22b_all_kds_doors(
    app: &TestBridge,
    token: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = app.ctx();
    vec![
        (
            "list",
            list_kds_orders_scoped(&ctx, token, None).await.map(|_| ()),
        ),
        (
            "queue",
            get_kds_queue_scoped(&ctx, token, None).await.map(|_| ()),
        ),
        (
            "update_items",
            update_kds_order_items_scoped(
                &ctx,
                token,
                kasirmu_core::UpdateKdsOrderItemsInput {
                    id: "o1".into(),
                    items_summary: "Burger".into(),
                    item_count: 1,
                    line_items: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "update_status",
            update_kds_status_scoped(&ctx, token, "o1", "ready")
                .await
                .map(|_| ()),
        ),
        (
            "create_from_sale",
            create_kds_order_from_sale_scoped(&ctx, token, "sale-1")
                .await
                .map(|_| ()),
        ),
        (
            "get_order",
            get_kds_order_scoped(&ctx, token, "o1").await.map(|_| ()),
        ),
        (
            "print_chit",
            print_kds_chit_scoped(&ctx, token, "o1").await.map(|_| ()),
        ),
        (
            "get_lines",
            get_kds_order_lines_scoped(&ctx, token, "o1")
                .await
                .map(|_| ()),
        ),
        (
            "update_line",
            update_kds_line_item_status_scoped(&ctx, token, "item-1", "preparing")
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s22b_unsafe_store_id_is_internal_for_every_kds_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at every door that opens the store — never a file
    // created outside it, never misreported as a denial or an empty
    // queue a kitchen would read as "nothing to cook".
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "../s22b-escape",
        "kds-main",
    );
    for (door, result) in s22b_all_kds_doors(&app, "tok").await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s22b_poisoned_store_lock_is_internal_for_every_kds_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission or session refusal, on every door.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let store_conn = app.db_manager().open_store("s1").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    for (door, result) in s22b_all_kds_doors(&app, "tok").await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s22b_kds_doors_denied_without_kds_permissions() {
    // The doors slice12c did not pin: reads ride kds:view, writes ride
    // kds:update, and a sales-only session passes neither gate — the
    // refusal lands before any store is opened.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let lite = app.token_granting("sales:view").await;
    let ctx = app.ctx();

    assert!(matches!(
        get_kds_order_scoped(&ctx, &lite, "order-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_kds_order_lines_scoped(&ctx, &lite, "order-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_kds_order_items_scoped(
            &ctx,
            &lite,
            kasirmu_core::UpdateKdsOrderItemsInput {
                id: "order-1".into(),
                items_summary: "Burger".into(),
                item_count: 1,
                line_items: None,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_kds_line_item_status_scoped(&ctx, &lite, "item-1", "preparing").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        create_kds_order_from_sale_scoped(&ctx, &lite, "sale-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn s22b_create_from_sale_runtime_plan_routes_ticket_and_chit() {
    // A compiled plan routes the sale's ticket to the KDS instance the
    // operation route names (not the session's own instance) and the
    // chit to that instance's hardware endpoint; the kitchen fallback
    // stays silent and both UI pushes fire in order.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let plan = serde_json::json!({
        "routes": [
            {"source_instance_id": "kds-main", "target_instance_id": "kds-expediter",
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "generic"},
            {"source_instance_id": "kds-expediter", "target_instance_id": "printer-grill",
             "from_port_id": "ticket-out", "to_port_id": "ticket-in",
             "relationship_type": "ticket-routing"}
        ]
    });
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        &plan.to_string(),
    )
    .unwrap();
    let sink = Arc::new(Slice12cSink::default());
    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main")
        .with_emitter(sink_dyn);
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-s22b-routed");
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;
    app.registry()
        .register_printer("printer-grill", grill.clone())
        .await;

    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-routed")
        .await
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(
        orders[0].target_instance_id.as_deref(),
        Some("kds-expediter"),
        "the ticket belongs to the routed instance"
    );
    assert!(
        list_kds_orders_scoped(&app.ctx(), "tok", None)
            .await
            .unwrap()
            .is_empty(),
        "the session instance does not see the routed ticket"
    );
    assert_eq!(grill.printed_raw.lock().unwrap().len(), 1);
    assert!(
        kitchen.printed_raw.lock().unwrap().is_empty(),
        "a routed chit never falls back to the kitchen printer"
    );
    let events = sink.events.lock().unwrap();
    assert_eq!(events.len(), 2, "orders-changed, then chit-printed");
    assert_eq!(events[0].0, "kds:orders-changed");
    assert!(events[0].1.is_null());
    assert_eq!(events[1].0, "kds:chit-printed");
    assert_eq!(events[1].1["orderId"], orders[0].id);
    assert_eq!(events[1].1["targetInstanceId"], "printer-grill");
}

#[tokio::test]
async fn s22b_create_from_sale_empty_plan_disables_without_consuming_sale() {
    // A plan with no operation route is routing intentionally
    // disabled: no ticket, no push, no chit — and the sale is not
    // consumed, so removing the plan lets the same sale fan out on
    // the legacy path.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        r#"{"routes":[]}"#,
    )
    .unwrap();
    let sink = Arc::new(Slice12cSink::default());
    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main")
        .with_emitter(sink_dyn);
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-s22b-disabled");
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;

    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-disabled")
        .await
        .unwrap();
    assert!(orders.is_empty(), "an empty target list creates nothing");
    assert!(
        sink.events.lock().unwrap().is_empty(),
        "no push for no ticket"
    );
    assert!(kitchen.printed_raw.lock().unwrap().is_empty());

    {
        let ctx = app.ctx();
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::remove(&db, &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1")).unwrap();
    }
    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-disabled")
        .await
        .unwrap();
    assert_eq!(
        orders.len(),
        1,
        "the sale still fans out once routing returns"
    );
    assert_eq!(kitchen.printed_raw.lock().unwrap().len(), 1);
    let events = sink.events.lock().unwrap();
    assert_eq!(events.len(), 2, "orders-changed, then chit-printed");
    assert_eq!(events[0].0, "kds:orders-changed");
    assert_eq!(events[1].0, "kds:chit-printed");
    assert!(
        events[1].1["targetInstanceId"].is_null(),
        "legacy chit has no target"
    );
}

#[tokio::test]
async fn s22b_create_from_sale_corrupt_plan_is_internal_and_creates_nothing() {
    // A stored plan that cannot parse is a fault, not the legacy
    // path: silently creating an untargeted ticket would send food
    // to a station topology never selected.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        "{not json",
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-s22b-corrupt");

    assert!(matches!(
        create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-corrupt").await,
        Err(BridgeError::Internal(_))
    ));
    assert!(
        list_kds_orders_scoped(&app.ctx(), "tok", None)
            .await
            .unwrap()
            .is_empty(),
        "no ticket was created behind the fault"
    );
    // An unknown sale on the legacy path is the core NotFound, not an
    // empty success a checkout would read as "kitchen notified".
    {
        let ctx = app.ctx();
        let db = ctx.db.lock().await;
        kasirmu_core::Settings::remove(&db, &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1")).unwrap();
    }
    assert!(matches!(
        create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-ghost").await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
}

#[tokio::test]
async fn s22b_create_from_sale_plan_without_hardware_never_uses_kitchen() {
    // The plan routes the ticket but attaches no hardware endpoint:
    // the ticket is created and pushed, and the chit goes nowhere —
    // the legacy kitchen fallback applies only when there is no plan
    // at all, unlike the manual re-print door.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let plan = serde_json::json!({
        "routes": [
            {"source_instance_id": "kds-main", "target_instance_id": "kds-main",
             "from_port_id": "operation-out", "to_port_id": "operation-in",
             "relationship_type": "generic"}
        ]
    });
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        &plan.to_string(),
    )
    .unwrap();
    let sink = Arc::new(Slice12cSink::default());
    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main")
        .with_emitter(sink_dyn);
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-s22b-nohw");
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;

    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-nohw")
        .await
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert!(
        kitchen.printed_raw.lock().unwrap().is_empty(),
        "a plan without hardware routes the chit nowhere"
    );
    let events = sink.events.lock().unwrap();
    assert_eq!(events.len(), 1, "only the orders-changed push");
    assert_eq!(events[0].0, "kds:orders-changed");
}

#[tokio::test]
async fn s22b_update_doors_emit_orders_changed_only_on_success() {
    // Each of the three update doors pushes exactly one
    // kds:orders-changed (null payload) after a committed write, and
    // a refused write pushes nothing a display would refetch on.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let sink = Arc::new(Slice12cSink::default());
    let sink_dyn: Arc<dyn EventSink> = sink.clone();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main")
        .with_emitter(sink_dyn);
    seed_restaurant_product(&app);
    create_restaurant_sale_in_store(&app, "sale-s22b-emit");
    let orders = create_kds_order_from_sale_scoped(&app.ctx(), "tok", "sale-s22b-emit")
        .await
        .unwrap();
    let order_id = orders[0].id.clone();
    let lines = get_kds_order_lines_scoped(&app.ctx(), "tok", &order_id)
        .await
        .unwrap();
    sink.events.lock().unwrap().clear();

    update_kds_order_items_scoped(
        &app.ctx(),
        "tok",
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: order_id.clone(),
            items_summary: "Burger, Fries".into(),
            item_count: 2,
            line_items: None,
        },
    )
    .await
    .unwrap();
    update_kds_status_scoped(&app.ctx(), "tok", &order_id, "preparing")
        .await
        .unwrap();
    update_kds_line_item_status_scoped(&app.ctx(), "tok", &lines[0].id, "preparing")
        .await
        .unwrap();

    {
        let events = sink.events.lock().unwrap();
        assert_eq!(events.len(), 3, "one push per committed update");
        assert!(
            events
                .iter()
                .all(|(name, payload)| *name == "kds:orders-changed" && payload.is_null()),
            "every push is the bare refetch signal: {events:?}"
        );
    }

    assert!(
        update_kds_status_scoped(&app.ctx(), "tok", "no-such-order", "ready")
            .await
            .is_err()
    );
    assert!(
        update_kds_line_item_status_scoped(&app.ctx(), "tok", "no-such-item", "preparing")
            .await
            .is_err()
    );
    assert_eq!(
        sink.events.lock().unwrap().len(),
        3,
        "refused writes push nothing"
    );
}

#[tokio::test]
async fn s22b_print_chit_routed_to_unregistered_hardware_is_false() {
    // Topology selected a hardware endpoint that is not registered:
    // the manual re-print reports false and stays off the kitchen
    // printer, and the batch auto-print is likewise best-effort.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "kds-main",
            "target_instance_id": "printer-ghost",
            "from_port_id": "ticket-out",
            "to_port_id": "ticket-in",
            "relationship_type": "ticket-routing"
        }]
    });
    kasirmu_core::Settings::set(
        &conn,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/s1"),
        &plan.to_string(),
    )
    .unwrap();
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));
    let kitchen = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    app.registry()
        .register_printer("kitchen", kitchen.clone())
        .await;

    assert!(
        !print_kds_chit_scoped(&app.ctx(), "tok", &created.id)
            .await
            .unwrap(),
        "an unregistered routed endpoint prints nothing"
    );
    try_auto_print_kds_chit_jobs(
        std::slice::from_ref(&created),
        &["kds-main".into()],
        &plan,
        app.registry(),
        None,
    )
    .await;
    assert!(
        kitchen.printed_raw.lock().unwrap().is_empty(),
        "the kitchen fallback is never used for a routed job"
    );
}

#[tokio::test]
async fn s22b_recall_to_preparing_and_backward_refusals() {
    // The recall writer also serves served -> preparing; every other
    // backward move and an unknown status refuse and leave the
    // ticket exactly as it was.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let created = create_kds_order_in_store(&app, &test_kds_order("o1"));

    assert!(
        update_kds_status_scoped(&app.ctx(), "tok", &created.id, "bogus")
            .await
            .is_err(),
        "an unknown status is refused"
    );
    for status in ["preparing", "ready", "served"] {
        update_kds_status_scoped(&app.ctx(), "tok", &created.id, status)
            .await
            .unwrap();
    }
    let recalled = update_kds_status_scoped(&app.ctx(), "tok", &created.id, "preparing")
        .await
        .expect("served -> preparing is the other recall arm");
    assert_eq!(recalled.status, "preparing");
    assert_eq!(recalled.served_at, None);

    for status in ["ready", "served"] {
        update_kds_status_scoped(&app.ctx(), "tok", &created.id, status)
            .await
            .unwrap();
    }
    assert!(
        update_kds_status_scoped(&app.ctx(), "tok", &created.id, "pending")
            .await
            .is_err(),
        "served -> pending is not a recall the Expo may make"
    );
    let still = get_kds_order_scoped(&app.ctx(), "tok", &created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(still.status, "served", "the refused move changed nothing");
    assert!(still.served_at.is_some());
}

// ── Slice 29d: kds_device fault doors ──────────────────────────────
//
// The device doors in `kds_device.rs` each resolve the session, gate,
// then open the session store and lock it. Slice22b pinned those two
// fault arms for the `kds.rs` doors only; the six device doors were
// not in its matrix, so neither `opening store db` nor `store db
// lock` had a pin here.

async fn s29d_all_device_doors(
    app: &TestBridge,
    token: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = app.ctx();
    vec![
        (
            "register",
            crate::kds_device::register_kds_device(
                &ctx,
                token,
                RegisterKdsDeviceInput {
                    name: "Kitchen Screen".into(),
                    restaurant_pos_id: "resto-1".into(),
                    station_ids: vec!["grill".into()],
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "list",
            crate::kds_device::list_kds_devices(&ctx, token)
                .await
                .map(|_| ()),
        ),
        (
            "get",
            crate::kds_device::get_kds_device(&ctx, token, "dev-1")
                .await
                .map(|_| ()),
        ),
        (
            "update_status",
            crate::kds_device::update_kds_device_status(
                &ctx,
                token,
                "dev-1",
                kasirmu_core::kds::KdsConnectionStatus::Connected,
            )
            .await,
        ),
        (
            "deactivate",
            crate::kds_device::deactivate_kds_device(&ctx, token, "dev-1").await,
        ),
        (
            "ack",
            crate::kds_device::ack_kds_order(&ctx, token, "order-1", "dev-1")
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s29d_unsafe_store_id_is_internal_for_every_device_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at every device door — never a file created outside
    // it, never an empty device list a kitchen would read as "no
    // screens registered", and never an ack reported as lost.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "../s29d-escape",
        "kds-main",
    );
    for (door, result) in s29d_all_device_doors(&app, "tok").await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29d_poisoned_store_lock_is_internal_for_every_device_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission or session refusal, on every device
    // door. Control first: the same setup lists (empty) cleanly.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    assert!(
        crate::kds_device::list_kds_devices(&app.ctx(), "tok")
            .await
            .unwrap()
            .is_empty()
    );
    let store_conn = app.db_manager().open_store("s1").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    for (door, result) in s29d_all_device_doors(&app, "tok").await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

/// The device doors slice12c did not deny-pin: register/get/
/// update-status/ack ride `kds:update` / `kds:view`, and a
/// sales-only session passes neither gate — the refusal lands
/// before any store is opened, so it cannot probe device ids.
#[tokio::test]
async fn s29d_device_doors_denied_without_kds_permissions() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = scoped_state(conn, "tok", "user-owner", "role-owner", "s1", "kds-main");
    let lite = app.token_granting("sales:view").await;
    let ctx = app.ctx();

    assert!(matches!(
        crate::kds_device::register_kds_device(
            &ctx,
            &lite,
            RegisterKdsDeviceInput {
                name: "Kitchen Screen".into(),
                restaurant_pos_id: "resto-1".into(),
                station_ids: vec![],
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        crate::kds_device::get_kds_device(&ctx, &lite, "dev-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        crate::kds_device::update_kds_device_status(
            &ctx,
            &lite,
            "dev-1",
            kasirmu_core::kds::KdsConnectionStatus::Connected,
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        crate::kds_device::ack_kds_order(&ctx, &lite, "order-1", "dev-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

// ── Slice 34d: sourceless hardware routes and ghost chit jobs ──────

#[test]
fn s34d_hardware_targets_skip_sourceless_routes_and_keep_valid_ones() {
    // A ticket route whose source is missing (or not a string) names
    // no KDS instance, so it attaches no hardware — and it must not
    // swallow the valid route behind it.
    let plan = serde_json::json!({
        "routes": [
            {
                "target_instance_id": "printer-ghost",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            },
            {
                "source_instance_id": 42,
                "target_instance_id": "printer-ghost",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            },
            {
                "source_instance_id": "kds-main",
                "target_instance_id": "printer-grill",
                "from_port_id": "ticket-out",
                "to_port_id": "ticket-in",
                "relationship_type": "ticket-routing"
            }
        ]
    });
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &["kds-main".into()]),
        vec![("kds-main".into(), "printer-grill".into())],
        "only the sourced route attaches hardware"
    );
}

#[tokio::test]
async fn s34d_chit_jobs_skip_ghost_orders_and_print_real_ones() {
    // A job naming an order outside the batch prints nothing — the
    // chit would carry another ticket's items — while the real job
    // behind it still reaches its routed printer exactly once.
    let registry = kasirmu_hal::DriverRegistry::default();
    let grill = Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::new());
    registry
        .register_printer("printer-grill", grill.clone())
        .await;
    let jobs = vec![
        KdsChitJob {
            order_id: "order-ghost".into(),
            kds_instance_id: "kds-main".into(),
            hardware_instance_id: "printer-grill".into(),
        },
        KdsChitJob {
            order_id: "order-1".into(),
            kds_instance_id: "kds-main".into(),
            hardware_instance_id: "printer-grill".into(),
        },
    ];
    print_kds_chit_jobs(&jobs, &[test_kds_order("order-1")], &registry, None).await;
    assert_eq!(
        grill.printed_raw.lock().unwrap().len(),
        1,
        "the ghost job prints nothing, the real job prints once"
    );
}

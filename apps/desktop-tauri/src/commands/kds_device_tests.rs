//! Tests for the desktop KDS-device command shim.
//!
//! The six doors resolve the SESSION STORE, so the fixture opens store-a
//! through the manager and seeds a terminal there (the kds_devices
//! restaurant_pos_id FK points at terminals.id in that same store db).

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use tauri::Manager as _;

fn seeded_state() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    for (id, role) in [("user-owner", "role-owner"), ("user-lite", "role-lite")] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, role],
        )
        .unwrap();
    }
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let store = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = store.lock().unwrap();
    db.execute(
        "INSERT INTO terminals (id, name, device_id) VALUES ('terminal-1', 'Restaurant POS', 'dev-terminal-1')",
        [],
    )
    .unwrap();
    // One pending KDS ticket for the ack door: kds_orders.sale_id carries an
    // FK, so the sale row has to exist first.
    db.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-1', 'completed', 50000, 'IDR', 1, '2026-12-29T00:00:00.000Z', '2026-12-29T00:00:00.000Z')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count, notes)
         VALUES ('order-1', 'sale-1', 'pending', '2x Nasi Goreng', 2, '')",
        [],
    )
    .unwrap();
    app
}

fn session(app: &tauri::App<tauri::test::MockRuntime>, token: &str, user: &str, role: &str) {
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
                "inst-1".into(),
                "restaurant-pos".into(),
                None,
                0,
            ),
        );
}

fn input(name: &str) -> RegisterKdsDeviceInput {
    RegisterKdsDeviceInput {
        name: name.into(),
        restaurant_pos_id: "terminal-1".into(),
        station_ids: vec!["grill".into()],
    }
}

#[tokio::test]
async fn register_list_and_get_answer_the_store_rows() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");

    let device = register_kds_device_scoped("owner-tok".into(), input("Expo Screen"), app.state())
        .await
        .unwrap();
    assert_eq!(device.name, "Expo Screen");
    assert_eq!(device.restaurant_pos_id, "terminal-1");
    assert!(device.is_active, "a fresh device is enrolled");
    assert_eq!(device.connection_status, KdsConnectionStatus::Disconnected);
    assert!(device.last_seen_at.is_none(), "never connected yet");
    assert_eq!(device.station_ids, vec!["grill".to_string()]);

    let listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, device.id);

    let fetched = get_kds_device_scoped("owner-tok".into(), device.id.clone(), app.state())
        .await
        .unwrap()
        .expect("the registered device is readable");
    assert_eq!(fetched.id, device.id);

    let missing = get_kds_device_scoped("owner-tok".into(), "no-such".into(), app.state())
        .await
        .unwrap();
    assert!(missing.is_none(), "an unknown device is None, not an error");
}

#[tokio::test]
async fn status_changes_stamp_last_seen_and_deactivate_is_a_soft_delete() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");
    let device = register_kds_device_scoped("owner-tok".into(), input("Kitchen A"), app.state())
        .await
        .unwrap();

    update_kds_device_status_scoped(
        "owner-tok".into(),
        device.id.clone(),
        KdsConnectionStatus::Connected,
        app.state(),
    )
    .await
    .unwrap();
    let connected = get_kds_device_scoped("owner-tok".into(), device.id.clone(), app.state())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(connected.connection_status, KdsConnectionStatus::Connected);
    assert!(
        connected.last_seen_at.is_some(),
        "Connected stamps last_seen_at"
    );

    update_kds_device_status_scoped(
        "owner-tok".into(),
        device.id.clone(),
        KdsConnectionStatus::Stale,
        app.state(),
    )
    .await
    .unwrap();
    let stale = get_kds_device_scoped("owner-tok".into(), device.id.clone(), app.state())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stale.connection_status, KdsConnectionStatus::Stale);
    assert!(
        stale.last_seen_at.is_none(),
        "only Connected stamps the clock; the other statuses clear it"
    );

    deactivate_kds_device_scoped("owner-tok".into(), device.id.clone(), app.state())
        .await
        .unwrap();
    let deactivated = get_kds_device_scoped("owner-tok".into(), device.id.clone(), app.state())
        .await
        .unwrap()
        .unwrap();
    assert!(!deactivated.is_active, "deactivation is soft");
    let still_listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(still_listed.len(), 1, "the row is retained for audit");

    for missing in [
        update_kds_device_status_scoped(
            "owner-tok".into(),
            "no-such".into(),
            KdsConnectionStatus::Connected,
            app.state(),
        )
        .await
        .map(|_| ()),
        deactivate_kds_device_scoped("owner-tok".into(), "no-such".into(), app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(&missing, Err(AppError::Core { message, .. }) if message.contains("not found")),
            "an unknown device is a typed not-found: {missing:?}"
        );
    }
}

#[tokio::test]
async fn ack_advances_once_and_reports_the_race_as_false() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");

    let acked = ack_kds_order_scoped(
        "owner-tok".into(),
        "order-1".into(),
        "device-1".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert!(acked, "the pending ticket advances");

    let raced = ack_kds_order_scoped(
        "owner-tok".into(),
        "order-1".into(),
        "device-2".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert!(!raced, "another device already won: false, not an error");

    let unknown = ack_kds_order_scoped(
        "owner-tok".into(),
        "no-such".into(),
        "device-1".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert!(!unknown, "an unknown ticket is also false");
}

#[tokio::test]
async fn every_door_gates_on_the_kds_permissions() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");
    session(&app, "lite-tok", "user-lite", "role-lite");
    let device = register_kds_device_scoped("owner-tok".into(), input("Gated"), app.state())
        .await
        .unwrap();

    // kds:view covers the two reads, kds:update the four writes; the lite role
    // holds neither.
    for refused in [
        list_kds_devices_scoped("lite-tok".into(), app.state())
            .await
            .map(|_| ()),
        get_kds_device_scoped("lite-tok".into(), device.id.clone(), app.state())
            .await
            .map(|_| ()),
        register_kds_device_scoped("lite-tok".into(), input("Nope"), app.state())
            .await
            .map(|_| ()),
        update_kds_device_status_scoped(
            "lite-tok".into(),
            device.id.clone(),
            KdsConnectionStatus::Connected,
            app.state(),
        )
        .await
        .map(|_| ()),
        deactivate_kds_device_scoped("lite-tok".into(), device.id.clone(), app.state())
            .await
            .map(|_| ()),
        ack_kds_order_scoped(
            "lite-tok".into(),
            "order-1".into(),
            "device-1".into(),
            app.state(),
        )
        .await
        .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(AppError::PermissionDenied(_))),
            "kds:view/update is the gate: {refused:?}"
        );
    }

    let ghost = list_kds_devices_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

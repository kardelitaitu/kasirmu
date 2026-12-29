//! Tests for the mobile KDS-device command shims.
//!
//! The tablet registers only the two doors the renderer reaches
//! (`register_kds_device_scoped`, `list_kds_devices_scoped`); the other
//! four desktop doors are deliberately unregistered scoped orphans here.
//! Both doors resolve the SESSION STORE, so the fixture opens store-a and
//! store-b through the manager and seeds terminals there (the kds_devices
//! restaurant_pos_id FK points at terminals.id in that same store db).
//! Identities and roles live in the global DB the permission gate reads.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::kds::KdsConnectionStatus;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

fn seeded_state() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-update', 'Update', 'KDS update only', '[\"kds:update\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-updater', 'updater', 'hash', 'Updater', 'role-update', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    for (store_id, terminals) in [
        ("store-a", &["terminal-1", "terminal-2"][..]),
        ("store-b", &["terminal-1"][..]),
    ] {
        let store = app
            .state::<AppState>()
            .db_manager
            .open_store(store_id)
            .unwrap();
        let db = store.lock().unwrap();
        for terminal in terminals {
            db.execute(
                "INSERT INTO terminals (id, name, device_id) VALUES (?1, ?1, ?2)",
                rusqlite::params![terminal, format!("dev-{terminal}")],
            )
            .unwrap();
        }
    }
    for (token, user, role, terminal, store_id) in [
        (
            "owner-tok",
            "user-owner",
            "role-owner",
            "terminal-1",
            "store-a",
        ),
        (
            "owner-t2-tok",
            "user-owner",
            "role-owner",
            "terminal-2",
            "store-a",
        ),
        (
            "owner-b-tok",
            "user-owner",
            "role-owner",
            "terminal-1",
            "store-b",
        ),
        (
            "viewer-tok",
            "user-viewer",
            "role-view",
            "terminal-1",
            "store-a",
        ),
        (
            "updater-tok",
            "user-updater",
            "role-update",
            "terminal-1",
            "store-a",
        ),
        (
            "lite-tok",
            "user-lite",
            "role-lite",
            "terminal-1",
            "store-a",
        ),
        (
            "trashed-tok",
            "user-trashed",
            "role-owner",
            "terminal-1",
            "store-a",
        ),
        ("off-tok", "user-off", "role-owner", "terminal-1", "store-a"),
    ] {
        session(&app, token, user, role, terminal, store_id);
    }
    app
}

fn session(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
    user: &str,
    role: &str,
    terminal: &str,
    store_id: &str,
) {
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                terminal.into(),
                store_id.into(),
                "inst-1".into(),
                "restaurant-pos".into(),
                None,
                0,
            ),
        );
}

fn input(name: &str, restaurant_pos_id: &str) -> RegisterKdsDeviceInput {
    RegisterKdsDeviceInput {
        name: name.into(),
        restaurant_pos_id: restaurant_pos_id.into(),
        station_ids: vec!["grill".into()],
    }
}

#[tokio::test]
async fn register_then_list_answers_the_session_pos_rows_in_name_order() {
    let app = seeded_state();

    let empty = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(empty.is_empty(), "nothing enrolled yet: {empty:?}");

    let expo = register_kds_device_scoped(
        "owner-tok".into(),
        input("Expo Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(expo.name, "Expo Screen");
    assert_eq!(expo.restaurant_pos_id, "terminal-1");
    assert!(expo.is_active, "a fresh device is enrolled");
    assert_eq!(expo.connection_status, KdsConnectionStatus::Disconnected);
    assert!(expo.last_seen_at.is_none(), "never connected yet");
    assert_eq!(expo.station_ids, vec!["grill".to_string()]);

    let bar = register_kds_device_scoped(
        "owner-tok".into(),
        input("Bar Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();

    let listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    let names: Vec<&str> = listed.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Bar Screen", "Expo Screen"], "ordered by name");
    assert_eq!(listed[0].id, bar.id);
    assert_eq!(listed[1].id, expo.id);
}

#[tokio::test]
async fn list_is_scoped_to_the_session_pos_not_the_whole_store() {
    let app = seeded_state();
    let other_pos = register_kds_device_scoped(
        "owner-tok".into(),
        input("Expo Screen", "terminal-2"),
        app.state(),
    )
    .await
    .unwrap();

    let mine = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(
        mine.is_empty(),
        "a device enrolled for terminal-2 is not terminal-1's to list: {mine:?}"
    );

    let theirs = list_kds_devices_scoped("owner-t2-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].id, other_pos.id);

    // A session carrying an explicit restaurant_pos_id lists that POS even
    // when its terminal_id names another terminal.
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            "resto-tok".into(),
            SessionContext::new_with_restaurant_pos(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                "store-a".into(),
                "inst-1".into(),
                "restaurant-pos".into(),
                None,
                0,
                Some("terminal-2".into()),
            ),
        );
    let resto = list_kds_devices_scoped("resto-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(resto.len(), 1, "restaurant_pos_id wins over terminal_id");
    assert_eq!(resto[0].id, other_pos.id);
}

#[tokio::test]
async fn devices_do_not_cross_the_session_store_boundary() {
    let app = seeded_state();
    let in_a = register_kds_device_scoped(
        "owner-tok".into(),
        input("Expo Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();

    let in_b_list = list_kds_devices_scoped("owner-b-tok".into(), app.state())
        .await
        .unwrap();
    assert!(
        in_b_list.is_empty(),
        "store-b sees none of store-a: {in_b_list:?}"
    );

    // The same name under the same POS id is a different device in store-b:
    // the uniqueness guard is per store database, not global.
    let in_b = register_kds_device_scoped(
        "owner-b-tok".into(),
        input("Expo Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();
    assert_ne!(in_b.id, in_a.id);

    let a_list = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(a_list.len(), 1);
    assert_eq!(a_list[0].id, in_a.id);
}

#[tokio::test]
async fn the_two_doors_gate_on_distinct_kds_permissions() {
    let app = seeded_state();

    for ghost in [
        list_kds_devices_scoped("ghost".into(), app.state())
            .await
            .map(|_| ()),
        register_kds_device_scoped("ghost".into(), input("Nope", "terminal-1"), app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(ghost, Err(AppError::InvalidSession)),
            "unknown token: {ghost:?}"
        );
    }

    for refused in [
        list_kds_devices_scoped("lite-tok".into(), app.state())
            .await
            .map(|_| ()),
        register_kds_device_scoped("lite-tok".into(), input("Nope", "terminal-1"), app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(AppError::PermissionDenied(_))),
            "neither kds grant: {refused:?}"
        );
    }

    // kds:view alone reads but cannot enrol; kds:update alone enrols but
    // cannot read. Swapping the two gates breaks exactly one arm each.
    let viewed = list_kds_devices_scoped("viewer-tok".into(), app.state())
        .await
        .unwrap();
    assert!(viewed.is_empty());
    let viewer_write = register_kds_device_scoped(
        "viewer-tok".into(),
        input("Nope", "terminal-1"),
        app.state(),
    )
    .await;
    assert!(
        matches!(viewer_write, Err(AppError::PermissionDenied(_))),
        "kds:view is not kds:update: {viewer_write:?}"
    );

    register_kds_device_scoped(
        "updater-tok".into(),
        input("Expo Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();
    let updater_read = list_kds_devices_scoped("updater-tok".into(), app.state()).await;
    assert!(
        matches!(updater_read, Err(AppError::PermissionDenied(_))),
        "kds:update is not kds:view: {updater_read:?}"
    );

    let listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "only the granted enrolment persisted");
    assert_eq!(listed[0].name, "Expo Screen");
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_enrol_or_list() {
    // The trashed-but-active class: the session predates the trash and
    // is_active is still 1. The bridge permission gate re-reads the live
    // roster (deleted_at AND is_active), so both holders deny with the
    // uniform inactive message rather than enrolling a kitchen display.
    let app = seeded_state();

    for token in ["trashed-tok", "off-tok"] {
        let listed = list_kds_devices_scoped(token.into(), app.state()).await;
        assert!(
            matches!(&listed, Err(AppError::PermissionDenied(msg)) if msg == "user is inactive"),
            "{token} must not list devices: {listed:?}"
        );
        let enrolled = register_kds_device_scoped(
            token.into(),
            input("Expo Screen", "terminal-1"),
            app.state(),
        )
        .await;
        assert!(
            matches!(&enrolled, Err(AppError::PermissionDenied(msg)) if msg == "user is inactive"),
            "{token} must not enrol a device: {enrolled:?}"
        );
    }

    let listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(listed.is_empty(), "refused enrolments persist nothing");
}

#[tokio::test]
async fn invalid_and_duplicate_enrolments_are_refused_and_persist_nothing() {
    let app = seeded_state();
    register_kds_device_scoped(
        "owner-tok".into(),
        input("Expo Screen", "terminal-1"),
        app.state(),
    )
    .await
    .unwrap();

    let mut blank_station = input("Bar Screen", "terminal-1");
    blank_station.station_ids = vec!["".into()];
    for (label, bad) in [
        (
            "duplicate name for the POS",
            input("Expo Screen", "terminal-1"),
        ),
        ("blank name", input("", "terminal-1")),
        ("padded name", input(" Expo Screen", "terminal-1")),
        ("blank restaurant_pos_id", input("Bar Screen", "")),
        (
            "padded restaurant_pos_id",
            input("Bar Screen", " terminal-1"),
        ),
        (
            "unknown restaurant_pos_id",
            input("Bar Screen", "terminal-ghost"),
        ),
        ("blank station id", blank_station),
    ] {
        let refused = register_kds_device_scoped("owner-tok".into(), bad, app.state()).await;
        assert!(
            matches!(refused, Err(AppError::Core { .. })),
            "{label} must be a typed core refusal: {refused:?}"
        );
    }

    // The same name under a different POS in the same store is legitimate.
    register_kds_device_scoped(
        "owner-tok".into(),
        input("Expo Screen", "terminal-2"),
        app.state(),
    )
    .await
    .unwrap();

    let listed = list_kds_devices_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "only the first enrolment is terminal-1's");
    assert_eq!(listed[0].name, "Expo Screen");
}

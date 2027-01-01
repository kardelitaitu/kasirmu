//! Tests for the desktop weight-scale shim.
//!
//! Both doors go straight to the HAL registry: an empty register yields
//! Ok(None) for a read and an empty list for the snapshot, which is the
//! "no scale attached" state a register terminal renders. The gates are
//! checked from the refusing side, where no device is ever touched.
//!
//! The two doors do NOT share one permission: reading a weight takes
//! `sales:process` (checkout weighing) or `inventory:view` (stock
//! weighing), while listing devices takes `settings:read` (Settings
//! hardware view, since the list discloses device serials) or
//! `sales:process`. The exact-permission cases below pin that
//! asymmetry, so a swapped constant on either door fails here.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const STORE: &str = "store-a";

fn scale_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-scale-lite', 'Scale Lite', 'No weighing grant', '["reports:view"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-scale-sales', 'Scale Sales', 'Checkout weighing only',
                   '["sales:process"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-scale-stock', 'Scale Stock', 'Stock weighing only',
                   '["inventory:view"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-scale-settings', 'Scale Settings', 'Hardware view only',
                   '["settings:read"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-lite', 'scale-lite', 'hash', 'Lite', 'role-scale-lite', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-sales', 'scale-sales', 'hash', 'Sales', 'role-scale-sales', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-stock', 'scale-stock', 'hash', 'Stock', 'role-scale-stock', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-settings', 'scale-settings', 'hash', 'Settings',
                   'role-scale-settings', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-trashed', 'scale-trashed', 'hash', 'Trashed',
                   'role-scale-sales', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-inactive', 'scale-inactive', 'hash', 'Inactive',
                   'role-scale-sales', 0,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    // Trashed after login: deleted_at set, is_active still 1. The
    // session below stays in the map exactly as a live login's would
    // until eviction; the gate must refuse on holder liveness, not
    // act on the stale session.
    conn.execute(
        "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' \
         WHERE id = 'user-scale-trashed'",
        [],
    )
    .unwrap();
    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            ("owner-token", "user-owner", "role-owner"),
            ("lite-token", "user-scale-lite", "role-scale-lite"),
            ("sales-token", "user-scale-sales", "role-scale-sales"),
            ("stock-token", "user-scale-stock", "role-scale-stock"),
            (
                "settings-token",
                "user-scale-settings",
                "role-scale-settings",
            ),
            ("trashed-token", "user-scale-trashed", "role-scale-sales"),
            ("inactive-token", "user-scale-inactive", "role-scale-sales"),
        ] {
            sessions.insert(
                token.into(),
                SessionContext::new(
                    user.into(),
                    role.into(),
                    "terminal-1".into(),
                    STORE.into(),
                    "inst-1".into(),
                    "store-pos".into(),
                    None,
                    0,
                ),
            );
        }
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[tokio::test]
async fn an_empty_register_answers_no_scale_and_no_devices() {
    let app = scale_app();
    let state = app.state::<AppState>();

    let weight = read_scale_weight_scoped("owner-token".into(), state.clone())
        .await
        .expect("an empty register is a defined state, not an error");
    assert!(weight.is_none(), "no scale is bound in this fixture");

    let devices = list_scale_devices_scoped("owner-token".into(), state.clone())
        .await
        .expect("the snapshot answers empty");
    assert_eq!(devices.len(), 0);
}

#[tokio::test]
async fn both_doors_refuse_a_session_without_a_weighing_grant() {
    let app = scale_app();
    let state = app.state::<AppState>();

    let read = read_scale_weight_scoped("lite-token".into(), state.clone()).await;
    assert!(
        matches!(read, Err(AppError::PermissionDenied(_))),
        "{read:?}"
    );

    let listed = list_scale_devices_scoped("lite-token".into(), state.clone()).await;
    assert!(
        matches!(listed, Err(AppError::PermissionDenied(_))),
        "{listed:?}"
    );

    let ghost = read_scale_weight_scoped("ghost-token".into(), state.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

#[tokio::test]
async fn bogus_and_blank_tokens_refuse_as_invalid_session_on_both_doors() {
    let app = scale_app();
    let state = app.state::<AppState>();

    // Unknown, empty and whitespace-only tokens refuse as
    // InvalidSession on both doors — the UI must read these as
    // "log in again", not as a permission denial, and a blank token
    // must never be forwarded as some default identity.
    for token in ["bogus-token", "", "   "] {
        let read = read_scale_weight_scoped(token.into(), state.clone()).await;
        assert!(
            matches!(read, Err(AppError::InvalidSession)),
            "{token:?} must not read a weight: {read:?}"
        );
        let listed = list_scale_devices_scoped(token.into(), state.clone()).await;
        assert!(
            matches!(listed, Err(AppError::InvalidSession)),
            "{token:?} must not list devices: {listed:?}"
        );
    }
}

#[tokio::test]
async fn trashed_and_inactive_holders_are_permission_denied_on_both_doors() {
    let app = scale_app();
    let state = app.state::<AppState>();

    // Both holders' role grants sales:process, which opens both
    // doors for a live holder. Refusal here is therefore holder
    // liveness alone: the stale session in the map grants nothing.
    for token in ["trashed-token", "inactive-token"] {
        let read = read_scale_weight_scoped(token.into(), state.clone()).await;
        assert!(
            matches!(read, Err(AppError::PermissionDenied(_))),
            "{token} must not read a weight: {read:?}"
        );
        let listed = list_scale_devices_scoped(token.into(), state.clone()).await;
        assert!(
            matches!(listed, Err(AppError::PermissionDenied(_))),
            "{token} must not list devices: {listed:?}"
        );
    }
}

#[tokio::test]
async fn exact_permission_holders_open_only_their_own_door() {
    let app = scale_app();
    let state = app.state::<AppState>();

    // sales:process alone opens both doors (checkout weighing and
    // the checkout device list) and reaches the empty register.
    let weight = read_scale_weight_scoped("sales-token".into(), state.clone())
        .await
        .expect("sales:process weighs at checkout");
    assert!(weight.is_none());
    let devices = list_scale_devices_scoped("sales-token".into(), state.clone())
        .await
        .expect("sales:process lists devices at checkout");
    assert_eq!(devices.len(), 0);

    // inventory:view alone weighs for stock but must not enumerate
    // devices: the list discloses serials and needs settings:read
    // or sales:process.
    let weight = read_scale_weight_scoped("stock-token".into(), state.clone())
        .await
        .expect("inventory:view weighs for stock");
    assert!(weight.is_none());
    let listed = list_scale_devices_scoped("stock-token".into(), state.clone()).await;
    assert!(
        matches!(listed, Err(AppError::PermissionDenied(_))),
        "inventory:view must not list devices: {listed:?}"
    );

    // settings:read alone lists devices for the hardware view but
    // must not read a live weight.
    let devices = list_scale_devices_scoped("settings-token".into(), state.clone())
        .await
        .expect("settings:read lists devices");
    assert_eq!(devices.len(), 0);
    let read = read_scale_weight_scoped("settings-token".into(), state.clone()).await;
    assert!(
        matches!(read, Err(AppError::PermissionDenied(_))),
        "settings:read must not read a weight: {read:?}"
    );
}

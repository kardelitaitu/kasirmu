//! Tests for the desktop weight-scale shim.
//!
//! Both doors go straight to the HAL registry: an empty register yields
//! Ok(None) for a read and an empty list for the snapshot, which is the
//! "no scale attached" state a register terminal renders. The gates are
//! checked from the refusing side, where no device is ever touched.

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
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-scale-lite', 'scale-lite', 'hash', 'Lite', 'role-scale-lite', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            ("owner-token", "user-owner", "role-owner"),
            ("lite-token", "user-scale-lite", "role-scale-lite"),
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
    assert!(devices.is_empty());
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

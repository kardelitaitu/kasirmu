//! Sibling tests for the security command shim.
//!
//! Two layers are covered here. The pure keyring adapters (retained by the
//! Wave-B B3 extraction contract) are driven through an in-memory keyring so
//! the thread-isolated pipeline, the status projection and the unavailable
//! keyring arm all run without touching a platform store. The two scoped
//! doors are driven only as far as their security gate, because their happy
//! path opens the real OS keychain, which a unit fixture must not do.

use super::*;
use kasirmu_security::InMemoryKeyring;

use crate::state::AppState;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;

use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

fn session_into(state: &AppState, token: &str, user: &str, role: &str) {
    state.session_store.write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user.into(),
            role.into(),
            "term-1".into(),
            "store-1".into(),
            "inst-1".into(),
            "admin".into(),
            None,
            0,
        ),
    );
}

fn security_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn)
        .seed_default_roles()
        .expect("seed the role presets");
    conn.execute_batch(
        "INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-auditor', 'auditor', 'hash', 'Auditor', 'role-auditor', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .expect("seed the users");
    let state = AppState::for_test_with_conn(conn);
    session_into(&state, "owner-token", "user-owner", "role-owner");
    session_into(&state, "auditor-token", "user-auditor", "role-auditor");
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build the mock app")
}

#[tokio::test]
async fn key_rotation_status_projects_an_empty_keyring_as_no_key() {
    let empty = InMemoryKeyring::new();
    let status = key_rotation_status(&empty).expect("an in-memory keyring always answers");
    assert!(!status.has_key, "no key was ever created");
    assert!(status.created_at.is_none());
    assert!(status.age_days.is_none(), "no timestamp means no age");
}

#[tokio::test]
async fn key_rotation_status_projects_a_created_key_and_its_age() {
    let keyring = InMemoryKeyring::new();
    keyring
        .set_secret(ENCRYPTION_KEY_NAME, "key-material")
        .expect("store the key");
    let created = chrono::Utc::now().to_rfc3339();
    keyring
        .set_secret(&format!("{ENCRYPTION_KEY_NAME}-created-at"), &created)
        .expect("store the timestamp");

    let status = key_rotation_status(&keyring).expect("status reads back");
    assert!(status.has_key);
    assert_eq!(status.created_at.as_deref(), Some(created.as_str()));
    assert_eq!(status.age_days, Some(0), "created now, so zero days old");
}

#[tokio::test]
async fn key_rotation_info_with_runs_the_operation_on_its_own_thread() {
    // The pipeline must move the keyring onto a worker thread: the closure
    // below captures a value that is not Send-shareable across an await by
    // construction, and it still has to answer.
    let ready = key_rotation_info_with(|| Ok(Box::new(InMemoryKeyring::new())))
        .await
        .expect("the worker answers");
    assert!(!ready.has_key);

    let refused = key_rotation_info_with(|| Err(AppError::Internal("no keyring here".into())))
        .await
        .expect_err("a failing factory fails the command");
    let text = format!("{refused:?}");
    assert!(text.contains("no keyring here"), "{text}");
}

#[tokio::test]
async fn the_scoped_doors_enforce_security_manage() {
    let app = security_app();
    let state = app.state::<AppState>();

    let status = get_key_rotation_info_scoped("auditor-token".into(), state.clone()).await;
    assert!(
        matches!(status, Err(AppError::PermissionDenied(_))),
        "{status:?}"
    );

    let rotation = rotate_encryption_key_scoped("auditor-token".into(), state.clone()).await;
    assert!(
        matches!(rotation, Err(AppError::PermissionDenied(_))),
        "{rotation:?}"
    );

    let ghost = get_key_rotation_info_scoped("ghost-token".into(), state.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

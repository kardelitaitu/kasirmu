//! Sibling tests for the security command shim.
//!
//! Two layers are covered here. The pure keyring adapters (retained by the
//! Wave-B B3 extraction contract) are driven through an in-memory keyring so
//! the thread-isolated pipeline, the status projection and the unavailable
//! keyring arm all run without touching a platform store. The two scoped
//! doors are driven only as far as their security gate, because their happy
//! path opens the real OS keychain, which a unit fixture must not do.

use super::test_adapters::{key_rotation_info_with, key_rotation_status, with_keyring};
use super::*;
use kasirmu_security::InMemoryKeyring;
use kasirmu_security::Keyring;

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
            ('user-auditor', 'auditor', 'hash', 'Auditor', 'role-auditor', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-trashed-owner', 'trashed-owner', 'hash', 'Trashed Owner', 'role-owner', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .expect("seed the users");
    // Trashed after login: deleted_at set, is_active still 1, and the
    // role-owner grant would pass security:manage. The session below
    // stays in the map exactly as a live login's would; the gate must
    // refuse on liveness before any keyring access.
    conn.execute(
        "UPDATE users SET deleted_at = '2026-08-02T00:00:00.000Z' \
         WHERE id = 'user-trashed-owner'",
        [],
    )
    .expect("trash the owner holder");
    let state = AppState::for_test_with_conn(conn);
    session_into(&state, "owner-token", "user-owner", "role-owner");
    session_into(&state, "auditor-token", "user-auditor", "role-auditor");
    session_into(
        &state,
        "trashed-owner-token",
        "user-trashed-owner",
        "role-owner",
    );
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

    let ghost_rotation = rotate_encryption_key_scoped("ghost-token".into(), state.clone()).await;
    assert!(
        matches!(ghost_rotation, Err(AppError::InvalidSession)),
        "{ghost_rotation:?}"
    );

    // The trashed holder's role grants security:manage, so these
    // refusals can only come from the liveness half of the gate --
    // and they must land before the keyring door is polled, or the
    // rotate call would reach the real OS keychain.
    let trashed_status =
        get_key_rotation_info_scoped("trashed-owner-token".into(), state.clone()).await;
    assert!(
        matches!(trashed_status, Err(AppError::PermissionDenied(_))),
        "{trashed_status:?}"
    );

    let trashed_rotation =
        rotate_encryption_key_scoped("trashed-owner-token".into(), state.clone()).await;
    assert!(
        matches!(trashed_rotation, Err(AppError::PermissionDenied(_))),
        "{trashed_rotation:?}"
    );
}

/// A keyring whose store is locked: every operation fails the way a
/// platform store does when the OS keychain is unavailable.
struct LockedKeyring;

impl Keyring for LockedKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "store locked".into(),
        ))
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "store locked".into(),
        ))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "store locked".into(),
        ))
    }
}

#[tokio::test]
async fn a_locked_keyring_maps_to_internal_with_the_store_reason() {
    // The status adapter must not collapse a keyring failure into a
    // permission or session error: the wire shape is Internal carrying
    // the store's reason, on both the synchronous adapter and the
    // thread-isolated pipeline.
    let direct = key_rotation_status(&LockedKeyring).expect_err("a locked store cannot answer");
    assert!(
        matches!(&direct, AppError::Internal(text) if text.contains("key unavailable: store locked")),
        "{direct:?}"
    );

    let pipelined = key_rotation_info_with(|| Ok(Box::new(LockedKeyring)))
        .await
        .expect_err("the pipeline surfaces the same failure");
    assert!(
        matches!(&pipelined, AppError::Internal(text) if text.contains("key unavailable: store locked")),
        "{pipelined:?}"
    );
}

#[tokio::test]
async fn with_keyring_isolates_the_operation_and_keeps_its_error_variant() {
    // Thread isolation is the adapter's contract: the operation must
    // not run on the caller's thread, where a platform backend's
    // private runtime would nest inside Tauri's.
    let caller = std::thread::current().id();
    let worker = with_keyring(
        || Ok(Box::new(InMemoryKeyring::new())),
        |_keyring| Ok(std::thread::current().id()),
    )
    .await
    .expect("the worker answers");
    assert_ne!(worker, caller, "the operation ran on the caller's thread");

    // An operation failure keeps its own variant across the thread
    // hop instead of collapsing into Internal.
    let refused = with_keyring(
        || Ok(Box::new(InMemoryKeyring::new())),
        |_keyring| Err::<(), AppError>(AppError::PermissionDenied("not today".into())),
    )
    .await
    .expect_err("the operation failure propagates");
    assert!(
        matches!(&refused, AppError::PermissionDenied(text) if text == "not today"),
        "{refused:?}"
    );
}

#[tokio::test]
async fn key_rotation_status_tolerates_an_unparseable_creation_stamp() {
    // A legacy or hand-planted timestamp must not fail the status
    // read or fabricate an age: the key exists, its age is unknown.
    let keyring = InMemoryKeyring::new();
    keyring
        .set_secret(ENCRYPTION_KEY_NAME, "key-material")
        .expect("store the key");
    keyring
        .set_secret(
            &format!("{ENCRYPTION_KEY_NAME}-created-at"),
            "not-a-timestamp",
        )
        .expect("store the stamp");

    let status = key_rotation_status(&keyring).expect("status still reads back");
    assert!(status.has_key);
    assert_eq!(status.created_at.as_deref(), Some("not-a-timestamp"));
    assert!(status.age_days.is_none(), "an unparseable stamp has no age");
}

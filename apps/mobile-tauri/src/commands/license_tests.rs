//! Door-level tests for the mobile licence shims.
//!
//! The bridge owns the licence logic and the SETTINGS_READ rule (pinned in
//! `crates/kasirmu-bridge/src/license_tests.rs`). These cases prove the
//! tablet doors themselves: the no-session local read answers on a
//! never-activated install, and the scoped server check refuses unknown,
//! ungranted, trashed and deactivated holders across IPC before anything
//! leaves the device.
//!
//! NO NETWORK, by construction: the fixture seeds no `license.api_key`
//! row (a fresh migrated DB plus the provisioned baseline carries none),
//! and `check_license_status` answers the local "activate first" refusal
//! before minting a hardware fingerprint or building any request when no
//! key is stored. Every refusal below precedes even that, and the absent
//! fingerprint row is asserted so a regression that entered the
//! server-bound path would fail here instead of dialling out.

use super::*;

use kasirmu_bridge::license::LicenseVerificationStatus;
use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const READER: &str = "tok-license-reader";
const LITE: &str = "tok-license-lite";

/// Global identity DB with a `settings:read` holder and a lite role
/// holding no settings grant, both assigned organization-wide; sessions
/// for both on store-a. No licence rows of any kind: the install has
/// never been activated.
fn license_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-reader', 'Reader', 'Settings read', '[\"settings:read\"]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-reader', 'reader', 'hash', 'Reader', 'role-reader', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-lite',   'lite',   'hash', 'Lite',   'role-lite',   1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        for (user, role) in [("user-reader", "role-reader"), ("user-lite", "role-lite")] {
            store
                .set_assignment(
                    user,
                    role,
                    &AssignmentSpec {
                        scope_mode: ScopeMode::Global,
                        branches_all: true,
                        branches: vec![],
                        workspaces_all: true,
                        workspaces: vec![],
                        scope_type: ScopeType::Organization,
                        scope_id: None,
                    },
                )
                .unwrap();
        }
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    for (token, user, role) in [
        (READER, "user-reader", "role-reader"),
        (LITE, "user-lite", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-license".to_string(),
                "store-a".to_string(),
                "inst-license".to_string(),
                "store-pos".to_string(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

/// Mutate a user row directly in the global identity DB the doors read,
/// e.g. a trash stamp or a deactivation landing after the session opened.
async fn mutate_user(app: &tauri::App<tauri::test::MockRuntime>, sql: &str) {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    db.execute(sql, []).unwrap();
}

/// The hardware fingerprint is minted only on the server-bound path,
/// after a stored api_key is found; its absence proves no check below
/// got anywhere near the network.
async fn assert_no_fingerprint_minted(app: &tauri::App<tauri::test::MockRuntime>) {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    let minted: Option<String> = db
        .query_row(
            "SELECT value FROM settings WHERE key = 'hardware_fingerprint'",
            [],
            |r| r.get(0),
        )
        .ok();
    assert_eq!(
        minted, None,
        "no licence check in this suite may mint a fingerprint or dial out"
    );
}

#[tokio::test]
async fn get_license_status_on_a_never_activated_install_answers_locally() {
    // The licence screen's mount path presents no session and must still
    // answer: nothing is stored, so there is no payload to report and
    // the verdict is the profile's unlicensed answer (debug free tier,
    // release Missing), never an error the Retry button cannot clear.
    let (app, _dir) = license_app();
    let state = app.state::<AppState>();

    let dto = get_license_status(state).await.expect("local status");
    assert!(dto.payload.is_none(), "no payload exists to report");
    assert_eq!(
        dto.is_active,
        cfg!(debug_assertions),
        "debug reports an unlicensed install active; release inactive: {dto:?}"
    );
    assert_eq!(
        dto.status,
        if cfg!(debug_assertions) {
            LicenseVerificationStatus::Valid
        } else {
            LicenseVerificationStatus::Missing
        }
    );
    assert_eq!(
        dto.tier.as_deref(),
        if cfg!(debug_assertions) {
            Some("free")
        } else {
            None
        }
    );
    assert_no_fingerprint_minted(&app).await;
}

#[tokio::test]
async fn check_license_status_refuses_unknown_and_blank_tokens() {
    let (app, _dir) = license_app();
    let state = app.state::<AppState>();

    for token in ["no-such-token", "", "   "] {
        let err = check_license_status_scoped(token.into(), state.clone()).await;
        assert!(
            matches!(err, Err(AppError::InvalidSession)),
            "token {token:?} must not reach the licence check, got {err:?}"
        );
    }
    assert_no_fingerprint_minted(&app).await;
}

#[tokio::test]
async fn check_license_status_requires_settings_read_and_the_reader_reaches_the_local_refusal() {
    // The lite role holds no settings grant: refused at the gate, before
    // the unactivated state can leak. The reader is the control — the
    // gate passes and the LOCAL activate-first refusal answers, which is
    // what proves the lite denial is the permission and that neither
    // call entered the server-bound path.
    let (app, _dir) = license_app();
    let state = app.state::<AppState>();

    let denied = check_license_status_scoped(LITE.into(), state.clone()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "role-lite holds no settings:read, got {denied:?}"
    );

    let refused = check_license_status_scoped(READER.into(), state).await;
    assert!(
        matches!(&refused, Err(AppError::Invalid(msg)) if msg.contains("No license activated")),
        "a settings:read holder on a never-activated install gets the local refusal, got {refused:?}"
    );
    assert_no_fingerprint_minted(&app).await;
}

#[tokio::test]
async fn check_license_status_refuses_a_trashed_but_active_holder() {
    // The trashed-but-active class: the session predates the trash and
    // `is_active` is still 1. This door sends the stored api_key, writes
    // the verdict cache and can drop every live session on a revoked
    // verdict, so a holder off the live roster must be refused at the
    // gate — not admitted to the activate-first answer a live reader
    // gets above.
    let (app, _dir) = license_app();
    let state = app.state::<AppState>();
    mutate_user(
        &app,
        "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' WHERE id = 'user-reader'",
    )
    .await;

    let err = check_license_status_scoped(READER.into(), state).await;
    assert!(
        matches!(err, Err(AppError::PermissionDenied(_))),
        "a trashed holder must not trigger the licence check, got {err:?}"
    );
    assert_no_fingerprint_minted(&app).await;
}

#[tokio::test]
async fn check_license_status_refuses_a_deactivated_holder() {
    let (app, _dir) = license_app();
    let state = app.state::<AppState>();
    mutate_user(
        &app,
        "UPDATE users SET is_active = 0 WHERE id = 'user-reader'",
    )
    .await;

    let err = check_license_status_scoped(READER.into(), state).await;
    assert!(
        matches!(err, Err(AppError::PermissionDenied(_))),
        "a deactivated holder must not trigger the licence check, got {err:?}"
    );
    assert_no_fingerprint_minted(&app).await;
}

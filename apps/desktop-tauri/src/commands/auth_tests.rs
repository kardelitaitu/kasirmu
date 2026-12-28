//! Door-level tests for the staff-authentication shims.
//!
//! The bodies live in kasirmu_bridge::auth; what only this shell can prove is
//! that each generated door borrows the bridge context, reaches the identity db
//! and maps the refusal back across IPC. The success-path session minting is
//! pinned in the bridge suite (it needs a signed picker ticket), so these cases
//! drive the pre-auth reads and the failure arms of every session door.

use super::*;

use kasirmu_core::migrations;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

fn auth_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-auth', 'auth-owner', 'not-a-real-hash', 'Auth Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn auth_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

#[tokio::test]
async fn the_pre_login_reads_answer_without_revealing_who_exists() {
    let (app, _dir) = auth_app();
    let state = app.state::<AppState>();

    let existing = auth_ok(
        "staff_check_username",
        staff_check_username(
            CheckUsernameArgs {
                username: "auth-owner".into(),
            },
            state.clone(),
        )
        .await,
    );
    assert!(existing.proceed, "an existing account proceeds");

    let ghost = auth_ok(
        "staff_check_username ghost",
        staff_check_username(
            CheckUsernameArgs {
                username: "no-such-person".into(),
            },
            state.clone(),
        )
        .await,
    );
    assert!(
        ghost.proceed,
        "STAFF-06: a missing account proceeds too, so the door enumerates nothing"
    );

    let blank = staff_check_username(
        CheckUsernameArgs {
            username: "   ".into(),
        },
        state.clone(),
    )
    .await;
    assert!(
        matches!(blank, Err(AppError::Invalid(_))),
        "a blank username still refuses before the mask: {blank:?}"
    );

    let users = auth_ok("has_users", has_users(state.clone()).await);
    assert!(
        users.has_users,
        "the provisioned fixture carries an account"
    );
}

#[tokio::test]
async fn the_login_door_refuses_a_ghost_account_and_a_wrong_pin() {
    let (app, _dir) = auth_app();
    let state = app.state::<AppState>();

    let ghost = staff_login(
        StaffLoginArgs {
            username: "no-such-person".into(),
            pin: "1234".into(),
            device_id: None,
        },
        state.clone(),
    )
    .await;
    assert!(ghost.is_err(), "an unknown account cannot log in");

    let wrong_pin = staff_login(
        StaffLoginArgs {
            username: "auth-owner".into(),
            pin: "0000".into(),
            device_id: None,
        },
        state.clone(),
    )
    .await;
    assert!(
        wrong_pin.is_err(),
        "a stored hash the PIN cannot verify refuses"
    );
}

#[tokio::test]
async fn every_session_door_refuses_an_unknown_token() {
    let (app, _dir) = auth_app();
    let state = app.state::<AppState>();
    let ghost = "tok-not-a-session".to_string();

    let verify = verify_pin(state.clone(), ghost.clone(), "1234".into()).await;
    assert!(
        matches!(verify, Err(AppError::InvalidSession)),
        "verify_pin: {verify:?}"
    );

    let keepalive = session_keepalive(state.clone(), ghost.clone()).await;
    assert!(
        matches!(keepalive, Err(AppError::InvalidSession)),
        "session_keepalive: {keepalive:?}"
    );

    let refresh = refresh_picker_ticket(ghost.clone(), state.clone()).await;
    assert!(
        matches!(refresh, Err(AppError::InvalidSession)),
        "refresh_picker_ticket: {refresh:?}"
    );

    // create_session refuses a ticket it did not sign, before touching the db.
    let forged = create_session(
        CreateSessionArgs {
            user_id: "user-auth".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: "forged-ticket".into(),
            org_id: None,
        },
        state.clone(),
    )
    .await;
    assert!(
        forged.is_err(),
        "a ticket the shell did not sign must not mint a session: {forged:?}"
    );

    // destroy_session is deliberately idempotent: an unknown token is the
    // replayed-logout case and must answer Ok without recording an event.
    let destroyed = destroy_session(state.clone(), ghost.clone()).await;
    assert!(
        destroyed.is_ok(),
        "a replayed logout is a no-op: {destroyed:?}"
    );
}

#[tokio::test]
async fn the_org_door_lists_the_device_entities_and_the_switches_refuse() {
    let (app, _dir) = auth_app();
    let state = app.state::<AppState>();

    let orgs = auth_ok(
        "list_organizations",
        list_organizations(state.clone()).await,
    );
    assert!(
        orgs.iter()
            .any(|org| org.id == "default:default-legal-entity"
                && org.name == "Default Legal Entity"),
        "the provisioned baseline entity is enumerated: {orgs:?}"
    );

    let switched = switch_organization(
        "tok-not-a-session".into(),
        "default".into(),
        "1234".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(switched, Err(AppError::InvalidSession)),
        "switch_organization: {switched:?}"
    );

    let impersonated = impersonate_user_scoped(
        "tok-not-a-session".into(),
        "user-auth".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(impersonated, Err(AppError::InvalidSession)),
        "impersonate_user_scoped: {impersonated:?}"
    );
}

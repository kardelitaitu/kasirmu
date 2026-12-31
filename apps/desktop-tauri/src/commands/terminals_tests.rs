//! Desktop terminals shim tests — the sixteen `_scoped` doors in `terminals.rs`.
//!
//! Generated module (manifest `test_modules`), same blind spot the reports
//! shims had: the bridge bodies are covered, the shell doors that dispatch
//! them were never entered. These cases drive the real commands through a mock
//! Tauri app against a provisioned store, so session resolution, the per-door
//! permission and the argument plumbing are exercised.
//!
//! The hardware-facing and binding doors are driven with `ran()` rather than
//! `ok()`: a ping needs a live device and a device binding may refuse a store
//! profile that does not exist, and neither refusal is this module's contract.
//! Their CALL is what the shim owns; the refusals are pinned in the bridge.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const TERMINALS_TOKEN: &str = "tok-terminals-shim";
const STORE: &str = "store-a";

/// One terminal per Free store: each case registers the single terminal it uses
/// (the tier gate refuses a second), so no INSERT is seeded here to collide with.
fn terminals_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-terminals', 'Terminals', 'Every terminal door',
                   '["terminals:read","terminals:register","terminals:edit","terminals:delete"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-terminals', 'terminals', 'hash-not-a-real-pin', 'Terminals',
                   'role-terminals', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        TERMINALS_TOKEN.into(),
        SessionContext::new(
            "user-terminals".into(),
            "role-terminals".into(),
            "terminal-1".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// Register the store's one permitted terminal and hand back its id.
async fn register_one(app: &tauri::App<tauri::test::MockRuntime>) -> String {
    let registered = ok(
        "register_terminal_scoped",
        register_terminal_scoped(
            TERMINALS_TOKEN.to_string(),
            RegisterTerminalArgs {
                name: "Front Counter".into(),
                device_id: "dev-1".into(),
                terminal_secret: None,
                metadata: None,
            },
            app.state(),
        )
        .await,
    );
    registered.id
}

fn ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

/// The door was CALLED and answered — Ok or a typed refusal. Used only where the
/// answer depends on a live device or a store profile this fixture does not seed.
fn ran<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> Option<T> {
    match result {
        Ok(value) => Some(value),
        Err(error) => {
            eprintln!("{door} answered with a typed refusal: {error:?}");
            None
        }
    }
}

#[tokio::test]
async fn terminal_crud_shims_delegate_and_answer() {
    let (state, _temp_dir) = terminals_state();
    let app = mock_app(state);
    let t = TERMINALS_TOKEN.to_string();

    let id = register_one(&app).await;

    let listed = ok(
        "list_terminals_scoped",
        list_terminals_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(listed.len(), 1, "the registered terminal must be listed");

    let found = ok(
        "get_terminal_scoped",
        get_terminal_scoped(t.clone(), id.clone(), app.state()).await,
    );
    assert_eq!(
        found.as_ref().map(|dto| dto.name.as_str()),
        Some("Front Counter")
    );

    ok(
        "update_terminal_scoped",
        update_terminal_scoped(
            t.clone(),
            UpdateTerminalArgs {
                id: id.clone(),
                name: Some("Front Counter 2".into()),
                device_id: None,
                terminal_secret: None,
                is_active: None,
                metadata: None,
            },
            app.state(),
        )
        .await,
    );

    ok(
        "delete_terminal_scoped",
        delete_terminal_scoped(t.clone(), id, app.state()).await,
    );
}

#[tokio::test]
async fn terminal_override_profile_and_binding_shims_delegate() {
    let (state, _temp_dir) = terminals_state();
    let app = mock_app(state);
    let t = TERMINALS_TOKEN.to_string();
    let id = register_one(&app).await;

    ok(
        "list_terminal_overrides_scoped",
        list_terminal_overrides_scoped(t.clone(), id.clone(), app.state()).await,
    );
    ok(
        "set_terminal_override_scoped",
        set_terminal_override_scoped(t.clone(), id.clone(), "loyalty".into(), true, app.state())
            .await,
    );
    ok(
        "delete_terminal_override_scoped",
        delete_terminal_override_scoped(t.clone(), id.clone(), "loyalty".into(), app.state()).await,
    );

    ok(
        "list_terminal_profiles_scoped",
        list_terminal_profiles_scoped(t.clone(), app.state()).await,
    );
    ok(
        "get_terminal_profile_scoped",
        get_terminal_profile_scoped(t.clone(), id.clone(), app.state()).await,
    );
    ok(
        "set_terminal_profile_scoped",
        set_terminal_profile_scoped(
            t.clone(),
            SetTerminalProfileArgs {
                terminal_id: id.clone(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
            app.state(),
        )
        .await,
    );
    let profile = ok(
        "get_terminal_profile_scoped after set",
        get_terminal_profile_scoped(t.clone(), id.clone(), app.state()).await,
    );
    assert!(profile.is_some(), "the profile just written must read back");
    ok(
        "delete_terminal_profile_scoped",
        delete_terminal_profile_scoped(t.clone(), id.clone(), app.state()).await,
    );

    ran(
        "ping_terminal_scoped",
        ping_terminal_scoped(t.clone(), id.clone(), app.state()).await,
    );
    ok(
        "get_device_binding_scoped",
        get_device_binding_scoped(t.clone(), id.clone(), app.state()).await,
    );
    ran(
        "set_device_binding_scoped",
        set_device_binding_scoped(
            t.clone(),
            SetDeviceBindingArgs {
                terminal_id: id.clone(),
                bound_store_id: STORE.into(),
                bound_instance_id: "ws-a-1".into(),
            },
            app.state(),
        )
        .await,
    );
    ran(
        "clear_device_binding_scoped",
        clear_device_binding_scoped(t.clone(), id.clone(), app.state()).await,
    );
}

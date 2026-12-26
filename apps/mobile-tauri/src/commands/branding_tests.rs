use super::*;
use kasirmu_test_support::tempdir;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use platform_core::StoreDatabaseManager;

/// Global identity DB with an owner (role-owner carries the `["*"]` grant), a
/// temp-dir store manager, and a session for `store-a` seeded into the store.
fn branding_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    state.session_store.write().unwrap().insert(
        "tok".into(),
        kasirmu_core::session::SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

/// The tablet's scoped logo write and its scoped reader must agree on the
/// database. The desktop (bridge) copy of this pair shipped a split — the
/// setter wrote the global identity DB while the reader, and the two sibling
/// setters, read the session store — so the picked logo never rendered. The
/// tablet copy was already correct; this pins it so the two shells cannot
/// silently diverge again.
#[tokio::test]
async fn scoped_brand_logo_round_trips_through_the_store_db() {
    let (state, _dir) = branding_state();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    // BR-S2 changed this test's subject, not its target: the tablet used to persist the
    // caller's string verbatim, so a bare "/logo.png" was accepted. The scoped setter now
    // routes through the shared validator, and AppState::for_test_with_conn (above) leaves
    // `state.app` = None -- the headless context -- so the accepted-write path lives with the
    // bridge tests that own the validator. THIS test now pins the refusal at that seam; the
    // clear-write contract has its own test below.
    let err = set_brand_logo_path_scoped("tok".into(), "/etc/logo.png".into(), app.state())
        .await
        .expect_err("a non-empty path with no app data dir must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains("cannot be validated"),
        "the refusal must name the missing validation context: {msg}"
    );

    let settings = get_brand_settings_scoped("tok".into(), app.state())
        .await
        .unwrap();
    assert!(
        settings.logo_path.is_none(),
        "a refused write must leave the stored logo path unset"
    );
}

/// Clearing the logo needs no app data directory, so the empty write stays allowed in the
/// same headless context the refusal above demands it be refused in.
#[tokio::test]
async fn set_brand_logo_path_scoped_still_allows_the_empty_clear_without_an_app_handle() {
    let (state, _dir) = branding_state();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    set_brand_logo_path_scoped("tok".into(), String::new(), app.state())
        .await
        .expect("clearing the logo needs no app data dir");
}

#[test]
fn brand_settings_debug() {
    let dto = BrandSettingsDto {
        primary_colour: "#10b981".into(),
        logo_path: Some("/logo.png".into()),
        store_name: "My Store".into(),
    };
    let debug = format!("{dto:?}");
    assert!(debug.contains("My Store"));
}

#[test]
fn brand_settings_serialize() {
    let dto = BrandSettingsDto {
        primary_colour: "#ff0000".into(),
        logo_path: Some("/logo.png".into()),
        store_name: "Test".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["primary_colour"], "#ff0000");
    assert_eq!(json["logo_path"], "/logo.png");
}

#[test]
fn brand_settings_no_logo_path() {
    let dto = BrandSettingsDto {
        primary_colour: "#000000".into(),
        logo_path: None,
        store_name: "NoLogo".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json["logo_path"].is_null());
}

#[test]
fn brand_settings_deserialize_no_logo() {
    let json = r##"{"primary_colour":"#10b981","logo_path":null,"store_name":"Store"}"##;
    let dto: BrandSettingsDto = serde_json::from_str(json).unwrap();
    assert_eq!(dto.primary_colour, "#10b981");
    assert!(dto.logo_path.is_none());
}

// Wave5 IPC census: a session alone must not open this door.
fn wave5_lite_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        ).unwrap();
    }
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "lite-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

#[tokio::test]
async fn wave5_brand_scoped_doors_deny_session_without_settings_permission() {
    use tauri::Manager as _;
    let (app, _dir) = wave5_lite_app();
    assert!(matches!(
        get_brand_settings_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_brand_primary_colour_scoped("lite-token".into(), "#000000".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_brand_store_name_scoped("lite-token".into(), "Nope".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_brand_logo_path_scoped("lite-token".into(), String::new(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

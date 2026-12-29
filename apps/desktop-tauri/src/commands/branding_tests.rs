//! Desktop branding command tests: the app-data resolution seam
//! for the scoped logo door.

use super::*;

/// A non-absolute app data dir must refuse the scoped logo write:
/// the bridge validator canonicalises both sides, so `.` or a
/// relative dir would resolve under the launch CWD and containment
/// would widen to that subtree instead of app-private storage.
#[test]
fn logo_app_data_refuses_a_non_absolute_dir() {
    for dir in ["", ".", "data", "../data"] {
        let err = logo_app_data(Some(Ok(PathBuf::from(dir))))
            .expect("a resolved dir stays present")
            .expect_err("a non-absolute app data dir must refuse");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

/// The accepted shapes stay accepted: an absolute dir is kept, a
/// failed resolution keeps its verbatim cause for the bridge to
/// prefix, and no handle stays absent so the bridge fail-closed
/// refusal (and the empty-path clear) still governs.
#[test]
fn logo_app_data_keeps_absolute_error_and_absent() {
    let dir = std::env::temp_dir().join("kasirmu-branding-app-data");
    assert!(dir.is_absolute());
    assert_eq!(logo_app_data(Some(Ok(dir.clone()))), Some(Ok(dir)));
    assert_eq!(
        logo_app_data(Some(Err("no dir".to_string()))),
        Some(Err("no dir".to_string()))
    );
    assert_eq!(logo_app_data(None), None);
}

// ── Doors ──────────────────────────────────────────────────────────

fn seeded_db() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    kasirmu_core::db::Store::new(&conn)
        .seed_default_roles()
        .unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    conn
}

fn branding_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = seeded_db();
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    for (token, user, role, store) in [
        ("owner-token", "user-owner", "role-owner", "store-a"),
        ("lite-token", "user-lite", "role-lite", "store-a"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                store.into(),
                "instance-1".into(),
                "pos".into(),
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

#[tokio::test]
async fn scoped_branding_round_trips_colour_and_store_name() {
    let (app, _dir) = branding_app();
    let before = get_brand_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(before.logo_path, None, "a fresh store has no logo");

    set_brand_primary_colour_scoped("#147EFB".into(), "owner-token".into(), app.state())
        .await
        .unwrap();
    set_brand_store_name_scoped("Warung Melati".into(), "owner-token".into(), app.state())
        .await
        .unwrap();
    let after = get_brand_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(after.primary_colour, "#147EFB");
    assert_eq!(after.store_name, "Warung Melati");
    assert_eq!(after.logo_path, None, "no logo was set");
}

#[tokio::test]
async fn pre_auth_branding_reads_the_primary_location() {
    let (app, _dir) = branding_app();
    // The pre-auth door resolves the primary location through the global db and
    // reads THAT store's own settings, so the assertion is equality against the
    // same store read directly - not a guess at a default.
    let (primary_id, expected) = {
        let state = app.state::<AppState>();
        let db = state.db.lock().await;
        let store = kasirmu_core::db::Store::new(&db);
        let id = store
            .get_primary_location()
            .unwrap()
            .or_else(|| store.list_locations().unwrap().into_iter().next())
            .expect("provisioning seeds a location");
        (
            id.id,
            (
                kasirmu_core::Settings::get_brand_primary_colour(&db),
                kasirmu_core::Settings::get_brand_store_name(&db),
            ),
        )
    };
    let dto = get_brand_settings(app.state()).await.unwrap();
    let store_conn = app
        .state::<AppState>()
        .db_manager
        .open_store(&primary_id)
        .unwrap();
    let store_db = store_conn.lock().unwrap();
    assert_eq!(
        dto.primary_colour,
        kasirmu_core::Settings::get_brand_primary_colour(&store_db).unwrap()
    );
    assert_eq!(
        dto.store_name,
        kasirmu_core::Settings::get_brand_store_name(&store_db).unwrap()
    );
    assert_eq!(
        dto.logo_path,
        kasirmu_core::Settings::get_brand_logo_path(&store_db).unwrap()
    );
    let _ = expected;
}

#[tokio::test]
async fn branding_doors_gate_and_the_logo_path_needs_a_handle() {
    let (app, _dir) = branding_app();
    for refused in [
        get_brand_settings_scoped("lite-token".into(), app.state())
            .await
            .map(|_| ()),
        set_brand_primary_colour_scoped("#000000".into(), "lite-token".into(), app.state())
            .await
            .map(|_| ()),
        set_brand_store_name_scoped("Nope".into(), "lite-token".into(), app.state())
            .await
            .map(|_| ()),
        set_brand_logo_path_scoped("".into(), "lite-token".into(), app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(AppError::PermissionDenied(_))),
            "{refused:?}"
        );
    }

    // The shim resolves app_data from state.app; a mock runtime has no handle,
    // so a non-empty path must refuse rather than persist a path whose
    // containment could not be checked.
    let refused =
        set_brand_logo_path_scoped("/etc/logo.png".into(), "owner-token".into(), app.state()).await;
    assert!(
        matches!(&refused, Err(AppError::Invalid(message)) if message.contains("cannot be validated")),
        "{refused:?}"
    );
    // An empty path is the documented clear and needs no handle.
    set_brand_logo_path_scoped("".into(), "owner-token".into(), app.state())
        .await
        .unwrap();

    let ghost = get_brand_settings_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

// ── the injected picker seam ──────────────────────────────────────

/// A picker that answers with a fixed result, and panics if asked twice: the
/// door must ask at most once per call.
fn fixed_picker(result: Result<Option<String>, String>) -> crate::state::LogoPicker {
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(result)));
    std::sync::Arc::new(move || {
        let answer = slot
            .lock()
            .unwrap()
            .take()
            .expect("the door must ask the picker at most once per call");
        Box::pin(async move { answer })
    })
}

fn branding_app_with_picker(
    picker: Option<crate::state::LogoPicker>,
) -> tauri::App<tauri::test::MockRuntime> {
    let conn = seeded_db();
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.logo_picker = picker;
    for (token, user, role, store) in [
        ("owner-token", "user-owner", "role-owner", "store-a"),
        ("lite-token", "user-lite", "role-lite", "store-a"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                store.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

#[tokio::test]
async fn pick_logo_file_scoped_answers_the_picker_choice_or_its_absence() {
    let chosen = "/Users/operator/Pictures/logo.png".to_string();
    let app = branding_app_with_picker(Some(fixed_picker(Ok(Some(chosen.clone())))));
    assert_eq!(
        pick_logo_file_scoped("owner-token".into(), app.state())
            .await
            .unwrap(),
        Some(chosen),
        "the door must hand back the picker's path, not a copy it invents"
    );

    // Cancelling is a value, not an error: the UI renders it as a no-op.
    let app = branding_app_with_picker(Some(fixed_picker(Ok(None))));
    assert_eq!(
        pick_logo_file_scoped("owner-token".into(), app.state())
            .await
            .unwrap(),
        None
    );
}

#[tokio::test]
async fn pick_logo_file_scoped_enforces_the_grant_and_names_a_dispatch_failure() {
    // The permission gate runs BEFORE the picker: a lite session must not make
    // an OS dialog appear, so the fixed picker would panic if it were asked.
    let app = branding_app_with_picker(Some(fixed_picker(Ok(Some("/never".into())))));
    let refused = pick_logo_file_scoped("lite-token".into(), app.state()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "SETTINGS_EDIT is required before any dialog opens: {refused:?}"
    );

    // A runtime with no dialog plugin (tests, headless) names the cause; it must
    // not answer None, which the UI would read as an operator cancel.
    let app = branding_app_with_picker(None);
    let absent = pick_logo_file_scoped("owner-token".into(), app.state()).await;
    match absent {
        Err(AppError::Internal(message)) => {
            assert!(
                message.contains("no native file picker"),
                "the refusal must name the missing picker: {message}"
            );
        }
        other => panic!("a missing picker is an internal refusal, got {other:?}"),
    }

    // A failed main-thread dispatch arrives as the picker's Err and must keep
    // its cause, distinct from a cancel.
    let app = branding_app_with_picker(Some(fixed_picker(Err(
        "the file picker callback never ran (main-thread dispatch did not complete)".into(),
    ))));
    let failed = pick_logo_file_scoped("owner-token".into(), app.state()).await;
    match failed {
        Err(AppError::Internal(message)) => assert!(
            message.contains("callback never ran"),
            "a dispatch failure must not be folded into a cancel: {message}"
        ),
        other => panic!("a dispatch failure is an internal refusal, got {other:?}"),
    }
}

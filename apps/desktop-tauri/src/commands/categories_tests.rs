use super::test_adapters::run_list_categories;
use super::*;
use kasirmu_core::Store;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

#[test]
fn category_dto_debug() {
    let dto = CategoryDto {
        id: "cat-1".into(),
        name: "Drinks".into(),
        colour: "#06b6d4".into(),
        icon: "coffee".into(),
    };
    let debug = format!("{dto:?}");
    assert!(debug.contains("Drinks"));
}

#[test]
fn category_dto_serialize() {
    let dto = CategoryDto {
        id: "cat-1".into(),
        name: "Food".into(),
        colour: "#ff0000".into(),
        icon: "utensils".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["id"], "cat-1");
    assert_eq!(json["name"], "Food");
    assert_eq!(json["colour"], "#ff0000");
}

#[test]
fn create_category_args_deserialize() {
    let json = r##"{"id":"cat-bakery","name":"Bakery","colour":"#f59e0b","icon":"croissant"}"##;
    let args: CreateCategoryArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "cat-bakery");
    assert_eq!(args.name, "Bakery");
}

#[test]
fn create_category_args_debug() {
    let args = CreateCategoryArgs {
        id: "cat-test".into(),
        name: "Test".into(),
        colour: "#000".into(),
        icon: "test".into(),
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("cat-test"));
}

#[test]
fn create_category_result_debug_and_serialize() {
    let result = CreateCategoryResult {
        id: "cat-99".into(),
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("cat-99"));
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "cat-99");
}

// ── Scoped-command permission + isolation (CAT-01) ─────────────────

fn create_args(id: &str) -> CreateCategoryArgs {
    CreateCategoryArgs {
        id: id.into(),
        name: format!("Category {id}"),
        colour: "#06b6d4".into(),
        icon: "coffee".into(),
    }
}

#[tokio::test]
async fn scoped_category_command_rejects_invalid_session() {
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result =
        create_category_scoped("missing-token".into(), create_args("c"), app.state()).await;
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn scoped_category_command_denies_user_without_permission() {
    // Cashier role lacks products:create/update/delete (ROLE_PRESETS).
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    state.session_store.write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-cashier".into(),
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

    let result =
        create_category_scoped("cashier-token".into(), create_args("c"), app.state()).await;
    assert!(matches!(result, Err(AppError::PermissionDenied(_))));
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
async fn wave5_list_categories_scoped_denies_session_without_products_read() {
    let (app, _dir) = wave5_lite_app();
    assert!(matches!(
        list_categories_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

// ── Update / delete doors (desktop port) ───────────────────────────

fn owner_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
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

fn store_categories(app: &tauri::App<tauri::test::MockRuntime>) -> Vec<String> {
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = conn.lock().unwrap();
    run_list_categories(&db)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect()
}

#[tokio::test]
async fn owner_updates_and_deletes_a_category() {
    let (app, _dir) = owner_app();
    create_category_scoped("owner-token".into(), create_args("cat-bakery"), app.state())
        .await
        .unwrap();
    assert!(store_categories(&app).contains(&"cat-bakery".to_string()));

    let updated = update_category_scoped(
        "owner-token".into(),
        UpdateCategoryArgs {
            id: "cat-bakery".into(),
            name: "Bakery & Bread".into(),
            colour: "#f59e0b".into(),
            icon: "croissant".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(updated.id, "cat-bakery");

    let deleted = delete_category_scoped(
        "owner-token".into(),
        DeleteCategoryArgs {
            id: "cat-bakery".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        deleted.affected_products, 0,
        "no product was in the category"
    );
    assert!(!store_categories(&app).contains(&"cat-bakery".to_string()));
}

#[tokio::test]
async fn update_and_delete_refuse_a_lite_session() {
    let (app, _dir) = wave5_lite_app();
    let update = update_category_scoped(
        "lite-token".into(),
        UpdateCategoryArgs {
            id: "cat-1".into(),
            name: "Nope".into(),
            colour: "#000".into(),
            icon: "x".into(),
        },
        app.state(),
    )
    .await;
    assert!(
        matches!(update, Err(AppError::PermissionDenied(_))),
        "{update:?}"
    );

    let delete = delete_category_scoped(
        "lite-token".into(),
        DeleteCategoryArgs { id: "cat-1".into() },
        app.state(),
    )
    .await;
    assert!(
        matches!(delete, Err(AppError::PermissionDenied(_))),
        "{delete:?}"
    );

    let ghost = delete_category_scoped(
        "ghost".into(),
        DeleteCategoryArgs { id: "cat-1".into() },
        app.state(),
    )
    .await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

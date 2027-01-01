use super::*;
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

// ── Scoped doors: lifecycle, per-door gates, store isolation ───────
//
// The tests above pin only create-denied and list-denied. The update and
// delete doors, every happy path, and the store scoping of all four doors
// were unexercised in this shell: a swapped permission constant, a DTO
// field transposition, or a resolve that ignored the session store would
// have shipped green.

/// App whose single user holds exactly `permissions`, with two sessions
/// for that user against different stores (`token-a` / `token-b`).
fn category_app(permissions: &[&str]) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        let permissions_json = serde_json::to_string(permissions).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-cat', 'Cat', 'Category tests', '{permissions_json}', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-cat', 'cat', 'hash', 'Cat', 'role-cat', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');"
        ))
        .unwrap();
    }
    let dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, store_id) in [("token-a", "store-a"), ("token-b", "store-b")] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-cat".into(),
                "role-cat".into(),
                "terminal-1".into(),
                store_id.into(),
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

fn full_category_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    category_app(&[
        "products:create",
        "products:read",
        "products:update",
        "products:delete",
    ])
}

fn update_args(id: &str, name: &str) -> UpdateCategoryArgs {
    UpdateCategoryArgs {
        id: id.into(),
        name: name.into(),
        colour: "#f59e0b".into(),
        icon: "croissant".into(),
    }
}

#[tokio::test]
async fn scoped_category_lifecycle_create_list_update_delete() {
    let (app, _dir) = full_category_app();

    let created = create_category_scoped("token-a".into(), create_args("cat-drinks"), app.state())
        .await
        .unwrap();
    assert_eq!(created.id, "cat-drinks");
    create_category_scoped(
        "token-a".into(),
        CreateCategoryArgs {
            id: "cat-bakery".into(),
            name: "Bakery".into(),
            colour: "#f59e0b".into(),
            icon: "croissant".into(),
        },
        app.state(),
    )
    .await
    .unwrap();

    // Ordered by name, and every DTO field is the stored value (a field
    // transposition in the shell mapping would show up here).
    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, "cat-bakery");
    assert_eq!(listed[0].name, "Bakery");
    assert_eq!(listed[0].colour, "#f59e0b");
    assert_eq!(listed[0].icon, "croissant");
    assert_eq!(listed[1].id, "cat-drinks");

    let updated = update_category_scoped(
        "token-a".into(),
        update_args("cat-bakery", "Zebra Bakes"),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(updated.id, "cat-bakery");
    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed[0].id, "cat-drinks");
    assert_eq!(listed[1].name, "Zebra Bakes");

    let deleted = delete_category_scoped(
        "token-a".into(),
        DeleteCategoryArgs {
            id: "cat-bakery".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(deleted.affected_products, 0);
    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "cat-drinks");
}

#[tokio::test]
async fn scoped_category_create_refuses_a_padded_or_control_id() {
    // The id is stored and matched verbatim (products carry it as
    // `category_id`), but core only refuses a blank id: a padded or
    // control-bearing spelling landed as a category no canonical
    // reference names, beside a clean-id twin the unique keys cannot
    // see as the same category.
    let (app, _dir) = full_category_app();
    for bad_id in [" cat-drinks ", "cat-drinks\u{7}"] {
        let result = create_category_scoped(
            "token-a".into(),
            CreateCategoryArgs {
                id: bad_id.into(),
                name: "Drinks".into(),
                colour: "#06b6d4".into(),
                icon: "coffee".into(),
            },
            app.state(),
        )
        .await;
        assert!(
            matches!(result, Err(AppError::Invalid(_))),
            "id {bad_id:?} must refuse, got {result:?}"
        );
    }
    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert!(listed.is_empty(), "a refused id writes no category row");
}

#[tokio::test]
async fn scoped_category_delete_unlinks_products_and_reports_count() {
    let (app, _dir) = full_category_app();
    create_category_scoped("token-a".into(), create_args("cat-drinks"), app.state())
        .await
        .unwrap();
    {
        let state = app.state::<AppState>();
        let conn = state.resolve_store("token-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
                ('p1', 'SKU-1', 'Cola', 5000, 'IDR', 'cat-drinks', NULL, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('p2', 'SKU-2', 'Tea', 4000, 'IDR', 'cat-drinks', NULL, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }

    let deleted = delete_category_scoped(
        "token-a".into(),
        DeleteCategoryArgs {
            id: "cat-drinks".into(),
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(deleted.affected_products, 2);

    // Products survive, unlinked — not deleted with the category.
    let state = app.state::<AppState>();
    let conn = state.resolve_store("token-a").unwrap();
    let db = conn.lock().unwrap();
    let (total, unlinked): (i64, i64) = db
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(category_id IS NULL), 0) FROM products",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((total, unlinked), (2, 2));
}

#[tokio::test]
async fn scoped_category_each_door_enforces_its_own_permission() {
    // Create-only: the create door opens, the other three must not —
    // pinning that update/delete/list gate on their own constants rather
    // than sharing the create gate.
    let (app, _dir) = category_app(&["products:create"]);
    create_category_scoped("token-a".into(), create_args("cat-drinks"), app.state())
        .await
        .unwrap();

    assert!(matches!(
        update_category_scoped(
            "token-a".into(),
            update_args("cat-drinks", "Renamed"),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_category_scoped(
            "token-a".into(),
            DeleteCategoryArgs {
                id: "cat-drinks".into()
            },
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_categories_scoped("token-a".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));

    // Denied writes changed nothing.
    let state = app.state::<AppState>();
    let conn = state.resolve_store("token-a").unwrap();
    let db = conn.lock().unwrap();
    let categories = Store::new(&db).list_categories().unwrap();
    assert_eq!(categories.len(), 1);
    assert_eq!(categories[0].name, "Category cat-drinks");
}

#[tokio::test]
async fn scoped_category_doors_are_isolated_per_store() {
    let (app, _dir) = full_category_app();
    create_category_scoped("token-a".into(), create_args("cat-drinks"), app.state())
        .await
        .unwrap();

    // The other store sees nothing and cannot reach store-a's row by id.
    assert!(
        list_categories_scoped("token-b".into(), app.state())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        update_category_scoped(
            "token-b".into(),
            update_args("cat-drinks", "Hijacked"),
            app.state()
        )
        .await,
        Err(AppError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    assert!(matches!(
        delete_category_scoped(
            "token-b".into(),
            DeleteCategoryArgs {
                id: "cat-drinks".into()
            },
            app.state()
        )
        .await,
        Err(AppError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));

    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Category cat-drinks");
}

#[tokio::test]
async fn scoped_category_update_and_delete_missing_id_are_not_found() {
    let (app, _dir) = full_category_app();
    assert!(matches!(
        update_category_scoped("token-a".into(), update_args("nope", "Nope"), app.state()).await,
        Err(AppError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    assert!(matches!(
        delete_category_scoped(
            "token-a".into(),
            DeleteCategoryArgs { id: "nope".into() },
            app.state()
        )
        .await,
        Err(AppError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
}

#[tokio::test]
async fn scoped_category_duplicate_create_conflicts_and_keeps_original() {
    let (app, _dir) = full_category_app();
    create_category_scoped("token-a".into(), create_args("cat-drinks"), app.state())
        .await
        .unwrap();
    assert!(matches!(
        create_category_scoped(
            "token-a".into(),
            CreateCategoryArgs {
                id: "cat-drinks".into(),
                name: "Other Name".into(),
                colour: "#000000".into(),
                icon: "x".into(),
            },
            app.state()
        )
        .await,
        Err(AppError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::Conflict,
            ..
        })
    ));
    let listed = list_categories_scoped("token-a".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Category cat-drinks");
}

#[tokio::test]
async fn scoped_category_update_delete_list_reject_invalid_session() {
    let (app, _dir) = full_category_app();
    assert!(matches!(
        update_category_scoped("missing".into(), update_args("c", "C"), app.state()).await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        delete_category_scoped(
            "missing".into(),
            DeleteCategoryArgs { id: "c".into() },
            app.state()
        )
        .await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        list_categories_scoped("missing".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
}

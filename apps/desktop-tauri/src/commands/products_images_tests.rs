//! Tests for the desktop product-image doors.
//!
//! products_set_image_scoped takes a concrete tauri::AppHandle (its media
//! root comes from the live handle), so the mock runtime cannot call it; the
//! list and clear doors are driven here against a real store database.

use super::*;

use kasirmu_core::Store;

fn app_with_store() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("lite-token", "user-lite", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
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
fn seed_product_with_images(app: &tauri::App<tauri::test::MockRuntime>) {
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
         VALUES ('prod-1', 'SKU-1', 'Coffee', 50000, 'USD');
         INSERT INTO product_images (product_id, slot, hash, position) VALUES
            ('prod-1', 2, 'bbbb2222cccc3333', 1),
            ('prod-1', 1, 'aaaa1111bbbb2222', 0);",
    )
    .unwrap();
}

#[tokio::test]
async fn list_images_is_slot_ordered_and_empty_for_unknown_products() {
    let (app, _dir) = app_with_store();
    seed_product_with_images(&app);

    let images = products_list_images_scoped("owner-token".into(), "prod-1".into(), app.state())
        .await
        .unwrap();
    assert_eq!(images.len(), 2);
    assert_eq!(
        images.iter().map(|i| i.slot).collect::<Vec<_>>(),
        vec![1, 2],
        "the query orders by slot, not insertion order"
    );
    assert_eq!(images[0].hash, "aaaa1111bbbb2222");
    assert_eq!(
        images[1].position, 1,
        "the alternative keeps its display order"
    );

    let empty = products_list_images_scoped("owner-token".into(), "prod-none".into(), app.state())
        .await
        .unwrap();
    assert!(
        empty.is_empty(),
        "a product with no rows answers an empty list"
    );
}

#[tokio::test]
async fn clear_promotes_the_alternative_and_repeats_safely() {
    let (app, _dir) = app_with_store();
    seed_product_with_images(&app);

    products_clear_image_scoped("owner-token".into(), "prod-1".into(), 1, app.state())
        .await
        .unwrap();
    let after = products_list_images_scoped("owner-token".into(), "prod-1".into(), app.state())
        .await
        .unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(
        after[0].slot, 1,
        "clearing the primary PROMOTES the first alternative into slot 1"
    );
    assert_eq!(
        after[0].hash, "bbbb2222cccc3333",
        "the promoted row is the alternative"
    );

    let again =
        products_clear_image_scoped("owner-token".into(), "prod-1".into(), 1, app.state()).await;
    assert!(
        again.is_ok(),
        "clearing an already-empty slot is not an error: {again:?}"
    );
}

#[tokio::test]
async fn both_reachable_doors_gate_on_products_permissions() {
    let (app, _dir) = app_with_store();
    seed_product_with_images(&app);

    let list = products_list_images_scoped("lite-token".into(), "prod-1".into(), app.state()).await;
    assert!(
        matches!(list, Err(AppError::PermissionDenied(_))),
        "{list:?}"
    );
    let clear =
        products_clear_image_scoped("lite-token".into(), "prod-1".into(), 1, app.state()).await;
    assert!(
        matches!(clear, Err(AppError::PermissionDenied(_))),
        "{clear:?}"
    );

    let ghost = products_list_images_scoped("ghost".into(), "prod-1".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

#[test]
fn set_image_media_root_refuses_when_cache_dir_unresolved() {
    // The door itself needs a concrete AppHandle, so pin its one shell-side
    // gate directly: no media root, no ingest — and the exact error text the
    // original pipeline reported, not a substitute path or a silent default.
    let err = require_media_root(None).unwrap_err();
    assert!(
        matches!(&err, AppError::Internal(msg) if msg == "resolving app cache dir: media root unavailable"),
        "{err:?}"
    );
    let root = PathBuf::from("/cache/kasirmu");
    assert_eq!(require_media_root(Some(root.clone())).unwrap(), root);
}

#[test]
fn image_path_under_refuses_non_canonical_hashes() {
    let root = PathBuf::from("/cache/kasirmu");
    assert_eq!(
        image_path_under(root.clone(), "aaaa1111bbbb2222").unwrap(),
        PathBuf::from("/cache/kasirmu/images/aaaa1111bbbb2222.webp")
    );
    // hash16 is producer-minted lowercase hex (sha256_hex16); anything else
    // must refuse rather than join, or a poisoned hash escapes the media
    // root via traversal / absolute / separator components.
    for bad in [
        "",
        "                ",
        "../../abcd1234xx",
        "..\\..\\abcd123456",
        "/etc/passwd12345",
        "aaaa1111/bbbb222",
        "aaaa1111bbbb222",
        "aaaa1111bbbb22222",
        "gggg1111bbbb2222",
        "AAAA1111BBBB2222",
        "aaaa1111bbbb222\0",
    ] {
        let err = image_path_under(root.clone(), bad).unwrap_err();
        assert!(
            matches!(err, AppError::Core { .. }),
            "{bad:?} must refuse, got {err:?}"
        );
    }
}

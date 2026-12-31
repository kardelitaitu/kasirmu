//! Tests for the desktop product-image doors.
//!
//! All three doors are driven against a real store database. The media root
//! comes from `AppState::media_cache_dir` (startup resolves it), so a fixture
//! can inject one and the set door's ingest is reachable from MockRuntime.

use super::test_seams::image_path_under;
use super::*;
use tauri::Manager as _;

use kasirmu_core::Store;

fn app_with_store() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    app_with_store_and_media(None)
}

/// Same fixture with the media root startup would inject, so the set door's
/// ingest can be driven instead of refusing at its shim gate.
fn app_with_store_and_media(
    media_cache_dir: Option<std::path::PathBuf>,
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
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
    state.media_cache_dir = media_cache_dir;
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
/// The set door's ingest, now that the media root is state: a real PNG is
/// transcoded and content-addressed under the injected root, the slot is
/// readable back through the list door, and clearing removes the assignment.
#[tokio::test]
async fn the_set_door_ingests_a_png_into_the_injected_media_root() {
    let holder = kasirmu_test_support::tempdir();
    let media_root = holder.path().join("media");
    let (app, _dir) = app_with_store_and_media(Some(media_root.clone()));
    seed_product_with_images(&app);
    let source = holder.path().join("photo.png");
    image::RgbaImage::from_pixel(32, 32, image::Rgba([10, 120, 200, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source png");
    let state = app.state::<AppState>();

    let hash = products_set_image_scoped(
        "owner-token".into(),
        "prod-1".into(),
        3,
        source.display().to_string(),
        state.clone(),
    )
    .await
    .expect("owner holds products:update");
    assert_eq!(hash.len(), 16, "the answer is the 16-hex content hash");

    let listed = products_list_images_scoped("owner-token".into(), "prod-1".into(), state.clone())
        .await
        .expect("list is products:read here");
    let slot3 = listed
        .iter()
        .find(|img| img.slot == 3)
        .expect("slot 3 must now be assigned");
    assert_eq!(slot3.hash, hash);

    // The file is content-addressed somewhere under the injected root.
    let mut pending = vec![media_root];
    let mut found = false;
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("media root must exist") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().contains(&hash))
            {
                found = true;
            }
        }
    }
    assert!(
        found,
        "the ingested bytes must live under the injected root"
    );

    products_clear_image_scoped("owner-token".into(), "prod-1".into(), 3, state.clone())
        .await
        .expect("clearing the slot must succeed");
    let after = products_list_images_scoped("owner-token".into(), "prod-1".into(), state.clone())
        .await
        .expect("list after clear");
    assert!(after.iter().all(|img| img.slot != 3), "slot 3 must be gone");
}

/// The set door refuses a slot outside 1..=5 and a caller without
/// products:update before any ingest happens.
#[tokio::test]
async fn the_set_door_refuses_an_out_of_range_slot_and_a_caller_without_the_grant() {
    let holder = kasirmu_test_support::tempdir();
    let (app, _dir) = app_with_store_and_media(Some(holder.path().join("media")));
    seed_product_with_images(&app);
    let source = holder.path().join("photo.png");
    image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]))
        .save_with_format(&source, image::ImageFormat::Png)
        .expect("write the source png");
    let state = app.state::<AppState>();

    for slot in [0, 6, -1] {
        let err = products_set_image_scoped(
            "owner-token".into(),
            "prod-1".into(),
            slot,
            source.display().to_string(),
            state.clone(),
        )
        .await
        .expect_err("a slot outside 1..=5 must refuse");
        assert!(
            matches!(&err, AppError::Invalid(_)),
            "expected a validation refusal for slot {slot}, got {err:?}"
        );
    }

    let err = products_set_image_scoped(
        "lite-token".into(),
        "prod-1".into(),
        1,
        source.display().to_string(),
        state.clone(),
    )
    .await
    .expect_err("a sales:view caller must not write product images");
    assert!(matches!(err, AppError::PermissionDenied(_)), "got {err:?}");
}

//! Door-level tests for the desktop product-bundle shims.
//!
//! The bridge owns the bundle lifecycle suite and the tablet suite only
//! pins the argument DTOs; what this file proves is that each of the six
//! desktop doors resolves its session, enforces its products permission
//! against a LIVE account, reaches the session's store and maps the reply
//! back across IPC.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::product_bundle::{BundleWithItems, ProductBundle};
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-bundle-owner";
const LITE: &str = "tok-bundle-lite";
const STORE: &str = "store-a";

fn bundle_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]',
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('staff-bundle', 'staff-bundle', 'hash', 'Bundle Staff', 'role-owner', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('lite-bundle', 'lite-bundle', 'hash', 'Bundle Lite', 'role-lite', 1,
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        for (id, sku) in [("p-tea", "TEA"), ("p-cup", "CUP"), ("p-set", "TEA-SET")] {
            db.execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at)
                 VALUES (?1, ?2, ?2, 1000, 'IDR', '2026-01-01T00:00:00.000Z',
                         '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
                rusqlite::params![id, sku],
            )
            .unwrap();
        }
    }
    for (token, user, role) in [
        (OWNER, "staff-bundle", "role-owner"),
        (LITE, "lite-bundle", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.to_string(),
            SessionContext::new(
                user.to_string(),
                role.to_string(),
                "term-bundle".to_string(),
                STORE.to_string(),
                "inst-bundle".to_string(),
                "pos".to_string(),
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

fn bundle_args(items: Vec<CreateBundleItemArg>) -> CreateBundleArgs {
    CreateBundleArgs {
        bundle_sku: "TEA-SET".into(),
        name: "Tea Set".into(),
        description: Some("Tea plus cup".into()),
        bundle_price_minor: Some(2500),
        currency: None,
        items,
    }
}

fn item(sku: &str) -> CreateBundleItemArg {
    CreateBundleItemArg {
        sku: sku.into(),
        qty: 1,
        unit_price_minor: Some(1000),
    }
}

fn dummy_bundle() -> BundleWithItems {
    BundleWithItems {
        bundle: ProductBundle {
            id: "bundle-x".into(),
            bundle_sku: "TEA-SET".into(),
            name: "Tea Set".into(),
            description: String::default(),
            bundle_price_minor: Some(2500),
            currency: "IDR".into(),
            active: true,
            created_at: "2026-01-01T00:00:00.000Z".into(),
            updated_at: "2026-01-01T00:00:00.000Z".into(),
        },
        items: vec![],
    }
}

/// Every desktop bundle door under `token`, normalised to
/// `Result<(), AppError>` so one assertion shape covers all six. The
/// gate fires before any body, so the dummy update payload is never
/// persisted by a refused call.
async fn all_doors(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
) -> Vec<(&'static str, Result<(), AppError>)> {
    vec![
        (
            "list_bundles",
            list_bundles_scoped(token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "get_bundle",
            get_bundle_scoped("bundle-x".into(), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "create_bundle",
            create_bundle_scoped(bundle_args(vec![item("TEA")]), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "update_bundle",
            update_bundle_scoped(dummy_bundle(), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "delete_bundle",
            delete_bundle_scoped("bundle-x".into(), token.into(), app.state()).await,
        ),
        (
            "lookup_bundle_by_sku",
            lookup_bundle_by_sku_scoped("TEA-SET".into(), token.into(), app.state())
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn the_bundle_doors_create_read_update_and_delete() {
    let (app, _dir) = bundle_state();

    let made = create_bundle_scoped(
        bundle_args(vec![item("TEA"), item("CUP")]),
        OWNER.into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        made.bundle.currency, "IDR",
        "an omitted currency follows the items, never a hardcoded USD"
    );
    assert_eq!(made.items.len(), 2);
    let id = made.bundle.id.clone();

    let listed = list_bundles_scoped(OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].bundle.id, id);

    let got = get_bundle_scoped(id.clone(), OWNER.into(), app.state())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.bundle.bundle_sku, "TEA-SET");
    assert!(
        get_bundle_scoped("ghost".into(), OWNER.into(), app.state())
            .await
            .unwrap()
            .is_none(),
        "an unknown id reads as absent, not as an error"
    );

    let looked = lookup_bundle_by_sku_scoped("TEA-SET".into(), OWNER.into(), app.state())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(looked.bundle.id, id);
    assert!(
        lookup_bundle_by_sku_scoped("NOPE".into(), OWNER.into(), app.state())
            .await
            .unwrap()
            .is_none()
    );

    let mut renamed = got;
    renamed.bundle.name = "Tea Set Deluxe".into();
    let updated = update_bundle_scoped(renamed, OWNER.into(), app.state())
        .await
        .unwrap();
    assert_eq!(updated.bundle.name, "Tea Set Deluxe");

    delete_bundle_scoped(id.clone(), OWNER.into(), app.state())
        .await
        .unwrap();
    assert!(
        list_bundles_scoped(OWNER.into(), app.state())
            .await
            .unwrap()
            .is_empty(),
        "a deleted bundle leaves the catalog"
    );
}

#[tokio::test]
async fn refused_creates_persist_nothing() {
    let (app, _dir) = bundle_state();

    let empty = create_bundle_scoped(bundle_args(vec![]), OWNER.into(), app.state()).await;
    assert!(
        matches!(empty, Err(AppError::Invalid(_))),
        "empty: {empty:?}"
    );
    let ghost =
        create_bundle_scoped(bundle_args(vec![item("GHOST")]), OWNER.into(), app.state()).await;
    assert!(
        matches!(ghost, Err(AppError::Invalid(_))),
        "ghost: {ghost:?}"
    );
    assert!(
        list_bundles_scoped(OWNER.into(), app.state())
            .await
            .unwrap()
            .is_empty(),
        "refused creates persist nothing"
    );
}

#[tokio::test]
async fn every_bundle_door_refuses_a_role_without_products_permissions() {
    let (app, _dir) = bundle_state();
    // sales:view holds none of products:read/create/update/delete.
    for (door, result) in all_doors(&app, LITE).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a sales:view-only role: {result:?}"
        );
    }
}

#[tokio::test]
async fn every_bundle_door_refuses_an_unknown_session() {
    let (app, _dir) = bundle_state();
    for (door, result) in all_doors(&app, "bogus-token").await {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{door} for an unknown token: {result:?}"
        );
    }
}

/// A holder trashed after login (deleted_at set, is_active still 1)
/// must not keep acting on a live session: session revalidation is
/// windowed and skips the first resolve, so the door gate itself has
/// to read the live roster, not just `is_active`.
#[tokio::test]
async fn every_bundle_door_refuses_a_trashed_but_active_holder() {
    let (app, _dir) = bundle_state();
    // Control: the same session answers before the trash.
    assert!(list_bundles_scoped(OWNER.into(), app.state()).await.is_ok());
    app.state::<AppState>()
        .db
        .lock()
        .await
        .execute(
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'staff-bundle'",
            [],
        )
        .unwrap();

    for (door, result) in all_doors(&app, OWNER).await {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{door} for a trashed-but-active holder: {result:?}"
        );
    }
}

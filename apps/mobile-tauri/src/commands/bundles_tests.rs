use super::*;

#[test]
fn create_bundle_args_deserialize() {
    let json = r#"{"bundle_sku":"BUNDLE-001","name":"Breakfast Combo","description":"Coffee + croissant","bundle_price_minor":1500,"currency":"USD","items":[{"sku":"SKU-1","qty":2,"unit_price_minor":500}]}"#;
    let args: CreateBundleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.bundle_sku, "BUNDLE-001");
    assert_eq!(args.name, "Breakfast Combo");
    assert_eq!(args.description.unwrap(), "Coffee + croissant");
    assert_eq!(args.bundle_price_minor.unwrap(), 1500);
    assert_eq!(args.items.len(), 1);
}

#[test]
fn create_bundle_args_debug() {
    let args = CreateBundleArgs {
        bundle_sku: "B-TEST".into(),
        name: "Test".into(),
        description: None,
        bundle_price_minor: None,
        currency: None,
        items: vec![],
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("B-TEST"));
}

#[test]
fn create_bundle_item_arg_deserialize() {
    let json = r#"{"sku":"SKU-A","qty":3,"unit_price_minor":200}"#;
    let item: CreateBundleItemArg = serde_json::from_str(json).unwrap();
    assert_eq!(item.sku, "SKU-A");
    assert_eq!(item.qty, 3);
    assert_eq!(item.unit_price_minor.unwrap(), 200);
}

#[test]
fn create_bundle_item_arg_debug() {
    let item = CreateBundleItemArg {
        sku: "SKU-X".into(),
        qty: 1,
        unit_price_minor: Some(100),
    };
    let debug = format!("{item:?}");
    assert!(debug.contains("SKU-X"));
    assert!(debug.contains("100"));
}

// ---------------------------------------------------------------------------
// Door-level suite (ported from the desktop shell, 2026-12-31).
//
// The four cases above pin the argument DTOs; none of them calls a registered
// command, which is why this file measured 0% on its six doors. NOTE the tablet
// doors take the token FIRST and the payload second (the desktop takes
// payload-first) - the product-variants trap, and an identical String type
// hides a missed swap.
// ---------------------------------------------------------------------------
#[cfg(test)]
mod doors {
    use crate::commands::bundles::*;
    use crate::error::AppError;
    use crate::state::AppState;
    use kasirmu_core::migrations;
    use kasirmu_core::product_bundle::{BundleWithItems, ProductBundle};
    use kasirmu_core::session::SessionContext;
    use tauri::Manager as _;

    const OWNER: &str = "tok-bundle-owner";
    const LITE: &str = "tok-bundle-lite";

    fn bundle_state() -> tauri::App<tauri::test::MockRuntime> {
        let conn = migrations::fresh_db();
        kasirmu_core::Store::new(&conn)
            .seed_default_roles()
            .unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]',
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('staff-bundle', 'staff-bundle', 'hash', 'Bundle Staff', 'role-owner', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('lite-bundle', 'lite-bundle', 'hash', 'Bundle Lite', 'role-lite', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
        let app = tauri::test::mock_builder()
            .manage(AppState::for_test_with_conn(conn))
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let store = app
            .state::<AppState>()
            .db_manager
            .open_store("store-a")
            .unwrap();
        let db = store.lock().unwrap();
        for (id, sku) in [("p-tea", "TEA"), ("p-cup", "CUP"), ("p-set", "TEA-SET")] {
            db.execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at)
                 VALUES (?1, ?2, ?2, 1000, 'IDR', '2026-07-31T00:00:00.000Z',
                         '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
                rusqlite::params![id, sku],
            )
            .unwrap();
        }
        drop(db);
        for (token, user, role) in [
            (OWNER, "staff-bundle", "role-owner"),
            (LITE, "lite-bundle", "role-lite"),
        ] {
            app.state::<AppState>()
                .session_store
                .write()
                .unwrap()
                .insert(
                    token.into(),
                    SessionContext::new(
                        user.into(),
                        role.into(),
                        "terminal-1".into(),
                        "store-a".into(),
                        "inst-1".into(),
                        "store-pos".into(),
                        None,
                        0,
                    ),
                );
        }
        app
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
                created_at: "2026-07-31T00:00:00.000Z".into(),
                updated_at: "2026-07-31T00:00:00.000Z".into(),
            },
            items: vec![],
        }
    }

    /// Every tablet bundle door under a token, normalised to Result<(), AppError>
    /// so one assertion shape covers all six. The gate fires before any body, so
    /// the dummy update payload is never persisted by a refused call.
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
                get_bundle_scoped(token.into(), "bundle-x".into(), app.state())
                    .await
                    .map(|_| ()),
            ),
            (
                "create_bundle",
                create_bundle_scoped(token.into(), bundle_args(vec![item("TEA")]), app.state())
                    .await
                    .map(|_| ()),
            ),
            (
                "update_bundle",
                update_bundle_scoped(token.into(), dummy_bundle(), app.state())
                    .await
                    .map(|_| ()),
            ),
            (
                "delete_bundle",
                delete_bundle_scoped(token.into(), "bundle-x".into(), app.state()).await,
            ),
            (
                "lookup_bundle_by_sku",
                lookup_bundle_by_sku_scoped(token.into(), "TEA-SET".into(), app.state())
                    .await
                    .map(|_| ()),
            ),
        ]
    }

    #[tokio::test]
    async fn the_bundle_doors_create_read_update_and_delete() {
        let app = bundle_state();

        let made = create_bundle_scoped(
            OWNER.into(),
            bundle_args(vec![item("TEA"), item("CUP")]),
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

        let got = get_bundle_scoped(OWNER.into(), id.clone(), app.state())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got.bundle.bundle_sku, "TEA-SET");
        assert!(
            get_bundle_scoped(OWNER.into(), "ghost".into(), app.state())
                .await
                .unwrap()
                .is_none(),
            "an unknown id reads as absent, not as an error"
        );

        let looked = lookup_bundle_by_sku_scoped(OWNER.into(), "TEA-SET".into(), app.state())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(looked.bundle.id, id);
        assert!(
            lookup_bundle_by_sku_scoped(OWNER.into(), "NOPE".into(), app.state())
                .await
                .unwrap()
                .is_none()
        );

        let mut renamed = got;
        renamed.bundle.name = "Tea Set Deluxe".into();
        let updated = update_bundle_scoped(OWNER.into(), renamed, app.state())
            .await
            .unwrap();
        assert_eq!(updated.bundle.name, "Tea Set Deluxe");

        delete_bundle_scoped(OWNER.into(), id.clone(), app.state())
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
        let app = bundle_state();

        let empty = create_bundle_scoped(OWNER.into(), bundle_args(vec![]), app.state()).await;
        assert!(
            matches!(empty, Err(AppError::Invalid(_))),
            "empty: {empty:?}"
        );

        let ghost =
            create_bundle_scoped(OWNER.into(), bundle_args(vec![item("GHOST")]), app.state()).await;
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
        let app = bundle_state();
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
        let app = bundle_state();
        for (door, result) in all_doors(&app, "bogus-token").await {
            assert!(
                matches!(result, Err(AppError::InvalidSession)),
                "{door} for an unknown token: {result:?}"
            );
        }
    }

    /// A holder trashed after login (deleted_at set, is_active still 1) must not
    /// keep acting on a live session: session revalidation is windowed and skips
    /// the first resolve, so the door gate itself has to read the live roster.
    #[tokio::test]
    async fn every_bundle_door_refuses_a_trashed_but_active_holder() {
        let app = bundle_state();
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
}

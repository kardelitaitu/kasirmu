//! Unit tests for the product-bundle argument DTOs.
//!
//! Relocated verbatim from `apps/desktop-client/src/commands/bundles_tests.rs`, since renamed to desktop-tauri
//! (Wave F); mounted at the foot of the `bundles` bridge module, so
//! `use super::*;` resolves the moved arg structs.

use super::*;

// ── CreateBundleArgs ────────────────────────────────────────────────

#[test]
fn create_bundle_args_deserialize_minimal() {
    let json = r#"{"bundle_sku":"BUNDLE-1","name":"Breakfast Combo","items":[]}"#;
    let args: CreateBundleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.bundle_sku, "BUNDLE-1");
    assert_eq!(args.description, None);
    assert_eq!(args.bundle_price_minor, None);
}

#[test]
fn create_bundle_args_deserialize_full() {
    let json = r#"{"bundle_sku":"BUNDLE-2","name":"Lunch Combo","description":"Great deal","bundle_price_minor":1500,"currency":"IDR","items":[{"sku":"SKU-A","qty":2,"unit_price_minor":750}]}"#;
    let args: CreateBundleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.description.as_deref(), Some("Great deal"));
    assert_eq!(args.bundle_price_minor, Some(1500));
    assert_eq!(args.items.len(), 1);
}

#[test]
fn create_bundle_args_debug() {
    let args = CreateBundleArgs {
        bundle_sku: "BS".into(),
        name: "Test".into(),
        description: None,
        bundle_price_minor: None,
        currency: None,
        items: vec![],
    };
    let d = format!("{args:?}");
    assert!(d.contains("Test"));
}

// ── CreateBundleItemArg ─────────────────────────────────────────────

#[test]
fn create_bundle_item_arg_deserialize_minimal() {
    let json = r#"{"sku":"SKU-1","qty":3}"#;
    let args: CreateBundleItemArg = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "SKU-1");
    assert_eq!(args.qty, 3);
    assert_eq!(args.unit_price_minor, None);
}

#[test]
fn create_bundle_item_arg_deserialize_with_price() {
    let json = r#"{"sku":"SKU-2","qty":1,"unit_price_minor":500}"#;
    let args: CreateBundleItemArg = serde_json::from_str(json).unwrap();
    assert_eq!(args.qty, 1);
    assert_eq!(args.unit_price_minor, Some(500));
}

#[test]
fn create_bundle_item_arg_debug() {
    let args = CreateBundleItemArg {
        sku: "S".into(),
        qty: 5,
        unit_price_minor: Some(100),
    };
    let d = format!("{args:?}");
    assert!(d.contains("S"));
}

/// BUNDLE-CURRENCY-DEFAULT-01: `create_bundle_scoped` hardcoded `"USD"` when the
/// GUI omitted the currency. The GUI always omits it, so every bundle an IDR store
/// creates is priced in a currency its catalog does not use — and a bundle cannot
/// be sold into a cart whose currency disagrees with it. The currency now comes
/// from the bundle's own items, and a caller that names a DIFFERENT one is refused.
#[test]
fn a_bundle_takes_its_currency_from_its_items() {
    let idr = || vec!["IDR".to_string(), "IDR".to_string()];
    assert_eq!(
        resolve_bundle_currency(None, &idr()).unwrap(),
        "IDR",
        "an omitted currency must follow the catalog, never a hardcoded USD"
    );
    assert_eq!(resolve_bundle_currency(Some("IDR"), &idr()).unwrap(), "IDR");
    let mismatch = resolve_bundle_currency(Some("USD"), &idr())
        .expect_err("a currency the items do not use must be refused");
    assert!(
        mismatch.to_string().contains("does not match"),
        "{mismatch}"
    );
    let mixed = resolve_bundle_currency(None, &["IDR".into(), "USD".into()])
        .expect_err("a mixed-currency bundle cannot carry one price");
    assert!(
        mixed.to_string().contains("more than one currency"),
        "{mixed}"
    );
    let empty = resolve_bundle_currency(None, &[])
        .expect_err("a bundle with no items cannot take a currency");
    assert!(empty.to_string().contains("at least one item"), "{empty}");
}

// ── Slice 7: scoped doors (refusal + CRUD) ────────────────────────

fn slice7_seed_products(bridge: &crate::testing::TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    for (id, sku, cur) in [
        ("p-tea", "TEA", "IDR"),
        ("p-cup", "CUP", "IDR"),
        ("p-usd", "USD-ITEM", "USD"),
        ("p-set", "TEA-SET", "IDR"),
    ] {
        db.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) \
             VALUES (?1, ?2, ?2, 1000, ?3, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            rusqlite::params![id, sku, cur],
        )
        .unwrap();
    }
}

fn slice7_bundle_args(items: Vec<CreateBundleItemArg>) -> CreateBundleArgs {
    CreateBundleArgs {
        bundle_sku: "TEA-SET".into(),
        name: "Tea Set".into(),
        description: Some("Tea plus cup".into()),
        bundle_price_minor: Some(2500),
        currency: None,
        items,
    }
}

fn slice7_item(sku: &str) -> CreateBundleItemArg {
    CreateBundleItemArg {
        sku: sku.into(),
        qty: 1,
        unit_price_minor: Some(1000),
    }
}

#[tokio::test]
async fn slice7_bundle_crud_round_trip() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_products(&bridge);
    let create = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_CREATE)
        .await;
    let read = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_READ)
        .await;
    let update = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_UPDATE)
        .await;
    let delete = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_DELETE)
        .await;
    let ctx = bridge.ctx();

    let made = create_bundle_scoped(
        &ctx,
        &create,
        slice7_bundle_args(vec![slice7_item("TEA"), slice7_item("CUP")]),
    )
    .await
    .unwrap();
    assert_eq!(made.bundle.currency, "IDR", "currency follows the items");
    assert_eq!(made.items.len(), 2);
    let id = made.bundle.id.clone();

    assert_eq!(list_bundles_scoped(&ctx, &read).await.unwrap().len(), 1);
    let got = get_bundle_scoped(&ctx, &read, &id).await.unwrap().unwrap();
    assert_eq!(got.bundle.bundle_sku, "TEA-SET");
    assert!(
        get_bundle_scoped(&ctx, &read, "ghost")
            .await
            .unwrap()
            .is_none()
    );
    let looked = lookup_bundle_by_sku_scoped(&ctx, &read, "TEA-SET")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(looked.bundle.id, id);
    assert!(
        lookup_bundle_by_sku_scoped(&ctx, &read, "NOPE")
            .await
            .unwrap()
            .is_none()
    );

    let mut renamed = got;
    renamed.bundle.name = "Tea Set Deluxe".into();
    let updated = update_bundle_scoped(&ctx, &update, renamed).await.unwrap();
    assert_eq!(updated.bundle.name, "Tea Set Deluxe");

    delete_bundle_scoped(&ctx, &delete, &id).await.unwrap();
    assert!(list_bundles_scoped(&ctx, &read).await.unwrap().is_empty());
}

#[tokio::test]
async fn slice7_bundle_refusals() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_products(&bridge);
    let create = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_CREATE)
        .await;
    let read = bridge
        .token_granting(kasirmu_core::permissions::PRODUCTS_READ)
        .await;
    let ctx = bridge.ctx();

    // Empty items, unknown item, mixed currencies, mismatched currency.
    assert!(matches!(
        create_bundle_scoped(&ctx, &create, slice7_bundle_args(vec![])).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        create_bundle_scoped(
            &ctx,
            &create,
            slice7_bundle_args(vec![slice7_item("GHOST")])
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        create_bundle_scoped(
            &ctx,
            &create,
            slice7_bundle_args(vec![slice7_item("TEA"), slice7_item("USD-ITEM")]),
        )
        .await,
        Err(BridgeError::Invalid(_))
    ));
    let mut mismatched = slice7_bundle_args(vec![slice7_item("TEA")]);
    mismatched.currency = Some("USD".into());
    assert!(matches!(
        create_bundle_scoped(&ctx, &create, mismatched).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(
        list_bundles_scoped(&ctx, &read).await.unwrap().is_empty(),
        "refused creates persist nothing"
    );

    // Read-only token refuses write doors; invalid session refuses reads.
    assert!(matches!(
        create_bundle_scoped(&ctx, &read, slice7_bundle_args(vec![slice7_item("TEA")])).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_bundle_scoped(&ctx, &read, "whatever").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_bundles_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_bundle_scoped(&ctx, "bogus", "x").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        lookup_bundle_by_sku_scoped(&ctx, "bogus", "TEA-SET").await,
        Err(BridgeError::InvalidSession)
    ));
}

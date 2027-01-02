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
    assert!(d.contains('S'));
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

// ── Slice 29e: bundle fault doors ───────────────────────────────────
//
// The slice-7 sweep pinned CRUD and refusals, but no fault ever
// reached a bundle door: the `store db lock` arm of all six scoped
// doors and the query-error closing lines were unexercised. A fault
// swallowed as an empty bundle list would present a broken store
// as a catalog with no bundles.

fn s29e_bundle_with_items() -> BundleWithItems {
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

/// Every scoped bundle door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all six.
async fn s29e_all_bundle_doors(
    bridge: &crate::testing::TestBridge,
    create: &str,
    read: &str,
    update: &str,
    delete: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "list_bundles",
            list_bundles_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "get_bundle",
            get_bundle_scoped(&ctx, read, "bundle-x").await.map(|_| ()),
        ),
        (
            "update_bundle",
            update_bundle_scoped(&ctx, update, s29e_bundle_with_items())
                .await
                .map(|_| ()),
        ),
        (
            "delete_bundle",
            delete_bundle_scoped(&ctx, delete, "bundle-x").await,
        ),
        (
            "lookup_bundle_by_sku",
            lookup_bundle_by_sku_scoped(&ctx, read, "TEA-SET")
                .await
                .map(|_| ()),
        ),
        (
            "create_bundle",
            create_bundle_scoped(&ctx, create, slice7_bundle_args(vec![slice7_item("TEA")]))
                .await
                .map(|_| ()),
        ),
    ]
}

async fn s29e_bundle_tokens(
    bridge: &crate::testing::TestBridge,
) -> (String, String, String, String) {
    (
        bridge
            .token_granting(kasirmu_core::permissions::PRODUCTS_CREATE)
            .await,
        bridge
            .token_granting(kasirmu_core::permissions::PRODUCTS_READ)
            .await,
        bridge
            .token_granting(kasirmu_core::permissions::PRODUCTS_UPDATE)
            .await,
        bridge
            .token_granting(kasirmu_core::permissions::PRODUCTS_DELETE)
            .await,
    )
}

#[tokio::test]
async fn s29e_poisoned_store_lock_is_internal_for_every_bundle_door() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_products(&bridge);
    let (create, read, update, delete) = s29e_bundle_tokens(&bridge).await;
    // Control: the same setup answers before the poison.
    assert!(list_bundles_scoped(&bridge.ctx(), &read).await.is_ok());
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let doors = s29e_all_bundle_doors(&bridge, &create, &read, &update, &delete).await;
    assert_eq!(doors.len(), 6, "every scoped bundle door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_broken_store_tables_refuse_not_empty_for_every_bundle_door() {
    // With the bundle and product tables gone, every scoped door
    // faults as a Core (Db) error — never an empty bundle list.
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_products(&bridge);
    let (create, read, update, delete) = s29e_bundle_tokens(&bridge).await;
    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS product_bundles;
             DROP TABLE IF EXISTS bundle_items;
             DROP TABLE IF EXISTS products;",
        )
        .unwrap();
    }
    let doors = s29e_all_bundle_doors(&bridge, &create, &read, &update, &delete).await;
    assert_eq!(doors.len(), 6, "every scoped bundle door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s29e_create_bundle_with_matching_provided_currency_and_no_description() {
    // The caller-named currency arm: a provided currency that MATCHES
    // the items is kept verbatim (only a mismatch refuses), and an
    // absent description stores as empty, not as a refusal.
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_products(&bridge);
    let (create, _read, _update, _delete) = s29e_bundle_tokens(&bridge).await;
    let mut args = slice7_bundle_args(vec![slice7_item("TEA")]);
    args.currency = Some("IDR".into());
    args.description = None;
    let made = create_bundle_scoped(&bridge.ctx(), &create, args)
        .await
        .unwrap();
    assert_eq!(made.bundle.currency, "IDR");
    assert_eq!(made.bundle.description, "");
}

/// A bundle item priced in non-UTF-8 currency bytes refuses as an
/// internal fault: the catalog parser admits only ASCII letters,
/// so this arm is unreachable through a stored row today, but the
/// public byte field must never be lossy-rendered into a code a
/// cart would silently disagree with.
#[test]
fn s35c_bundle_item_currency_refuses_non_utf8_bytes() {
    assert_eq!(
        bundle_item_currency(kasirmu_core::Currency(*b"IDR")).unwrap(),
        "IDR"
    );
    let err = bundle_item_currency(kasirmu_core::Currency([0xff, 0xfe, 0xfd]))
        .expect_err("non-UTF-8 currency bytes must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("invalid currency")),
        "got {err:?}"
    );
}

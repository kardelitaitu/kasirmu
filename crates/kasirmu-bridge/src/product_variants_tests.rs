//! Unit tests for the product-variant command bodies (Wave-A test relocation:
//! moved out of
//! `apps/desktop-client/src/commands/product_variants_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `product_variants.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` reaches the DTOs defined there; `foundation` is a dependency
//! of this crate, so the `Barcode` value-object cases move unchanged. Every
//! case here is a pure validation or serde-conformance check — none of them
//! needs a `TestBridge`, and none constructs a `BridgeCtx`. The desktop command
//! shims still own the IPC surface these DTOs feed, so the assertions pin the
//! same wire shape from the side that now implements it.

use super::*;

// ── Barcode validation ─────────────────────────────────────────

#[test]
fn barcode_empty_is_rejected() {
    let err = foundation::Barcode::new("").unwrap_err();
    assert_eq!(err.field, "barcode");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn barcode_whitespace_only_is_rejected() {
    let err = foundation::Barcode::new("   ").unwrap_err();
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn barcode_valid_ean13_passes() {
    let bc = foundation::Barcode::new("5901234123457").unwrap();
    assert_eq!(bc.as_str(), "5901234123457");
}

#[test]
fn barcode_valid_upca_passes() {
    let bc = foundation::Barcode::new("012345678905").unwrap();
    assert_eq!(bc.as_str(), "012345678905");
}

#[test]
fn barcode_valid_alphanumeric_passes() {
    let bc = foundation::Barcode::new("CODE128-ABC").unwrap();
    assert_eq!(bc.as_str(), "CODE128-ABC");
}

#[test]
fn barcode_trims_whitespace() {
    let bc = foundation::Barcode::new("  4901234567890  ").unwrap();
    assert_eq!(bc.as_str(), "4901234567890");
}

#[test]
fn barcode_optional_when_none_is_ok() {
    // The barcode field is optional in CreateProductVariantArgs and
    // is only validated via foundation::Barcode::new() when Some.
    let args = CreateProductVariantArgs {
        parent_sku: "TEA".into(),
        name: "Green".into(),
        sku: "TEA-GREEN".into(),
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    // When None, no Barcode::new() is called, so validation passes.
    assert!(args.barcode.is_none());
}

// -- DTO struct tests --

#[test]
fn product_variant_dto_debug() {
    let dto = ProductVariantDto {
        id: "v1".into(),
        parent_sku: "TEA".into(),
        name: "Green".into(),
        sku: "TEA-GREEN".into(),
        price: None,
        barcode: None,
        sort_order: 1,
        is_active: true,
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("TEA-GREEN"));
}

#[test]
fn product_variant_dto_serialize() {
    let dto = ProductVariantDto {
        id: "v2".into(),
        parent_sku: "COFFEE".into(),
        name: "Large".into(),
        sku: "COFFEE-L".into(),
        price: Some(MoneyDto {
            minor_units: 550,
            currency: "USD".into(),
        }),
        barcode: Some("4901234567890".into()),
        sort_order: 2,
        is_active: false,
        created_at: "2025-02-01".into(),
        updated_at: "2025-02-01".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["sku"], "COFFEE-L");
    assert_eq!(json["is_active"].as_bool(), Some(false));
}

#[test]
fn money_dto_variant_serialize() {
    let dto = MoneyDto {
        minor_units: 350,
        currency: "IDR".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["minor_units"], 350);
    assert_eq!(json["currency"], "IDR");
}

#[test]
fn create_product_variant_args_deserialize_minimal() {
    let json = r##"{"parent_sku":"TEA","name":"Green","sku":"TEA-GREEN"}"##;
    let args: CreateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.parent_sku, "TEA");
    assert_eq!(args.price_minor, None);
    assert_eq!(args.sort_order, None);
    assert_eq!(args.is_active, None);
}

#[test]
fn create_product_variant_args_debug() {
    let args = CreateProductVariantArgs {
        parent_sku: "P".into(),
        name: "N".into(),
        sku: "S".into(),
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('S'));
}

#[test]
fn create_product_variant_result_serialize() {
    let result = CreateProductVariantResult {
        sku: "NEW-VAR".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "NEW-VAR");
}

#[test]
fn update_product_variant_args_deserialize() {
    let json = r##"{"sku":"TEA-GREEN","name":"Green Tea","is_active":true}"##;
    let args: UpdateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "TEA-GREEN");
    assert_eq!(args.name.as_deref(), Some("Green Tea"));
    assert_eq!(args.is_active, Some(true));
}

#[test]
fn update_product_variant_args_debug() {
    let args = UpdateProductVariantArgs {
        sku: "S".into(),
        name: None,
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('S'));
}

#[test]
fn update_product_variant_result_serialize() {
    let result = UpdateProductVariantResult {
        sku: "UPD-VAR".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "UPD-VAR");
}

// ── Slice 7: scoped doors (0% before; refusal + CRUD) ─────────────

fn slice7_seed_parent(bridge: &crate::testing::TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at) \
         VALUES ('pv-parent', 'TEA', 'Tea', 1000, 'IDR', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn slice7_create_args() -> CreateProductVariantArgs {
    CreateProductVariantArgs {
        parent_sku: "TEA".into(),
        name: "Green".into(),
        sku: "TEA-GREEN".into(),
        price_minor: Some(1500),
        currency: Some("IDR".into()),
        barcode: Some("5901234123457".into()),
        sort_order: Some(2),
        is_active: Some(true),
    }
}

#[tokio::test]
async fn slice7_variant_crud_round_trip() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    let ctx = bridge.ctx();

    let made = create_scoped(&ctx, &create, &slice7_create_args())
        .await
        .unwrap();
    assert_eq!(made.sku, "TEA-GREEN");

    let listed = list_scoped(&ctx, "TEA", &read).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Green");
    assert_eq!(listed[0].price.as_ref().unwrap().minor_units, 1500);
    assert_eq!(listed[0].price.as_ref().unwrap().currency, "IDR");
    assert_eq!(listed[0].barcode.as_deref(), Some("5901234123457"));
    assert_eq!(listed[0].sort_order, 2);

    let got = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    assert_eq!(got.parent_sku, "TEA");
    assert!(get_scoped(&ctx, "NOPE", &read).await.unwrap().is_none());
    assert!(list_scoped(&ctx, "OTHER", &read).await.unwrap().is_empty());

    let upd = UpdateProductVariantArgs {
        sku: "TEA-GREEN".into(),
        name: Some("Matcha".into()),
        price_minor: Some(2000),
        currency: Some("IDR".into()),
        barcode: Some(String::default()),
        sort_order: Some(5),
        is_active: Some(false),
    };
    assert_eq!(
        update_scoped(&ctx, &update, &upd).await.unwrap().sku,
        "TEA-GREEN"
    );
    let after = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    assert_eq!(after.name, "Matcha");
    assert_eq!(after.price.unwrap().minor_units, 2000);
    assert!(after.barcode.is_none(), "empty barcode clears");
    assert_eq!(after.sort_order, 5);
    assert!(!after.is_active);

    delete_scoped(&ctx, "TEA-GREEN", &delete).await.unwrap();
    assert!(
        get_scoped(&ctx, "TEA-GREEN", &read)
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn slice7_variant_refusals() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let ctx = bridge.ctx();

    // Blank identifiers refuse before any write.
    for blank in ["", "   "] {
        assert!(matches!(
            list_scoped(&ctx, blank, &read).await,
            Err(BridgeError::Invalid(_))
        ));
        assert!(matches!(
            get_scoped(&ctx, blank, &read).await,
            Err(BridgeError::Invalid(_))
        ));
        assert!(matches!(
            delete_scoped(&ctx, blank, &read).await,
            Err(BridgeError::Invalid(_))
        ));
    }
    let mut args = slice7_create_args();
    args.name = " ".into();
    assert!(matches!(
        create_scoped(&ctx, &create, &args).await,
        Err(BridgeError::Invalid(_))
    ));
    // Invalid currency and barcode refuse; negative price refuses in core.
    let mut args = slice7_create_args();
    args.currency = Some("XX".into());
    assert!(matches!(
        create_scoped(&ctx, &create, &args).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut args = slice7_create_args();
    args.barcode = Some(" ".into());
    assert!(matches!(
        create_scoped(&ctx, &create, &args).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut args = slice7_create_args();
    args.price_minor = Some(-1);
    assert!(create_scoped(&ctx, &create, &args).await.is_err());
    // Unknown parent (FK) refuses.
    let mut args = slice7_create_args();
    args.parent_sku = "GHOST".into();
    assert!(create_scoped(&ctx, &create, &args).await.is_err());

    // Read-only token refuses every write door.
    assert!(matches!(
        create_scoped(&ctx, &read, &slice7_create_args()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let upd = UpdateProductVariantArgs {
        sku: "TEA-GREEN".into(),
        name: None,
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    assert!(matches!(
        update_scoped(&ctx, &read, &upd).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_scoped(&ctx, "TEA-GREEN", &read).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Unknown variant update refuses by name; blank update name refuses.
    assert!(matches!(
        update_scoped(&ctx, &update, &upd).await,
        Err(BridgeError::Invalid(_))
    ));
    create_scoped(&ctx, &create, &slice7_create_args())
        .await
        .unwrap();
    let mut bad_name = UpdateProductVariantArgs {
        sku: "TEA-GREEN".into(),
        name: Some(" ".into()),
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    assert!(matches!(
        update_scoped(&ctx, &update, &bad_name).await,
        Err(BridgeError::Invalid(_))
    ));
    bad_name.name = None;
    bad_name.price_minor = Some(100);
    bad_name.currency = Some("XX".into());
    assert!(matches!(
        update_scoped(&ctx, &update, &bad_name).await,
        Err(BridgeError::Invalid(_))
    ));
    bad_name.currency = None;
    bad_name.price_minor = None;
    bad_name.barcode = Some(" ".into());
    assert!(matches!(
        update_scoped(&ctx, &update, &bad_name).await,
        Err(BridgeError::Invalid(_))
    ));
    // Invalid session refuses reads.
    assert!(matches!(
        list_scoped(&ctx, "TEA", "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
}

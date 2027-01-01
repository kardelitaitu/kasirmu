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

// ── Slice 29d: fault doors, dropped fields, partial price ──────────

fn s29d_update_args(sku: &str) -> UpdateProductVariantArgs {
    UpdateProductVariantArgs {
        sku: sku.into(),
        name: None,
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    }
}

/// A poisoned store lock faults Internal on every variant door —
/// never an empty list a catalog screen would read as "no variants",
/// and never a write reported as done.
#[tokio::test]
async fn s29d_poisoned_store_lock_is_internal_for_every_door() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    // Control: the same setup answers before the poison.
    assert!(
        list_scoped(&bridge.ctx(), "TEA", &read)
            .await
            .unwrap()
            .is_empty()
    );
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let ctx = bridge.ctx();
    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        ("list", list_scoped(&ctx, "TEA", &read).await.map(|_| ())),
        (
            "get",
            get_scoped(&ctx, "TEA-GREEN", &read).await.map(|_| ()),
        ),
        (
            "create",
            create_scoped(&ctx, &create, &slice7_create_args())
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, &update, &s29d_update_args("TEA-GREEN"))
                .await
                .map(|_| ()),
        ),
        ("delete", delete_scoped(&ctx, "TEA-GREEN", &delete).await),
    ];
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

/// `is_active: Some(false)` on create must land: a variant created
/// inactive (seasonal, not yet sellable) must not silently come back
/// active because the create door dropped the field the update door
/// honours. Omitted optionals default: no price, no barcode, sort 0,
/// active.
#[tokio::test]
async fn s29d_create_honours_is_active_and_defaults_omitted_optionals() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    let mut inactive = slice7_create_args();
    inactive.is_active = Some(false);
    create_scoped(&ctx, &create, &inactive).await.unwrap();
    let got = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    assert!(
        !got.is_active,
        "created-inactive variant must stay inactive"
    );

    let bare = CreateProductVariantArgs {
        parent_sku: "TEA".into(),
        name: "Plain".into(),
        sku: "TEA-PLAIN".into(),
        price_minor: None,
        currency: None,
        barcode: None,
        sort_order: None,
        is_active: None,
    };
    create_scoped(&ctx, &create, &bare).await.unwrap();
    let got = get_scoped(&ctx, "TEA-PLAIN", &read).await.unwrap().unwrap();
    assert!(got.price.is_none());
    assert!(got.barcode.is_none());
    assert_eq!(got.sort_order, 0);
    assert!(got.is_active, "omitted is_active defaults to active");
}

/// Half a price is not no price: `price_minor` without a currency
/// (or a currency without an amount) must refuse instead of silently
/// creating/updating a variant with the price dropped or the old
/// price kept, which the caller would read as the price they sent.
#[tokio::test]
async fn s29d_partial_price_refuses_on_create_and_update() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let ctx = bridge.ctx();

    for (minor, currency) in [(Some(1500), None), (None, Some("IDR".to_string()))] {
        let mut args = slice7_create_args();
        args.price_minor = minor;
        args.currency = currency;
        match create_scoped(&ctx, &create, &args).await {
            Err(BridgeError::Invalid(msg)) => assert!(
                msg.contains("price_minor and currency"),
                "refusal must name the pair; got: {msg}"
            ),
            other => panic!("partial price must refuse Invalid, got {other:?}"),
        }
    }
    assert!(
        get_scoped(&ctx, "TEA-GREEN", &read)
            .await
            .unwrap()
            .is_none(),
        "a refused partial-price create must write nothing"
    );

    create_scoped(&ctx, &create, &slice7_create_args())
        .await
        .unwrap();
    for (minor, currency) in [(Some(9999), None), (None, Some("USD".to_string()))] {
        let mut args = s29d_update_args("TEA-GREEN");
        args.price_minor = minor;
        args.currency = currency;
        match update_scoped(&ctx, &update, &args).await {
            Err(BridgeError::Invalid(msg)) => assert!(
                msg.contains("price_minor and currency"),
                "refusal must name the pair; got: {msg}"
            ),
            other => panic!("partial price must refuse Invalid, got {other:?}"),
        }
    }
    let got = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    let price = got.price.expect("original price must survive refusals");
    assert_eq!(price.minor_units, 1500);
    assert_eq!(price.currency, "IDR");
}

/// The doors slice7 did not pin: a dead token refuses get/create/
/// update/delete (not just list), a sales-only token refuses the
/// reads, deleting an unknown variant faults instead of pretending,
/// a duplicate SKU refuses leaving the original intact, and a
/// barcode can be replaced (not only cleared) by update.
#[tokio::test]
async fn s29d_remaining_session_gate_and_write_arms() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    let lite = bridge.token_granting("sales:view").await;
    let ctx = bridge.ctx();

    assert!(matches!(
        get_scoped(&ctx, "TEA-GREEN", "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_scoped(&ctx, "bogus", &slice7_create_args()).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_scoped(&ctx, "bogus", &s29d_update_args("TEA-GREEN")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        delete_scoped(&ctx, "TEA-GREEN", "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_scoped(&ctx, "TEA", &lite).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_scoped(&ctx, "TEA-GREEN", &lite).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Deleting a variant that does not exist is a fault, not a no-op.
    assert!(
        delete_scoped(&ctx, "NOPE", &delete).await.is_err(),
        "unknown-variant delete must not pretend success"
    );

    create_scoped(&ctx, &create, &slice7_create_args())
        .await
        .unwrap();
    let mut dupe = slice7_create_args();
    dupe.name = "Impostor".into();
    assert!(
        create_scoped(&ctx, &create, &dupe).await.is_err(),
        "duplicate variant SKU must refuse"
    );
    let got = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    assert_eq!(got.name, "Green", "original survives the duplicate attempt");

    let mut rebarcode = s29d_update_args("TEA-GREEN");
    rebarcode.barcode = Some("012345678905".into());
    update_scoped(&ctx, &update, &rebarcode).await.unwrap();
    let got = get_scoped(&ctx, "TEA-GREEN", &read).await.unwrap().unwrap();
    assert_eq!(got.barcode.as_deref(), Some("012345678905"));
    assert_eq!(got.name, "Green", "untouched fields ride the update");
    assert_eq!(got.sort_order, 2);
}

// ── Slice 33d: broken table, blank identifiers, DTO mapping ────────
//
// Slice 29d poisoned the lock but never broke the table itself, and
// slice 7 blanked only `name` on create. A door that folded a missing
// `product_variants` table into an empty list / `None` would present a
// broken catalog as an empty one.

#[tokio::test]
async fn s33d_broken_variant_table_refuses_every_door() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    // Control: the same setup answers before the table goes.
    assert!(
        list_scoped(&bridge.ctx(), "TEA", &read)
            .await
            .unwrap()
            .is_empty()
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE product_variants;")
            .unwrap();
    }
    let ctx = bridge.ctx();
    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        ("list", list_scoped(&ctx, "TEA", &read).await.map(|_| ())),
        (
            "get",
            get_scoped(&ctx, "TEA-GREEN", &read).await.map(|_| ()),
        ),
        (
            "create",
            create_scoped(&ctx, &create, &slice7_create_args())
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_scoped(&ctx, &update, &s29d_update_args("TEA-GREEN"))
                .await
                .map(|_| ()),
        ),
        ("delete", delete_scoped(&ctx, "TEA-GREEN", &delete).await),
    ];
    assert_eq!(results.len(), 5, "every variant door is swept");
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over a broken variant table must fault as Core, not empty/None: {result:?}"
        );
    }
}

#[tokio::test]
async fn s33d_blank_parent_sku_and_update_sku_refuse_by_field() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let ctx = bridge.ctx();

    for (field, blank_parent, blank_sku) in [("parent_sku", true, false), ("sku", false, true)] {
        let mut args = slice7_create_args();
        if blank_parent {
            args.parent_sku = "   ".into();
        }
        if blank_sku {
            args.sku = String::default();
        }
        match create_scoped(&ctx, &create, &args).await {
            Err(BridgeError::Invalid(msg)) => assert!(
                msg.contains(field),
                "blank {field} refusal must name the field; got: {msg}"
            ),
            other => panic!("blank {field} must refuse Invalid, got {other:?}"),
        }
    }
    assert!(
        list_scoped(&ctx, "TEA", &read).await.unwrap().is_empty(),
        "refused blank-identifier creates write nothing"
    );

    match update_scoped(&ctx, &update, &s29d_update_args("  ")).await {
        Err(BridgeError::Invalid(msg)) => assert!(
            msg.contains("sku"),
            "blank update sku refusal must name the field; got: {msg}"
        ),
        other => panic!("blank update sku must refuse Invalid, got {other:?}"),
    }
}

/// The `From<ProductVariant>` mapping field-for-field, including the
/// corrupt-currency fallback: a price whose stored currency bytes are
/// not UTF-8 renders as USD (the established bridge idiom) rather than
/// panicking or dropping the price.
#[test]
fn s33d_variant_dto_maps_every_field_and_corrupt_currency_falls_back() {
    let mut variant = ProductVariant::new("TEA", "Green", "TEA-GREEN");
    variant.id = "s33d-id".into();
    variant.price = Some(Money {
        minor_units: 1500,
        currency: kasirmu_core::Currency(*b"IDR"),
    });
    variant.barcode = Some(foundation::Barcode::new("5901234123457").unwrap());
    variant.sort_order = 7;
    variant.is_active = false;
    variant.created_at = "2026-01-01T00:00:00.000Z".into();
    variant.updated_at = "2026-01-02T00:00:00.000Z".into();

    let dto = ProductVariantDto::from(variant.clone());
    assert_eq!(dto.id, "s33d-id");
    assert_eq!(dto.parent_sku, "TEA");
    assert_eq!(dto.name, "Green");
    assert_eq!(dto.sku, "TEA-GREEN");
    let price = dto.price.expect("price survives mapping");
    assert_eq!(price.minor_units, 1500);
    assert_eq!(price.currency, "IDR");
    assert_eq!(dto.barcode.as_deref(), Some("5901234123457"));
    assert_eq!(dto.sort_order, 7);
    assert!(!dto.is_active);
    assert_eq!(dto.created_at, "2026-01-01T00:00:00.000Z");
    assert_eq!(dto.updated_at, "2026-01-02T00:00:00.000Z");

    variant.price = Some(Money {
        minor_units: 42,
        currency: kasirmu_core::Currency([0xFF, b'A', b'B']),
    });
    let dto = ProductVariantDto::from(variant);
    let price = dto.price.expect("corrupt currency must not drop the price");
    assert_eq!(price.minor_units, 42);
    assert_eq!(price.currency, "USD", "non-UTF8 currency falls back");
}

// ── Slice 35d: barcode-absent update + duplicate-barcode refusal ────
//
// The slice-34 ranking left product_variants.rs one line short: the
// closing brace of the update door's barcode arm, reached only by an
// update that omits `barcode` entirely (every pinned update that got
// that far carried one — clear, valid, or invalid). The store-write
// fault arm beside it was likewise unreached.

#[tokio::test]
async fn s35d_update_without_barcode_preserves_it_and_duplicate_barcode_refuses() {
    let bridge = crate::testing::TestBridge::new();
    slice7_seed_parent(&bridge);
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let ctx = bridge.ctx();

    create_scoped(&ctx, &create, &slice7_create_args())
        .await
        .unwrap();
    let mut second = slice7_create_args();
    second.sku = "TEA-BLACK".into();
    second.name = "Black".into();
    second.barcode = Some("4006381333931".into());
    create_scoped(&ctx, &create, &second).await.unwrap();

    // Omitting `barcode` means "leave it", exactly as omitting the
    // other optional fields does — it must not clear the stored code
    // the way an explicit empty string does.
    let mut rename = s29d_update_args("TEA-GREEN");
    rename.name = Some("Green Renamed".into());
    update_scoped(&ctx, &update, &rename).await.unwrap();
    let after = get_scoped(&ctx, "TEA-GREEN", &read)
        .await
        .unwrap()
        .expect("the variant survives its rename");
    assert_eq!(after.name, "Green Renamed");
    assert_eq!(
        after.barcode.as_deref(),
        Some("5901234123457"),
        "an omitted barcode must preserve the stored barcode"
    );

    // Stealing the other variant's barcode refuses at the store
    // write (unique index), and neither row moves: the name in the
    // same payload must not stick behind the refusal.
    let mut steal = s29d_update_args("TEA-GREEN");
    steal.name = Some("Should Not Stick".into());
    steal.barcode = Some("4006381333931".into());
    let err = update_scoped(&ctx, &update, &steal)
        .await
        .expect_err("a duplicate barcode must refuse the update");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "duplicate barcode must fault as Core: {err:?}"
    );
    let after = get_scoped(&ctx, "TEA-GREEN", &read)
        .await
        .unwrap()
        .expect("the variant survives the refused update");
    assert_eq!(
        after.name, "Green Renamed",
        "the refused rename must not stick"
    );
    assert_eq!(after.barcode.as_deref(), Some("5901234123457"));
    let other = get_scoped(&ctx, "TEA-BLACK", &read)
        .await
        .unwrap()
        .expect("the other variant is untouched");
    assert_eq!(other.barcode.as_deref(), Some("4006381333931"));
}

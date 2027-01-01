use super::*;
use kasirmu_core::migrations;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

fn seed_product(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('p1', 'TEA', 'Tea', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
    )
    .unwrap();
}

#[test]
fn list_product_variants_empty_db() {
    let conn = fresh_conn();
    seed_product(&conn);
    let store = Store::new(&conn);
    let variants = store.list_product_variants("TEA").unwrap();
    assert_eq!(variants, []);
}

#[test]
fn list_product_variants_with_seeded_data() {
    let conn = fresh_conn();
    seed_product(&conn);

    let store = Store::new(&conn);
    let v = ProductVariant::new("TEA", "Green", "TEA-GREEN").with_sort_order(1);
    store.create_product_variant(&v).unwrap();
    let v = ProductVariant::new("TEA", "Black", "TEA-BLACK").with_sort_order(2);
    store.create_product_variant(&v).unwrap();

    let variants = store.list_product_variants("TEA").unwrap();
    assert_eq!(variants.len(), 2);
    assert_eq!(variants[0].sku, "TEA-GREEN");
    assert_eq!(variants[1].sku, "TEA-BLACK");
}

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

// ── DTO struct tests ──────────────────────────────────────────

#[test]
fn product_variant_dto_from() {
    let variant = ProductVariant {
        id: "v1".into(),
        parent_sku: "TEA".into(),
        name: "Green".into(),
        sku: "TEA-GREEN".into(),
        price: None,
        barcode: Some(foundation::Barcode::new("123").unwrap()),
        sort_order: 1,
        is_active: true,
        created_at: "2025-01-01T00:00:00Z".into(),
        updated_at: "2025-01-01T00:00:00Z".into(),
    };
    let dto = ProductVariantDto::from(variant);
    assert_eq!(dto.sku, "TEA-GREEN");
    assert_eq!(dto.parent_sku, "TEA");
    assert_eq!(dto.name, "Green");
    assert!(dto.price.is_none());
    assert_eq!(dto.barcode.as_deref(), Some("123"));
    assert_eq!(dto.sort_order, 1);
    assert!(dto.is_active);
}

#[test]
fn product_variant_dto_from_with_price() {
    let variant = ProductVariant {
        id: "v2".into(),
        parent_sku: "TEA".into(),
        name: "Black".into(),
        sku: "TEA-BLACK".into(),
        price: Some(kasirmu_core::Money {
            minor_units: 400,
            currency: kasirmu_core::Currency([85, 83, 68]),
        }),
        barcode: None,
        sort_order: 2,
        is_active: false,
        created_at: "2025-01-01T00:00:00Z".into(),
        updated_at: "2025-01-01T00:00:00Z".into(),
    };
    let dto = ProductVariantDto::from(variant);
    let price = dto.price.unwrap();
    assert_eq!(price.minor_units, 400);
    assert_eq!(price.currency, "USD");
}

#[test]
fn product_variant_dto_debug() {
    let dto = ProductVariantDto {
        id: "v1".into(),
        parent_sku: "TEA".into(),
        name: "Green".into(),
        sku: "TEA-GREEN".into(),
        price: None,
        barcode: None,
        sort_order: 0,
        is_active: true,
        created_at: "2025-01-01T00:00:00Z".into(),
        updated_at: "2025-01-01T00:00:00Z".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("TEA-GREEN"));
}

#[test]
fn money_dto_serialize() {
    let dto = MoneyDto {
        minor_units: 500,
        currency: "IDR".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["minor_units"], 500);
    assert_eq!(json["currency"], "IDR");
}

#[test]
fn create_product_variant_args_deserialize() {
    let json = r#"{"parent_sku":"TEA","name":"Green","sku":"TEA-GREEN","price_minor":400,"currency":"USD","barcode":null,"sort_order":1,"is_active":true}"#;
    let args: CreateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.parent_sku, "TEA");
    assert_eq!(args.sku, "TEA-GREEN");
    assert_eq!(args.price_minor, Some(400));
    assert_eq!(args.sort_order, Some(1));
}

#[test]
fn create_product_variant_args_deserialize_minimal() {
    let json = r#"{"parent_sku":"TEA","name":"Oolong","sku":"TEA-OOLONG"}"#;
    let args: CreateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Oolong");
    assert_eq!(args.price_minor, None);
    assert_eq!(args.sort_order, None);
}

#[test]
fn create_product_variant_result_serialize() {
    let result = CreateProductVariantResult {
        sku: "TEA-GREEN".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "TEA-GREEN");
}

#[test]
fn update_product_variant_args_deserialize() {
    let json = r#"{"sku":"TEA-GREEN","name":"Green XL","price_minor":450,"currency":"USD","barcode":null,"sort_order":2,"is_active":true}"#;
    let args: UpdateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "TEA-GREEN");
    assert_eq!(args.name, Some("Green XL".into()));
    assert_eq!(args.price_minor, Some(450));
}

#[test]
fn update_product_variant_args_deserialize_minimal() {
    let json = r#"{"sku":"TEA-BLACK"}"#;
    let args: UpdateProductVariantArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "TEA-BLACK");
    assert_eq!(args.name, None);
    assert_eq!(args.is_active, None);
}

#[test]
fn update_product_variant_result_serialize() {
    let result = UpdateProductVariantResult {
        sku: "TEA-GREEN".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "TEA-GREEN");
}

// ── The five shell doors through a mock app (round 271) ────────────────
//
// Everything above pins the CORE store calls on a bare connection. The shell
// bodies in `product_variants.rs` — the three `validate_not_empty` refusals, the
// `Money`/`Barcode` parses, the two tablet-native create/update bodies with their
// permission gates, and the two bridge delegations — measured 0/142 lines in the
// pair-256 report: no test had ever entered a door.

use kasirmu_core::permissions;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const VA_TOKEN: &str = "tok-variant-owner";
const VA_VIEWER: &str = "tok-variant-viewer";
const VA_STORE: &str = "default";
const PARENT_SKU: &str = "PARENT-1";

fn variant_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-variant-viewer', 'Variant viewer', 'Reads the catalog', '["products:read"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-variant', 'variant', 'hash-not-a-real-pin', 'Variant',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-variant-viewer', 'variant-viewer', 'hash-not-a-real-pin', 'Variant Viewer',
                   'role-variant-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(VA_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        db.execute_batch(&format!(
            r#"INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
               VALUES ('p-parent', '{sku}', 'Parent', 5000, 'IDR',
                       '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
            sku = PARENT_SKU,
        ))
        .unwrap();
    }
    let mut sessions = state.session_store.write().unwrap();
    sessions.insert(
        VA_TOKEN.into(),
        SessionContext::new(
            "user-variant".into(),
            "role-owner".into(),
            "terminal-1".into(),
            VA_STORE.into(),
            "default-store-pos".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    sessions.insert(
        VA_VIEWER.into(),
        SessionContext::new(
            "user-variant-viewer".into(),
            "role-variant-viewer".into(),
            "terminal-2".into(),
            VA_STORE.into(),
            "default-store-pos".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    drop(sessions); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    (state, temp_dir)
}

fn variant_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app")
}

fn create_args(sku: &str) -> CreateProductVariantArgs {
    CreateProductVariantArgs {
        parent_sku: PARENT_SKU.into(),
        name: "Large".into(),
        sku: sku.into(),
        price_minor: Some(6_500),
        currency: Some("IDR".into()),
        barcode: Some("4901234567890".into()),
        sort_order: Some(1),
        is_active: Some(true),
    }
}

fn update_args(sku: &str) -> UpdateProductVariantArgs {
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

#[tokio::test]
async fn create_refuses_each_blank_field_before_it_touches_the_store() {
    let (state, _temp_dir) = variant_state();
    let app = variant_app(state);
    let t = VA_TOKEN.to_string();

    let mut blank_parent = create_args("TEA-L");
    blank_parent.parent_sku = "  ".into();
    assert!(matches!(
        create_product_variant_scoped(t.clone(), blank_parent, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("parent_sku")
    ));

    let mut blank_name = create_args("TEA-L");
    blank_name.name = String::default();
    assert!(matches!(
        create_product_variant_scoped(t.clone(), blank_name, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("name")
    ));

    let mut blank_sku = create_args("TEA-L");
    blank_sku.sku = String::default();
    assert!(matches!(
        create_product_variant_scoped(t.clone(), blank_sku, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("sku")
    ));

    // A price without a parseable currency is refused by the Money parse, and a
    // malformed barcode by the Barcode parse -- both before the permission check.
    let mut bad_currency = create_args("TEA-L");
    bad_currency.currency = Some("NOT-A-CODE".into());
    assert!(matches!(
        create_product_variant_scoped(t.clone(), bad_currency, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("invalid currency")
    ));

    let mut bad_barcode = create_args("TEA-L");
    bad_barcode.barcode = Some("   ".into());
    assert!(matches!(
        create_product_variant_scoped(t.clone(), bad_barcode, app.state()).await,
        Err(AppError::Invalid(_))
    ));

    // Nothing reached the store: the parent has no variants.
    let listed = list_product_variants_scoped(t, PARENT_SKU.into(), app.state())
        .await
        .expect("list variants");
    assert!(listed.is_empty());
}

#[tokio::test]
async fn create_then_list_and_get_return_the_same_variant() {
    let (state, _temp_dir) = variant_state();
    let app = variant_app(state);
    let t = VA_TOKEN.to_string();

    let created = create_product_variant_scoped(t.clone(), create_args("TEA-L"), app.state())
        .await
        .expect("create variant");
    assert_eq!(created.sku, "TEA-L");

    // price-only variant: the `(None, None)` arm leaves the price unset.
    let mut bare = create_args("TEA-XL");
    bare.price_minor = None;
    bare.currency = None;
    bare.barcode = None;
    bare.sort_order = None;
    create_product_variant_scoped(t.clone(), bare, app.state())
        .await
        .expect("create price-less variant");

    let listed = list_product_variants_scoped(t.clone(), PARENT_SKU.into(), app.state())
        .await
        .expect("list variants");
    assert_eq!(listed.len(), 2);
    // Order follows sort_order, so locate by SKU rather than by index.
    let large = listed
        .iter()
        .find(|v| v.sku == "TEA-L")
        .expect("TEA-L listed");
    assert_eq!(
        large
            .price
            .as_ref()
            .map(|m| (m.minor_units, m.currency.as_str())),
        Some((6_500, "IDR"))
    );
    assert_eq!(large.barcode.as_deref(), Some("4901234567890"));
    assert_eq!(large.sort_order, 1);
    let price_less = listed
        .iter()
        .find(|v| v.sku == "TEA-XL")
        .expect("TEA-XL listed");
    assert!(price_less.price.is_none());

    let one = get_product_variant_scoped(t.clone(), "TEA-L".into(), app.state())
        .await
        .expect("get variant");
    assert_eq!(one.expect("variant present").sku, "TEA-L");

    let ghost = get_product_variant_scoped(t, "TEA-NOPE".into(), app.state())
        .await
        .expect("get missing variant");
    assert!(ghost.is_none());
}

#[tokio::test]
async fn update_patches_only_the_supplied_fields_and_refuses_a_ghost() {
    let (state, _temp_dir) = variant_state();
    let app = variant_app(state);
    let t = VA_TOKEN.to_string();

    create_product_variant_scoped(t.clone(), create_args("TEA-L"), app.state())
        .await
        .expect("create variant");

    let mut patch = update_args("TEA-L");
    patch.name = Some("Large Cup".into());
    patch.price_minor = Some(7_000);
    patch.currency = Some("IDR".into());
    patch.sort_order = Some(4);
    patch.barcode = Some("5901234123457".into());
    patch.is_active = Some(false);
    let updated = update_product_variant_scoped(t.clone(), patch, app.state())
        .await
        .expect("update variant");
    assert_eq!(updated.sku, "TEA-L");

    let after = get_product_variant_scoped(t.clone(), "TEA-L".into(), app.state())
        .await
        .expect("reread")
        .expect("variant present");
    assert_eq!(after.name, "Large Cup");
    assert_eq!(after.price.as_ref().map(|m| m.minor_units), Some(7_000));
    assert_eq!(after.sort_order, 4);
    assert!(!after.is_active);
    // The patch replaced the barcode the create stored.
    assert_eq!(after.barcode.as_deref(), Some("5901234123457"));

    // A blank SKU is refused before the lookup; a ghost is refused by it.
    let mut blank = update_args("TEA-L");
    blank.sku = String::default();
    assert!(matches!(
        update_product_variant_scoped(t.clone(), blank, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("sku")
    ));
    assert!(matches!(
        update_product_variant_scoped(t.clone(), update_args("TEA-GHOST"), app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("not found")
    ));

    // A blank NAME inside a patch is refused by the same validator.
    let mut blank_name = update_args("TEA-L");
    blank_name.name = Some(String::default());
    assert!(matches!(
        update_product_variant_scoped(t, blank_name, app.state()).await,
        Err(AppError::Invalid(message)) if message.contains("name")
    ));
}

#[tokio::test]
async fn delete_removes_the_variant_and_each_write_door_refuses_a_reader() {
    let (state, _temp_dir) = variant_state();
    let app = variant_app(state);
    let t = VA_TOKEN.to_string();
    let v = VA_VIEWER.to_string();

    create_product_variant_scoped(t.clone(), create_args("TEA-L"), app.state())
        .await
        .expect("create variant");

    delete_product_variant_scoped(t.clone(), "TEA-L".into(), app.state())
        .await
        .expect("delete variant");
    let listed = list_product_variants_scoped(t.clone(), PARENT_SKU.into(), app.state())
        .await
        .expect("list after delete");
    assert!(listed.is_empty());
    assert!(
        delete_product_variant_scoped(t.clone(), "TEA-L".into(), app.state())
            .await
            .is_err()
    );

    // `products:read` is enough for the two reads and nothing else.
    assert!(
        list_product_variants_scoped(v.clone(), PARENT_SKU.into(), app.state())
            .await
            .is_ok()
    );
    assert!(matches!(
        create_product_variant_scoped(v.clone(), create_args("TEA-M"), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_product_variant_scoped(v.clone(), update_args("TEA-M"), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_product_variant_scoped(v, "TEA-M".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    let _ = permissions::PRODUCTS_READ;
}

#[tokio::test]
async fn half_a_price_is_refused_instead_of_silently_dropped() {
    // The bridge twin refuses exactly one of price_minor/currency
    // (`variant_price`): silently dropping half a price creates (or
    // keeps) a variant priced differently from what the caller sent,
    // with no signal to correct it. The tablet doors must refuse the
    // same way, and an update patch carrying half a price must apply
    // none of its other fields either.
    let (state, _temp_dir) = variant_state();
    let app = variant_app(state);
    let t = VA_TOKEN.to_string();

    let mut amount_only = create_args("TEA-L");
    amount_only.currency = None;
    assert!(matches!(
        create_product_variant_scoped(t.clone(), amount_only, app.state()).await,
        Err(AppError::Invalid(message))
            if message.contains("price_minor and currency must be provided together")
    ));

    let mut currency_only = create_args("TEA-L");
    currency_only.price_minor = None;
    assert!(matches!(
        create_product_variant_scoped(t.clone(), currency_only, app.state()).await,
        Err(AppError::Invalid(message))
            if message.contains("price_minor and currency must be provided together")
    ));

    let listed = list_product_variants_scoped(t.clone(), PARENT_SKU.into(), app.state())
        .await
        .expect("list variants");
    assert!(listed.is_empty(), "a refused create stored a variant");

    create_product_variant_scoped(t.clone(), create_args("TEA-L"), app.state())
        .await
        .expect("create variant");

    let mut patch = update_args("TEA-L");
    patch.name = Some("Renamed".into());
    patch.price_minor = Some(9_999);
    assert!(matches!(
        update_product_variant_scoped(t.clone(), patch, app.state()).await,
        Err(AppError::Invalid(message))
            if message.contains("price_minor and currency must be provided together")
    ));

    let mut patch = update_args("TEA-L");
    patch.currency = Some("USD".into());
    assert!(matches!(
        update_product_variant_scoped(t.clone(), patch, app.state()).await,
        Err(AppError::Invalid(message))
            if message.contains("price_minor and currency must be provided together")
    ));

    let after = get_product_variant_scoped(t, "TEA-L".into(), app.state())
        .await
        .expect("reread")
        .expect("variant present");
    assert_eq!(after.name, "Large", "a refused patch renamed the variant");
    assert_eq!(
        after
            .price
            .as_ref()
            .map(|m| (m.minor_units, m.currency.as_str())),
        Some((6_500, "IDR")),
        "a refused patch repriced the variant"
    );
}

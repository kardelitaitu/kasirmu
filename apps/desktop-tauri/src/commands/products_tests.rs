//! The product catalog doors, driven through a real mock app.
//!
//! \`products.rs\` keeps fifteen \`#[tauri::command]\` shims that borrow a
//! \`BridgeCtx\` and delegate to \`kasirmu_bridge::products\`; the module doc names
//! this file as the sibling that reaches the re-exported DTOs, and the four
//! \`#[cfg(test)]\` helpers (\`run_list_products\`, \`run_lookup_by_barcode\`,
//! \`run_lookup_product_by_sku\`, \`run_get_product_track_serial_batch\`) exist for
//! it. Before this file the module measured 0 / 193 lines: the bridge owns the
//! bodies and its own tests, but nothing entered the shell surface.
//!
//! Invariants pinned here:
//! * the store database is the one the SESSION resolves to (store-a), so a
//!   product created through the shim is visible to every other shim,
//! * a write is asserted by RE-READING through a different door, never by the
//!   write's own result,
//! * the fire-and-forget search signal answers \`Ok\` even for an unknown SKU
//!   (ADR #37 D3: a tracking failure must never fail an add-to-cart).

use super::test_adapters::{
    run_get_product_track_serial_batch, run_list_products, run_lookup_by_barcode,
    run_lookup_product_by_sku,
};
use super::*;
use kasirmu_core::Store;
use kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const PRODUCTS_TOKEN: &str = "tok-products-shim";
const PRODUCTS_STORE: &str = "store-a";

/// A provisioned global db whose caller is the Owner preset (every product
/// gate is a plain permission check; the owner keeps them all reachable) plus
/// one provisioned store db.
fn products_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-products', 'catalog', 'hash-not-a-real-pin', 'Catalog',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(PRODUCTS_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        PRODUCTS_TOKEN.into(),
        SessionContext::new(
            "user-products".into(),
            "role-owner".into(),
            "terminal-1".into(),
            PRODUCTS_STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn products_mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn products_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn new_product(sku: &str, name: &str, price_minor: i64, stock: i64) -> CreateProductScopedArgs {
    CreateProductScopedArgs {
        sku: sku.into(),
        name: name.into(),
        price_minor,
        currency: "IDR".into(),
        category_id: None,
        barcode: Some(format!("899{sku}")),
        initial_stock: stock,
        tax_rate_ids: Vec::new(),
        product_type: "retail".into(),
        cost_minor: 0,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
    }
}

fn updated_product(sku: &str, name: &str, price_minor: i64) -> UpdateProductScopedArgs {
    UpdateProductScopedArgs {
        sku: sku.into(),
        name: name.into(),
        price_minor,
        currency: "IDR".into(),
        category_id: None,
        barcode: Some(format!("899{sku}")),
        tax_rate_ids: Vec::new(),
        product_type: Some("retail".into()),
        cost_minor: Some(price_minor / 2),
        brand: Some(Some("Shim Brand".into())),
        rack_location: Some(Some("R-1".into())),
        notes: None,
        unit: Some(Some("pcs".into())),
        is_active: Some(true),
        default_supplier_id: None,
    }
}

fn find<'a>(products: &'a [ProductDto], sku: &str) -> &'a ProductDto {
    products
        .iter()
        .find(|item| item.sku == sku)
        .unwrap_or_else(|| panic!("{sku} missing from {products:?}"))
}

#[tokio::test]
async fn catalog_reads_and_helpers_round_trip_a_created_product() {
    let (state, _temp_dir) = products_state();
    let app = products_mock_app(state);
    let t = PRODUCTS_TOKEN.to_string();

    let created = products_ok(
        "create_product_scoped",
        create_product_scoped(
            t.clone(),
            new_product("SKU-1", "Test Widget", 125_000, 10),
            app.state(),
        )
        .await,
    );
    assert_eq!(created.sku, "SKU-1");

    let listed = products_ok(
        "list_products_scoped",
        list_products_scoped(app.state(), t.clone()).await,
    );
    let widget = find(&listed, "SKU-1");
    assert_eq!(widget.sku, "SKU-1");
    assert_eq!(widget.name, "Test Widget");
    assert_eq!(widget.price.minor_units, 125_000);
    assert_eq!(widget.price.currency, "IDR");
    assert_eq!(widget.stock_qty, Some(10));
    assert!(widget.in_stock, "ten units in stock must read sellable");

    let by_barcode = products_ok(
        "lookup_by_barcode_scoped",
        lookup_by_barcode_scoped(t.clone(), "899SKU-1".into(), app.state()).await,
    );
    assert_eq!(by_barcode.map(|item| item.sku), Some("SKU-1".to_string()));

    let by_sku = products_ok(
        "lookup_product_by_sku_scoped",
        lookup_product_by_sku_scoped(t.clone(), "SKU-1".into(), app.state()).await,
    );
    assert_eq!(
        by_sku.map(|item| item.name),
        Some("Test Widget".to_string())
    );

    let ghost = products_ok(
        "lookup_product_by_sku_scoped (absent)",
        lookup_product_by_sku_scoped(t.clone(), "SKU-GHOST".into(), app.state()).await,
    );
    assert!(ghost.is_none(), "an unknown SKU must read as None");

    let single = products_ok(
        "get_product_track_serial_scoped",
        get_product_track_serial_scoped(t.clone(), "SKU-1".into(), app.state()).await,
    );
    assert!(
        !single,
        "a retail product does not track serials by default"
    );

    let batch = products_ok(
        "get_product_track_serial_batch_scoped",
        get_product_track_serial_batch_scoped(
            t.clone(),
            vec!["SKU-1".into(), "SKU-GHOST".into()],
            app.state(),
        )
        .await,
    );
    assert_eq!(batch.len(), 2, "one row per requested SKU: {batch:?}");
    assert_eq!(batch[0].sku, "SKU-1");
    assert!(!batch[0].track_serial);

    // The four helpers the module doc keeps for this file: exercise them on the
    // same provisioned store so the retention comment stays true.
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store(PRODUCTS_STORE)
        .unwrap();
    let db = conn.lock().unwrap();
    let helper_rows = products_ok("run_list_products", run_list_products(&db));
    assert_eq!(helper_rows.len(), 1);
    let helper_barcode = products_ok(
        "run_lookup_by_barcode",
        run_lookup_by_barcode(&db, "899SKU-1"),
    );
    assert_eq!(
        helper_barcode.map(|item| item.sku),
        Some("SKU-1".to_string())
    );
    let helper_sku = products_ok(
        "run_lookup_product_by_sku",
        run_lookup_product_by_sku(&db, "SKU-1"),
    );
    assert_eq!(
        helper_sku.map(|item| item.name),
        Some("Test Widget".to_string())
    );
    let store = kasirmu_core::Store::new(&db);
    let helper_batch = products_ok(
        "run_get_product_track_serial_batch",
        run_get_product_track_serial_batch(&store, &["SKU-1".to_string()]),
    );
    assert_eq!(helper_batch.len(), 1);
}

#[tokio::test]
async fn update_adjust_and_warehouse_doors_write_the_store() {
    let (state, _temp_dir) = products_state();
    let app = products_mock_app(state);
    let t = PRODUCTS_TOKEN.to_string();

    products_ok(
        "create_product_scoped",
        create_product_scoped(
            t.clone(),
            new_product("SKU-2", "Old Name", 50_000, 12),
            app.state(),
        )
        .await,
    );

    let updated = products_ok(
        "update_product_scoped",
        update_product_scoped(
            t.clone(),
            updated_product("SKU-2", "New Name", 75_000),
            app.state(),
        )
        .await,
    );
    assert_eq!(updated.sku, "SKU-2");

    let after_update = products_ok(
        "list_products_scoped (after update)",
        list_products_scoped(app.state(), t.clone()).await,
    );
    let reread = find(&after_update, "SKU-2");
    assert_eq!(reread.name, "New Name");
    assert_eq!(reread.price.minor_units, 75_000);
    assert_eq!(reread.cost_minor, 37_500);
    assert_eq!(reread.brand.as_deref(), Some("Shim Brand"));
    assert_eq!(reread.rack_location.as_deref(), Some("R-1"));
    assert_eq!(reread.unit.as_deref(), Some("pcs"));

    let remaining = products_ok(
        "adjust_stock_scoped",
        adjust_stock_scoped(
            t.clone(),
            AdjustStockArgs {
                sku: "SKU-2".into(),
                delta: -5,
                reason: "stock-take".into(),
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(remaining, 7, "twelve minus five");

    let after_adjust = products_ok(
        "list_products_scoped (after adjust)",
        list_products_scoped(app.state(), t.clone()).await,
    );
    let after = find(&after_adjust, "SKU-2");
    assert_eq!(after.stock_qty, Some(7));

    let warehouse = products_ok(
        "list_warehouse_products_at_location",
        list_warehouse_products_at_location(
            app.state(),
            t.clone(),
            CANONICAL_DEFAULT_LOCATION_UUID.to_string(),
        )
        .await,
    );
    assert!(
        warehouse.iter().any(|item| item.sku == "SKU-2"),
        "the initial stock lands at the canonical default location: {warehouse:?}"
    );
}

#[tokio::test]
async fn recipe_doors_round_trip_a_composite() {
    let (state, _temp_dir) = products_state();
    let app = products_mock_app(state);
    let t = PRODUCTS_TOKEN.to_string();

    products_ok(
        "create_product_scoped (ingredient)",
        create_product_scoped(
            t.clone(),
            new_product("SKU-ING", "Ingredient", 2_000, 100),
            app.state(),
        )
        .await,
    );
    products_ok(
        "create_product_scoped (parent)",
        create_product_scoped(
            t.clone(),
            new_product("SKU-BUNDLE", "Bundle", 9_000, 5),
            app.state(),
        )
        .await,
    );

    let listed = products_ok(
        "list_products_scoped",
        list_products_scoped(app.state(), t.clone()).await,
    );
    let ingredient_id = find(&listed, "SKU-ING").id.clone();
    let parent_id = find(&listed, "SKU-BUNDLE").id.clone();

    let set = products_ok(
        "set_recipe_scoped",
        set_recipe_scoped(
            t.clone(),
            SetRecipeScopedArgs {
                parent_product_id: parent_id.clone(),
                ingredients: vec![RecipeIngredientInputDto {
                    ingredient_product_id: ingredient_id,
                    quantity_required: 2,
                    unit: "pcs".into(),
                }],
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(set.len(), 1);
    assert_eq!(set[0].ingredient_sku, "SKU-ING");
    assert_eq!(set[0].quantity_required, 2);
    assert_eq!(set[0].unit, "pcs");

    let read = products_ok(
        "get_recipe_scoped",
        get_recipe_scoped(t.clone(), parent_id.clone(), app.state()).await,
    );
    assert_eq!(read, set, "the read door returns what the write stored");

    let removed = products_ok(
        "delete_recipe_scoped",
        delete_recipe_scoped(t.clone(), parent_id.clone(), app.state()).await,
    );
    assert_eq!(removed, 1);

    let empty = products_ok(
        "get_recipe_scoped (cleared)",
        get_recipe_scoped(t.clone(), parent_id, app.state()).await,
    );
    assert!(empty.is_empty(), "a cleared recipe reads as no rows");
}

#[tokio::test]
async fn delete_and_the_search_signal_survive_a_missing_product() {
    let (state, _temp_dir) = products_state();
    let app = products_mock_app(state);
    let t = PRODUCTS_TOKEN.to_string();

    products_ok(
        "create_product_scoped",
        create_product_scoped(
            t.clone(),
            new_product("SKU-3", "Disposable", 1_000, 3),
            app.state(),
        )
        .await,
    );

    // ADR #37 D3: the signal is fire-and-forget, so an unknown SKU must not
    // surface a failure — the warn branch is the whole point of the door.
    products_ok(
        "record_product_search_scoped (known)",
        record_product_search_scoped(t.clone(), "SKU-3".into(), app.state()).await,
    );
    products_ok(
        "record_product_search_scoped (absent)",
        record_product_search_scoped(t.clone(), "SKU-GHOST".into(), app.state()).await,
    );

    assert!(
        delete_product_scoped(
            t.clone(),
            DeleteProductScopedArgs {
                sku: "SKU-GHOST".into()
            },
            app.state(),
        )
        .await
        .is_err(),
        "deleting an unknown SKU must refuse rather than answer Ok"
    );

    products_ok(
        "delete_product_scoped",
        delete_product_scoped(
            t.clone(),
            DeleteProductScopedArgs {
                sku: "SKU-3".into(),
            },
            app.state(),
        )
        .await,
    );

    let listed = products_ok(
        "list_products_scoped (after delete)",
        list_products_scoped(app.state(), t.clone()).await,
    );
    assert!(
        listed.iter().all(|item| item.sku != "SKU-3"),
        "the deleted product must leave the catalog: {listed:?}"
    );
}

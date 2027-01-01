//! Integration-style unit tests for the product command bodies (Wave-A test
//! relocation: moved out of
//! `apps/desktop-client/src/commands/products_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `products.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs and the `run_*` `&Connection` helpers the
//! desktop shims delegate to.
//!
//! Harness mapping: `migrations::fresh_db()` becomes the crate's own
//! `testing::temp_conn` (same fully-migrated in-memory database, reached
//! through the shared seam); `AppState::for_test()` /
//! `for_test_with_conn(conn)` plus a `tauri::test::mock_builder()` app become
//! `TestBridge::new()` / `TestBridge::new().with_conn(conn)`, with sessions
//! seeded through `TestBridge::sessions()`; `state.resolve_session(t)` becomes
//! `ctx.resolve_session(t)` on the borrowed context. Commands map to the bridge
//! fn the shim's adapter delegates to (`create_product_scoped` ->
//! `create_scoped`, `update_product_scoped` -> `update_scoped`), taking
//! `(ctx, token, &args)`. `AppError::` maps 1:1 onto `BridgeError::` with the
//! message text unchanged.
//!
//! One non-mechanical mapping is recorded here: the desktop file's
//! `commands::authz::require_permission_for_user(store, user, perm)` is a
//! three-line desktop wrapper that never entered the bridge, so
//! `edit_cost_permission_membership_is_manager_only` asserts the same role
//! membership on the underlying `Store::require_permission` call it makes,
//! matching `CoreError::PermissionDenied`. The fact pinned is unchanged.

use super::*;
use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::session::SessionContext;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    temp_conn()
}

#[test]
fn list_products_empty_db() {
    let conn = fresh_conn();
    let products = run_list_products(&conn).unwrap();
    assert!(products.is_empty());
}

#[test]
fn list_products_with_seeded_data() {
    let conn = fresh_conn();

    // Seed some products directly via SQL.
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-drinks', 'Drinks', '#06b6d4', ''),
            ('cat-food',   'Food',   '#f97316', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE',  'Caffè Latte',  450, 'USD', 'cat-drinks', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p2', 'BAGEL',  'Plain Bagel',   250, 'USD', 'cat-food',   NULL,           '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p3', 'BROWNIE','Fudge Brownie', 295, 'USD', 'cat-food',   '4901234567906', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES
            ('p1', 50),
            ('p2', 12);",
    )
    .unwrap();

    let products = run_list_products(&conn).unwrap();
    assert_eq!(products.len(), 3);

    // Check LATTE.
    let latte = products.iter().find(|p| p.sku == "LATTE").unwrap();
    assert_eq!(latte.name, "Caffè Latte");
    assert_eq!(latte.category.as_deref(), Some("Drinks"));
    assert_eq!(latte.price.minor_units, 450);
    assert_eq!(latte.barcode.as_deref(), Some("4901234567890"));
    // Also verify BROWNIE has a barcode.
    let brownie = products.iter().find(|p| p.sku == "BROWNIE").unwrap();
    assert_eq!(brownie.barcode.as_deref(), Some("4901234567906"));
    assert!(latte.in_stock);

    // Check BROWNIE (has no inventory row).
    let brownie = products.iter().find(|p| p.sku == "BROWNIE").unwrap();
    assert!(!brownie.in_stock);
}

// ── Barcode lookup integration tests ─────────────────────────────

#[test]
fn lookup_by_barcode_found() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-drinks', 'Drinks', '#06b6d4', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', 'cat-drinks', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES ('p1', 50);",
    )
    .unwrap();

    let result = run_lookup_by_barcode(&conn, "4901234567890").unwrap();
    let dto = result.expect("expected product for known barcode");
    assert_eq!(dto.sku, "LATTE");
    assert_eq!(dto.name, "Caffè Latte");
    assert_eq!(dto.category.as_deref(), Some("Drinks"));
    assert_eq!(dto.price.minor_units, 450);
    assert_eq!(dto.barcode.as_deref(), Some("4901234567890"));
    assert!(dto.in_stock);
    assert_eq!(dto.stock_qty, Some(50));
}

#[test]
fn lookup_by_barcode_not_found() {
    let conn = fresh_conn();
    let result = run_lookup_by_barcode(&conn, "0000000000000").unwrap();
    assert!(result.is_none(), "unknown barcode should return None");
}

#[test]
fn lookup_by_barcode_returns_product_without_barcode() {
    // A product with no barcode stored (NULL in DB) should NOT be
    // returned when looking up a barcode — confirm the DB query works.
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at) VALUES
            ('p1', 'TEA', 'Green Tea', 275, 'USD', NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();

    let result = run_lookup_by_barcode(&conn, "2750000000000").unwrap();
    assert!(result.is_none(), "no match for random barcode");
}

// ── SKU lookup integration tests ─────────────────────────────────

#[test]
fn lookup_product_by_sku_found() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-drinks', 'Drinks', '#06b6d4', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', 'cat-drinks', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES ('p1', 50);",
    )
    .unwrap();

    let result = run_lookup_product_by_sku(&conn, "LATTE").unwrap();
    let dto = result.expect("expected product for known SKU");
    assert_eq!(dto.sku, "LATTE");
    assert_eq!(dto.name, "Caffè Latte");
    assert_eq!(dto.category.as_deref(), Some("Drinks"));
    assert_eq!(dto.price.minor_units, 450);
    assert_eq!(dto.barcode.as_deref(), Some("4901234567890"));
    assert!(dto.in_stock);
    assert_eq!(dto.stock_qty, Some(50));
}

#[test]
fn lookup_product_by_sku_not_found() {
    let conn = fresh_conn();
    let result = run_lookup_product_by_sku(&conn, "NO-SUCH-SKU").unwrap();
    assert!(result.is_none(), "unknown SKU should return None");
}

#[test]
fn lookup_product_by_sku_without_stock() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at) VALUES
            ('p1', 'UNSTOCKED', 'Unstocked Item', 199, 'USD', NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();

    let result = run_lookup_product_by_sku(&conn, "UNSTOCKED").unwrap();
    let dto = result.expect("expected product for known SKU without stock");
    assert_eq!(dto.sku, "UNSTOCKED");
    assert_eq!(dto.name, "Unstocked Item");
    assert_eq!(dto.price.minor_units, 199);
    assert!(!dto.in_stock);
    assert_eq!(dto.stock_qty, None);
}

// -- DTO struct tests --

#[test]
fn product_dto_serialize() {
    let dto = ProductDto {
        id: "prod-1".into(),
        sku: "COFFEE".into(),
        name: "Caffe Latte".into(),
        category: Some("Drinks".into()),
        price: MoneyDto {
            minor_units: 450,
            currency: "USD".into(),
        },
        barcode: Some("4901234567890".into()),
        in_stock: true,
        stock_qty: Some(50),
        tax_rate_ids: vec!["t1".into()],
        created_at: "2025-01-01".into(),
        price_updated_at: "2025-01-01".into(),
        product_type: "retail".into(),
        cost_minor: 0,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
        popularity_score: 0.0,
        image_hash: None,
        images: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["sku"], "COFFEE");
    assert_eq!(json["price"]["minor_units"], 450);
}

#[test]
fn product_dto_debug() {
    let dto = ProductDto {
        id: "prod-2".into(),
        sku: "TEA".into(),
        name: "Green Tea".into(),
        category: None,
        price: MoneyDto {
            minor_units: 275,
            currency: "USD".into(),
        },
        barcode: None,
        in_stock: false,
        stock_qty: None,
        tax_rate_ids: vec![],
        created_at: "2025-01-01".into(),
        price_updated_at: "2025-01-01".into(),
        product_type: "retail".into(),
        cost_minor: 0,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
        popularity_score: 0.0,
        image_hash: None,
        images: None,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Green Tea"));
}

#[test]
fn money_dto_serialize() {
    let dto = MoneyDto {
        minor_units: 1550,
        currency: "IDR".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["minor_units"], 1550);
    assert_eq!(json["currency"], "IDR");
}

#[test]
fn money_dto_debug() {
    let dto = MoneyDto {
        minor_units: 100,
        currency: "EUR".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("EUR"));
}

#[test]
fn adjust_stock_args_deserialize() {
    let json = r##"{"sku":"COFFEE","delta":10,"reason":"restock"}"##;
    let args: AdjustStockArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "COFFEE");
    assert_eq!(args.delta, 10);
}

#[test]
fn adjust_stock_args_debug() {
    let args = AdjustStockArgs {
        sku: "S".into(),
        delta: -5,
        reason: "damaged".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("damaged"));
}

#[test]
fn create_product_args_deserialize() {
    let json = r##"{"user_id":"u1","sku":"LATTE","name":"Latte","price_minor":450,"currency":"USD","category_id":null,"barcode":null,"initial_stock":0,"tax_rate_ids":[]}"##;
    let args: CreateProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "LATTE");
    assert_eq!(args.price_minor, 450);
}

#[test]
fn create_product_scoped_args_deserialize() {
    let json = r##"{"sku":"LATTE","name":"Latte","price_minor":450,"currency":"USD","category_id":null,"barcode":null,"initial_stock":0,"tax_rate_ids":[]}"##;
    let args: CreateProductScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "LATTE");
    assert_eq!(args.price_minor, 450);

    // user_id is intentionally absent — verify it's not deserialized
    let json_with_user = r##"{"user_id":"u1","sku":"LATTE","name":"Latte","price_minor":450,"currency":"USD","category_id":null,"barcode":null,"initial_stock":0,"tax_rate_ids":[]}"##;
    let args2: CreateProductScopedArgs = serde_json::from_str(json_with_user).unwrap();
    assert_eq!(args2.sku, "LATTE"); // extra fields ignored by serde
}

#[test]
fn get_product_track_serial_batch_maps_known_and_unknown_skus() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-1', 'Gadgets', '#06b6d4', '');
         INSERT INTO products (id, sku, name, price_minor, currency, category_id, track_serial, barcode, created_at, updated_at) VALUES
            ('p1', 'TRACKED', 'Tracked Widget', 100, 'USD', 'cat-1', 1, '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p2', 'PLAIN', 'Plain Widget', 200, 'USD', 'cat-1', 0, NULL, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();

    let store = Store::new(&conn);
    let skus = vec![
        "TRACKED".to_string(),
        "PLAIN".to_string(),
        "MISSING".to_string(),
    ];
    let rows = run_get_product_track_serial_batch(&store, &skus).unwrap();

    assert_eq!(rows.len(), 3);
    assert!(rows[0].track_serial);
    assert!(!rows[1].track_serial);
    // Unknown SKUs resolve to false (matches the single-SKU behaviour).
    assert!(!rows[2].track_serial);
    // Response preserves request order.
    assert_eq!(rows[0].sku, "TRACKED");
    assert_eq!(rows[1].sku, "PLAIN");
    assert_eq!(rows[2].sku, "MISSING");
}

#[test]
fn get_product_track_serial_batch_empty_input() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let rows = run_get_product_track_serial_batch(&store, &[]).unwrap();
    assert!(rows.is_empty());
}

#[test]
fn create_product_args_debug() {
    let args = CreateProductArgs {
        user_id: "u".into(),
        sku: "S".into(),
        name: "N".into(),
        price_minor: 100,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        initial_stock: 0,
        tax_rate_ids: vec![],
        product_type: "retail".into(),
        cost_minor: 0,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('N'));
}

#[test]
fn create_product_result_serialize() {
    let result = CreateProductResult {
        sku: "NEW-SKU".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "NEW-SKU");
}

#[test]
fn create_product_result_debug() {
    let result = CreateProductResult { sku: "X".into() };
    let d = format!("{result:?}");
    assert!(d.contains('X'));
}

#[test]
fn update_product_args_deserialize() {
    let json = r##"{"user_id":"u1","sku":"LATTE","name":"Latte Updated","price_minor":500,"currency":"USD","category_id":null,"barcode":null,"tax_rate_ids":[]}"##;
    let args: UpdateProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Latte Updated");
    assert_eq!(args.price_minor, 500);
}

#[test]
fn update_product_scoped_args_deserialize() {
    let json = r##"{"sku":"LATTE","name":"Latte Updated","price_minor":500,"currency":"USD","category_id":null,"barcode":null,"tax_rate_ids":[]}"##;
    let args: UpdateProductScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Latte Updated");
    assert_eq!(args.price_minor, 500);
}

#[test]
fn update_product_result_serialize() {
    let result = UpdateProductResult {
        sku: "UPD-SKU".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "UPD-SKU");
}

#[test]
fn delete_product_args_deserialize() {
    let json = r##"{"user_id":"u1","sku":"OLD-SKU"}"##;
    let args: DeleteProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "OLD-SKU");
}

#[test]
fn delete_product_scoped_args_deserialize() {
    let json = r##"{"sku":"OLD-SKU"}"##;
    let args: DeleteProductScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "OLD-SKU");
}

#[test]
fn delete_product_args_debug() {
    let args = DeleteProductArgs {
        user_id: "u".into(),
        sku: "S".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('S'));
}

// ── Session resolution ───────────────────────────────────────────

#[test]
fn create_product_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn update_product_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn delete_product_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("bogus");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn list_products_scoped_rejects_invalid_token() {
    // Verify that an invalid/nonexistent session token returns InvalidSession.
    // list_products_scoped is an async command, so we can't call it directly.
    // Instead, test that resolve_session rejects unknown tokens.
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn list_products_scoped_accepts_valid_token() {
    // Verify that a valid session token resolves and returns products.
    let bridge = TestBridge::new();
    let session = SessionContext::new(
        "u1".into(),
        "r1".into(),
        "t1".into(),
        "default".into(),
        "default-restaurant-pos".into(),
        "restaurant-pos".into(),
        None,
        0,
    );
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert("tok-valid".into(), session);

    let resolved = bridge.ctx().resolve_session("tok-valid").unwrap();
    assert_eq!(resolved.store_id, "default");
    assert_eq!(resolved.type_key, "restaurant-pos");
}

// ── ADR #36 D7 cost gate ─────────────────────────────────────────

/// Seed the identity DB with the cost-gate roles/users and hand back a bridge
/// carrying the three sessions. The desktop built a Tauri mock app over
/// `AppState::for_test_with_conn`; `TestBridge` owns the same Arcs
/// headlessly, and its store manager stands in for the desktop tempdir.
fn seeded_cost_gate_bridge() -> TestBridge {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    // role-costless is a custom role that holds PRODUCTS_CREATE/
    // PRODUCTS_UPDATE but NOT PRODUCTS_EDIT_COST (ADR #36 D7 - manager+
    // only); role-staff is checkout-only and holds none of them.
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-costless', 'Costless', 'Custom', '[\"products:create\",\"products:update\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-staff',    'staff',    'hash', 'Staff',    'role-staff',    1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-costless', 'costless', 'hash', 'Costless', 'role-costless', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-manager',  'manager',  'hash', 'Manager',  'role-manager',  1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    for (token, user, role) in [
        ("staff-token", "user-staff", "role-staff"),
        ("costless-token", "user-costless", "role-costless"),
        ("manager-token", "user-manager", "role-manager"),
    ] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-1".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    bridge
}

fn create_args(sku: &str, cost_minor: i64) -> CreateProductScopedArgs {
    CreateProductScopedArgs {
        sku: sku.into(),
        name: sku.into(),
        price_minor: 100,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        initial_stock: 0,
        tax_rate_ids: vec![],
        product_type: "retail".into(),
        cost_minor,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
    }
}

fn update_args(sku: &str, cost_minor: Option<i64>) -> UpdateProductScopedArgs {
    UpdateProductScopedArgs {
        sku: sku.into(),
        name: sku.into(),
        price_minor: 100,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        tax_rate_ids: vec![],
        product_type: Some("retail".into()),
        cost_minor,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: None,
        default_supplier_id: None,
    }
}

#[tokio::test]
async fn create_product_scoped_denies_cost_without_edit_cost_permission() {
    let bridge = seeded_cost_gate_bridge();

    // A create-capable role (custom: products:create, no edit_cost)
    // creating a product WITHOUT cost passes the gate (the call then fails
    // on the store DB - the point is it is NOT a permission denial).
    let no_cost = create_scoped(
        &bridge.ctx(),
        "costless-token",
        &create_args("SKU-NO-COST", 0),
    )
    .await;
    assert!(!matches!(no_cost, Err(BridgeError::PermissionDenied(_))));

    // The same role setting a cost is rejected outright.
    let with_cost = create_scoped(
        &bridge.ctx(),
        "costless-token",
        &create_args("SKU-COST", 100),
    )
    .await;
    assert!(matches!(with_cost, Err(BridgeError::PermissionDenied(_))));

    // Staff is checkout-only and cannot create products at all.
    let staff = create_scoped(&bridge.ctx(), "staff-token", &create_args("SKU-STAFF", 0)).await;
    assert!(matches!(staff, Err(BridgeError::PermissionDenied(_))));

    // Manager passes the gate (then fails on the store DB, not on the
    // permission).
    let manager = create_scoped(&bridge.ctx(), "manager-token", &create_args("SKU-MGR", 100)).await;
    assert!(!matches!(manager, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn update_product_scoped_denies_cost_change_without_edit_cost_permission() {
    let bridge = seeded_cost_gate_bridge();

    // A create-capable role (custom: products:update, no edit_cost) PATCH
    // without touching cost passes the gate.
    let no_cost = update_scoped(&bridge.ctx(), "costless-token", &update_args("SKU-1", None)).await;
    assert!(!matches!(no_cost, Err(BridgeError::PermissionDenied(_))));

    // The same role PATCH that changes cost is rejected.
    let with_cost = update_scoped(
        &bridge.ctx(),
        "costless-token",
        &update_args("SKU-1", Some(100)),
    )
    .await;
    assert!(matches!(with_cost, Err(BridgeError::PermissionDenied(_))));

    // Staff is checkout-only and cannot update products at all.
    let staff = update_scoped(&bridge.ctx(), "staff-token", &update_args("SKU-1", None)).await;
    assert!(matches!(staff, Err(BridgeError::PermissionDenied(_))));

    // Manager PATCH with cost passes the gate.
    let manager = update_scoped(
        &bridge.ctx(),
        "manager-token",
        &update_args("SKU-1", Some(100)),
    )
    .await;
    assert!(!matches!(manager, Err(BridgeError::PermissionDenied(_))));
}

#[test]
fn edit_cost_permission_membership_is_manager_only() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    // Owner (wildcard) and Manager presets hold it; Staff does not. Desktop
    // asserted this through commands::authz::require_permission_for_user, a
    // three-line wrapper over Store::require_permission that never moved to the
    // bridge, so the test pins the same membership on the wrapped call.
    assert!(
        store
            .require_permission("user-owner", permissions::PRODUCTS_EDIT_COST)
            .is_ok()
    );
    assert!(
        store
            .require_permission("user-manager", permissions::PRODUCTS_EDIT_COST)
            .is_ok()
    );
    assert!(matches!(
        store.require_permission("user-staff", permissions::PRODUCTS_EDIT_COST),
        Err(kasirmu_core::CoreError::PermissionDenied(_))
    ));
}

#[test]
fn create_and_update_args_deserialize_camel_and_snake_case() {
    let json_camel = serde_json::json!({
        "sku": "PROD-1",
        "name": "Mouse",
        "priceMinor": 150000,
        "currency": "IDR",
        "categoryId": "cat-1",
        "barcode": "899123456",
        "initialStock": 10,
        "taxRateIds": ["tax-1"],
        "productType": "retail",
        "costMinor": 100000,
        "brand": "Logitech",
        "rackLocation": "RACK-A",
        "notes": "Fast seller",
        "unit": "pcs",
        "isActive": true,
        "defaultSupplierId": "sup-1"
    });

    let json_snake = serde_json::json!({
        "sku": "PROD-1",
        "name": "Mouse",
        "price_minor": 150000,
        "currency": "IDR",
        "category_id": "cat-1",
        "barcode": "899123456",
        "initial_stock": 10,
        "tax_rate_ids": ["tax-1"],
        "product_type": "retail",
        "cost_minor": 100000,
        "brand": "Logitech",
        "rack_location": "RACK-A",
        "notes": "Fast seller",
        "unit": "pcs",
        "is_active": true,
        "default_supplier_id": "sup-1"
    });

    let parsed_camel: CreateProductScopedArgs = serde_json::from_value(json_camel.clone()).unwrap();
    let parsed_snake: CreateProductScopedArgs = serde_json::from_value(json_snake.clone()).unwrap();
    assert_eq!(parsed_camel.price_minor, 150000);
    assert_eq!(parsed_snake.price_minor, 150000);
    assert_eq!(parsed_camel.initial_stock, 10);
    assert_eq!(parsed_snake.initial_stock, 10);
    assert_eq!(parsed_camel.cost_minor, 100000);
    assert_eq!(parsed_snake.cost_minor, 100000);
    assert_eq!(parsed_camel.rack_location.as_deref(), Some("RACK-A"));
    assert_eq!(parsed_snake.rack_location.as_deref(), Some("RACK-A"));

    let update_camel: UpdateProductScopedArgs = serde_json::from_value(json_camel).unwrap();
    let update_snake: UpdateProductScopedArgs = serde_json::from_value(json_snake).unwrap();
    assert_eq!(update_camel.price_minor, 150000);
    assert_eq!(update_snake.price_minor, 150000);
    assert_eq!(update_camel.cost_minor, Some(100000));
    assert_eq!(update_snake.cost_minor, Some(100000));
    assert_eq!(update_camel.rack_location, Some(Some("RACK-A".into())));
    assert_eq!(update_snake.rack_location, Some(Some("RACK-A".into())));
}

#[test]
fn product_dto_into_catalog_item_domain_views() {
    let make_dto = |ptype: &str| ProductDto {
        id: "p1".into(),
        sku: "SKU-1".into(),
        name: "Test".into(),
        category: None,
        price: MoneyDto {
            minor_units: 100,
            currency: "USD".into(),
        },
        barcode: None,
        in_stock: true,
        stock_qty: Some(10),
        tax_rate_ids: vec![],
        created_at: "2026-01-01".into(),
        price_updated_at: "2026-01-01".into(),
        product_type: ptype.into(),
        cost_minor: 0,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: true,
        default_supplier_id: None,
        popularity_score: 0.0,
        image_hash: None,
        images: None,
    };

    match make_dto("retail").into_catalog_item() {
        CatalogItemDto::Retail(r) => assert_eq!(r.product.sku, "SKU-1"),
        _ => panic!("expected retail"),
    }

    match make_dto("restaurant").into_catalog_item() {
        CatalogItemDto::Restaurant(r) => assert_eq!(r.product.sku, "SKU-1"),
        _ => panic!("expected restaurant"),
    }

    match make_dto("service").into_catalog_item() {
        CatalogItemDto::Service(s) => assert_eq!(s.product.sku, "SKU-1"),
        _ => panic!("expected service"),
    }
}

#[test]
fn recipe_dto_serialization_roundtrip() {
    let item = RecipeItemDto {
        id: "r1".into(),
        parent_product_id: "parent-1".into(),
        ingredient_product_id: "ing-1".into(),
        ingredient_sku: "ING-1".into(),
        ingredient_name: "Sugar".into(),
        quantity_required: 10,
        unit: "g".into(),
        cost_minor: 50,
    };
    let json = serde_json::to_string(&item).unwrap();
    let deser: RecipeItemDto = serde_json::from_str(&json).unwrap();
    assert_eq!(deser, item);

    let input = RecipeIngredientInputDto {
        ingredient_product_id: "ing-1".into(),
        quantity_required: 10,
        unit: "g".into(),
    };
    let json_input = serde_json::to_string(&input).unwrap();
    let deser_input: RecipeIngredientInputDto = serde_json::from_str(&json_input).unwrap();
    assert_eq!(deser_input, input);

    let set_args = SetRecipeScopedArgs {
        parent_product_id: "parent-1".into(),
        ingredients: vec![input],
    };
    let json_args = serde_json::to_string(&set_args).unwrap();
    let deser_args: SetRecipeScopedArgs = serde_json::from_str(&json_args).unwrap();
    assert_eq!(deser_args, set_args);
}

#[tokio::test]
async fn recipe_scoped_commands_reject_invalid_token() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();

    let get_res = get_recipe_scoped(&ctx, "invalid-token", "prod-1").await;
    assert!(matches!(get_res, Err(BridgeError::InvalidSession)));

    let set_args = SetRecipeScopedArgs {
        parent_product_id: "prod-1".into(),
        ingredients: vec![],
    };
    let set_res = set_recipe_scoped(&ctx, "invalid-token", &set_args).await;
    assert!(matches!(set_res, Err(BridgeError::InvalidSession)));

    let del_res = delete_recipe_scoped(&ctx, "invalid-token", "prod-1").await;
    assert!(matches!(del_res, Err(BridgeError::InvalidSession)));
}

#[test]
fn list_products_fails_when_the_tax_rate_read_fails() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p1', 'TEA', 'Green Tea', 275, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();

    // A failed tax-assignment batch read must not degrade into an empty
    // `tax_rate_ids`: the checkout would price the item untaxed.
    let err = run_list_products(&conn).expect_err("failed tax read must propagate");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

#[test]
fn lookup_by_barcode_fails_when_the_tax_rate_read_fails() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, created_at, updated_at) VALUES
            ('p1', 'LATTE', 'Caffè Latte', 450, 'USD', '4901234567890', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         DROP TABLE product_taxes;",
    )
    .unwrap();

    let err = run_lookup_by_barcode(&conn, "4901234567890")
        .expect_err("failed tax read must propagate on lookup");
    let text = format!("{err:?}");
    assert!(text.contains("product_taxes"), "unexpected error: {text}");
}

#[test]
fn serial_track_batch_fails_when_the_products_read_fails() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    conn.execute_batch("DROP TABLE products;").unwrap();

    let err = run_get_product_track_serial_batch(&store, &["TRACKED".to_string()])
        .expect_err("failed serial-flag read must propagate");
    let text = format!("{err:?}");
    assert!(text.contains("products"), "unexpected error: {text}");
}

/// The scoped "Adjust stock" command must actually land.
///
/// The command minted a fresh `InventoryTransactionId` and handed it to the
/// canonical writer, which stores it on `stock_movements.inventory_transaction_id`
/// — a column with `REFERENCES inventory_transactions(id)` (`20260813_init.sql`,
/// the `stock_movements` tail) — while NOBODY ever inserted that transaction row.
/// Every connection opens with `PRAGMA foreign_keys=ON` (`migrations::fresh_db`
/// mirrors production), so the first adjustment died with
/// `FOREIGN KEY constraint failed`: the UI button was dead on every store, and
/// the sibling writers (transfers, counts) were fine because they pass `None`.
#[tokio::test]
async fn adjusting_stock_through_the_scoped_command_lands() {
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::INVENTORY_ADJUST)
        .await;

    // The command opens the SESSION's store (`store-pin`), so the product and its
    // starting stock belong in that store DB, not in the global one.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at)
                VALUES ('p-adj', 'SKU-ADJ', 'Adjustable', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty) VALUES ('p-adj', 10);
             INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
                VALUES ('p-adj', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }

    let ctx = bridge.ctx();
    let new_qty = crate::products::stock::adjust_stock_scoped(
        &ctx,
        &token,
        &crate::products::stock::AdjustStockArgs {
            sku: "SKU-ADJ".into(),
            delta: 5,
            reason: "count".into(),
        },
    )
    .await
    .expect("the adjust command must land");

    assert_eq!(new_qty, 15, "10 + 5");
}

// ── Slice 6: DTO validation sweep (blank / negative / overflow) ─────

#[tokio::test]
async fn slice6_create_product_scoped_refuses_blank_negative_and_bad_currency() {
    let bridge = seeded_cost_gate_bridge();
    // Control: the valid shape lands, so the refusals below are the
    // field validations firing, not a broken fixture.
    create_scoped(&bridge.ctx(), "manager-token", &create_args("SKU-S6-OK", 0))
        .await
        .expect("valid product must land");

    let mut cases: Vec<(&str, CreateProductScopedArgs)> = Vec::new();
    cases.push(("blank sku", create_args("", 0)));
    cases.push(("whitespace sku", create_args("   ", 0)));
    let mut a = create_args("SKU-S6-BLANKNAME", 0);
    a.name = " \t".into();
    cases.push(("blank name", a));
    let mut a = create_args("SKU-S6-NEGPRICE", 0);
    a.price_minor = -1;
    cases.push(("negative price", a));
    let mut a = create_args("SKU-S6-NEGSTOCK", 0);
    a.initial_stock = -5;
    cases.push(("negative initial stock", a));
    // Negative cost reaches validation only past the edit-cost gate,
    // hence the manager token for the whole table.
    cases.push(("negative cost", create_args("SKU-S6-NEGCOST", -1)));
    for (label, code) in [
        ("blank currency", ""),
        ("short currency", "ID"),
        ("digit currency", "I1R"),
    ] {
        let mut a = create_args(&format!("SKU-S6-{label}"), 0);
        a.currency = code.into();
        cases.push((label, a));
    }

    for (label, args) in &cases {
        let err = create_scoped(&bridge.ctx(), "manager-token", args)
            .await
            .expect_err("invalid product DTO must be refused");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
}

#[tokio::test]
async fn slice6_update_product_scoped_refuses_blank_and_negative() {
    let bridge = seeded_cost_gate_bridge();
    create_scoped(
        &bridge.ctx(),
        "manager-token",
        &create_args("SKU-S6-UPD", 0),
    )
    .await
    .expect("seed product must land");

    let mut cases: Vec<(&str, UpdateProductScopedArgs)> = Vec::new();
    let mut a = update_args("SKU-S6-UPD", None);
    a.name = String::default();
    cases.push(("blank name", a));
    let mut a = update_args("SKU-S6-UPD", None);
    a.price_minor = -100;
    cases.push(("negative price", a));
    cases.push(("negative cost", update_args("SKU-S6-UPD", Some(-1))));
    let mut a = update_args("SKU-S6-UPD", None);
    a.currency = "ID".into();
    cases.push(("bad currency", a));

    for (label, args) in &cases {
        let err = update_scoped(&bridge.ctx(), "manager-token", args)
            .await
            .expect_err("invalid update DTO must be refused");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
}

#[test]
fn slice6_product_args_deserialize_refuses_overflow_and_wrong_types() {
    // Money/stock fields are i64 on the wire: overflow, floats and
    // strings must fail deserialization, never truncate or wrap.
    for json in [
        r#"{"sku":"S","name":"N","priceMinor":9223372036854775808,"currency":"IDR","categoryId":null,"barcode":null,"initialStock":0,"taxRateIds":[]}"#,
        r#"{"sku":"S","name":"N","priceMinor":1.5,"currency":"IDR","categoryId":null,"barcode":null,"initialStock":0,"taxRateIds":[]}"#,
        r#"{"sku":"S","name":"N","priceMinor":"100","currency":"IDR","categoryId":null,"barcode":null,"initialStock":0,"taxRateIds":[]}"#,
        r#"{"sku":"S","name":"N","priceMinor":100,"currency":"IDR","categoryId":null,"barcode":null,"initialStock":-9223372036854775809,"taxRateIds":[]}"#,
        r#"{"sku":42,"name":"N","priceMinor":100,"currency":"IDR","categoryId":null,"barcode":null,"initialStock":0,"taxRateIds":[]}"#,
    ] {
        let parsed: Result<CreateProductScopedArgs, _> = serde_json::from_str(json);
        assert!(parsed.is_err(), "{json} must not deserialize");
    }
}

// ── Slice 11: recipe / warehouse / serial / search scoped doors ─────

/// Seed the session store (`store-pin`, where `token_granting`
/// sessions resolve) with a composite product, its ingredients, a
/// serial-tracked retail product, and a service product.
fn slice11_seed_store_products(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, barcode, product_type, track_serial, cost_minor, created_at, updated_at, price_updated_at) VALUES
            ('p-burger', 'BURGER', 'Cheeseburger', 500, 'USD', '8990001', 'retail', 0, 250, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-bun', 'BUN', 'Burger Bun', 100, 'USD', NULL, 'retail', 0, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-patty', 'PATTY', 'Beef Patty', 200, 'USD', NULL, 'retail', 0, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-tracked', 'TRACKED', 'Tracked Phone', 900, 'USD', NULL, 'retail', 1, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-service', 'WASH', 'Car Wash', 300, 'USD', NULL, 'service', 0, 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
            ('p-burger', '01926b3a-0000-7000-8000-000000000001', 7, '2025-01-01T00:00:00.000Z'),
            ('p-burger', '01926b3a-0000-7000-8000-000000000002', 3, '2025-01-01T00:00:00.000Z'),
            ('p-service', '01926b3a-0000-7000-8000-000000000001', 99, '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
}

fn slice11_recipe_args(ingredients: Vec<(&str, i64, &str)>) -> SetRecipeScopedArgs {
    SetRecipeScopedArgs {
        parent_product_id: "p-burger".into(),
        ingredients: ingredients
            .into_iter()
            .map(|(id, qty, unit)| RecipeIngredientInputDto {
                ingredient_product_id: id.into(),
                quantity_required: qty,
                unit: unit.into(),
            })
            .collect(),
    }
}

#[tokio::test]
async fn slice11_recipe_crud_through_scoped_doors() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    assert_eq!(
        get_recipe_scoped(&ctx, &read, "p-burger").await.unwrap(),
        []
    );
    assert!(
        get_recipe_scoped(&ctx, &read, "p-ghost")
            .await
            .unwrap()
            .is_empty(),
        "unknown parent reads as no recipe"
    );

    let set = set_recipe_scoped(
        &ctx,
        &update,
        &slice11_recipe_args(vec![("p-bun", 1, "pcs"), ("p-patty", 2, "pcs")]),
    )
    .await
    .unwrap();
    assert_eq!(set.len(), 2);
    assert_eq!(set[0].ingredient_sku, "BUN");
    assert_eq!(set[0].ingredient_name, "Burger Bun");
    assert_eq!(set[1].ingredient_sku, "PATTY");
    assert_eq!(set[1].quantity_required, 2);
    assert_eq!(set[1].unit, "pcs");
    assert_eq!(set[1].parent_product_id, "p-burger");

    let fetched = get_recipe_scoped(&ctx, &read, "p-burger").await.unwrap();
    assert_eq!(fetched, set, "read door returns what the write door stored");

    // Replace is atomic: the old pair is gone, not merged.
    let replaced = set_recipe_scoped(
        &ctx,
        &update,
        &slice11_recipe_args(vec![("p-patty", 1, "slice")]),
    )
    .await
    .unwrap();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].unit, "slice");

    assert_eq!(
        delete_recipe_scoped(&ctx, &update, "p-burger")
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        get_recipe_scoped(&ctx, &read, "p-burger").await.unwrap(),
        []
    );
    assert_eq!(
        delete_recipe_scoped(&ctx, &update, "p-burger")
            .await
            .unwrap(),
        0,
        "deleting an absent recipe removes nothing"
    );
}

#[tokio::test]
async fn slice11_recipe_doors_refuse_wrong_permission_and_invalid_ingredients() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    // Exact gates: read cannot write, update cannot read. A gate
    // swap between the two doors turns both halves red.
    assert!(matches!(
        set_recipe_scoped(&ctx, &read, &slice11_recipe_args(vec![("p-bun", 1, "pcs")])).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_recipe_scoped(&ctx, &read, "p-burger").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_recipe_scoped(&ctx, &update, "p-burger").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Seed one valid ingredient, then every invalid replacement must
    // refuse and leave it standing.
    set_recipe_scoped(
        &ctx,
        &update,
        &slice11_recipe_args(vec![("p-bun", 1, "pcs")]),
    )
    .await
    .unwrap();
    let mut ghost_parent = slice11_recipe_args(vec![("p-bun", 1, "pcs")]);
    ghost_parent.parent_product_id = "p-ghost".into();
    for (label, args) in [
        (
            "self reference",
            slice11_recipe_args(vec![("p-burger", 1, "pcs")]),
        ),
        (
            "duplicate ingredient",
            slice11_recipe_args(vec![("p-bun", 1, "pcs"), ("p-bun", 2, "pcs")]),
        ),
        (
            "zero quantity",
            slice11_recipe_args(vec![("p-bun", 0, "pcs")]),
        ),
        (
            "negative quantity",
            slice11_recipe_args(vec![("p-bun", -1, "pcs")]),
        ),
        (
            "ghost ingredient",
            slice11_recipe_args(vec![("p-phantom", 1, "pcs")]),
        ),
        ("ghost parent", ghost_parent),
    ] {
        let err = set_recipe_scoped(&ctx, &update, &args)
            .await
            .expect_err("invalid recipe must refuse");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{label} must refuse on validation, got {err:?}"
        );
    }
    let after = get_recipe_scoped(&ctx, &read, "p-burger").await.unwrap();
    assert_eq!(after.len(), 1, "refused replacements write nothing");
    assert_eq!(after[0].ingredient_sku, "BUN");
}

#[tokio::test]
async fn slice11_warehouse_products_at_location_gate_and_stock() {
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();
    let loc_a = "01926b3a-0000-7000-8000-000000000001";
    let loc_b = "01926b3a-0000-7000-8000-000000000002";

    let at_a = list_warehouse_products_at_location(&ctx, &adjust, loc_a)
        .await
        .unwrap();
    let skus: Vec<&str> = at_a.iter().map(|p| p.sku.as_str()).collect();
    assert!(
        !skus.contains(&"WASH"),
        "service products carry no warehouse stock: {skus:?}"
    );
    let burger = at_a.iter().find(|p| p.sku == "BURGER").unwrap();
    assert_eq!(burger.stock_qty, Some(7), "stock is per-location");
    assert!(burger.in_stock);
    let bun = at_a.iter().find(|p| p.sku == "BUN").unwrap();
    assert_eq!(
        bun.stock_qty,
        Some(0),
        "no stock row at the location reads 0"
    );
    assert!(!bun.in_stock);

    let at_b = list_warehouse_products_at_location(&ctx, &adjust, loc_b)
        .await
        .unwrap();
    assert_eq!(
        at_b.iter().find(|p| p.sku == "BURGER").unwrap().stock_qty,
        Some(3)
    );
    let nowhere = list_warehouse_products_at_location(&ctx, &adjust, "loc-ghost")
        .await
        .unwrap();
    assert!(
        nowhere.iter().all(|p| p.stock_qty == Some(0)),
        "an unknown location holds no stock"
    );

    // The warehouse door rides inventory:adjust, not products:read.
    assert!(matches!(
        list_warehouse_products_at_location(&ctx, &read, loc_a).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_warehouse_products_at_location(&ctx, "bogus-token", loc_a).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice11_serial_single_and_batch_scoped_doors() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    assert!(
        get_product_track_serial(&ctx, &read, "TRACKED")
            .await
            .unwrap()
    );
    assert!(
        !get_product_track_serial(&ctx, &read, "BURGER")
            .await
            .unwrap()
    );
    assert!(
        !get_product_track_serial(&ctx, &read, "GHOST")
            .await
            .unwrap(),
        "unknown SKU tracks nothing"
    );

    // Batch preserves request order, duplicates included, and marks
    // unknown SKUs false rather than dropping them.
    let skus: Vec<String> = ["TRACKED", "GHOST", "BURGER", "TRACKED"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let rows = get_product_track_serial_batch(&ctx, &read, &skus)
        .await
        .unwrap();
    let shape: Vec<(&str, bool)> = rows
        .iter()
        .map(|r| (r.sku.as_str(), r.track_serial))
        .collect();
    assert_eq!(
        shape,
        vec![
            ("TRACKED", true),
            ("GHOST", false),
            ("BURGER", false),
            ("TRACKED", true)
        ]
    );
    assert!(
        get_product_track_serial_batch(&ctx, &read, &[])
            .await
            .unwrap()
            .is_empty()
    );

    assert!(matches!(
        get_product_track_serial(&ctx, &update, "TRACKED").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_product_track_serial_batch(&ctx, &update, &skus).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_product_track_serial(&ctx, "bogus-token", "TRACKED").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_product_track_serial_batch(&ctx, "bogus-token", &skus).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice11_record_product_search_door() {
    let bridge = TestBridge::new();
    // Gate-debt slice (2026-12-28): this door WRITES the popularity
    // ledger, so a session alone no longer suffices — it gates on
    // PRODUCTS_READ like the list/lookup doors whose search results
    // it records. Staff/Manager/Admin/Owner all hold that key, and
    // the only caller is the retail POS after an add-to-cart, so no
    // legitimate flow loses the signal. An update-only token (a
    // write grant without the read grant) is the refusal control.
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    assert!(matches!(
        record_product_search(&ctx, "bogus-token", "BURGER").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        record_product_search(&ctx, &update, "BURGER").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    record_product_search(&ctx, &read, "BURGER").await.unwrap();
    // Fire-and-forget: an unknown SKU still answers Ok (the ledger
    // row lands; there is simply no product score to move).
    record_product_search(&ctx, &read, "GHOST-SKU")
        .await
        .unwrap();

    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    let count = |sku: &str| -> i64 {
        db.query_row(
            "SELECT COUNT(*) FROM product_activity WHERE sku = ?1 AND event_type = 'search'",
            [sku],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(count("BURGER"), 1);
    assert_eq!(count("GHOST-SKU"), 1);
}

#[tokio::test]
async fn slice11_lookup_doors_refuse_blank_and_resolve_scoped() {
    // Identity DB seeded from the real presets so the Staff leg below
    // resolves through the shipped Staff grant list, not a pin role.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "staff-token".into(),
        SessionContext::new(
            "user-staff".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "store-pin".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    // Lookup doors gate on PRODUCTS_READ like the list door and the
    // tablet twins: the DTO carries cost, supplier and notes, so a
    // session without the read grant must be refused, and an
    // unrelated grant is the control that pins that.
    let unrelated = bridge.token_granting(permissions::SYNC_MANAGE).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    for blank in ["", "   ", "\t"] {
        let err = lookup_by_barcode(&ctx, &unrelated, blank)
            .await
            .expect_err("blank barcode must refuse");
        assert!(matches!(err, BridgeError::Invalid(_)), "{blank:?}: {err:?}");
        let err = lookup_product_by_sku(&ctx, &unrelated, blank)
            .await
            .expect_err("blank sku must refuse");
        assert!(matches!(err, BridgeError::Invalid(_)), "{blank:?}: {err:?}");
    }
    // Validation precedes session resolution on these doors.
    assert!(matches!(
        lookup_by_barcode(&ctx, "bogus-token", "").await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        lookup_by_barcode(&ctx, "bogus-token", "8990001").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        lookup_product_by_sku(&ctx, "bogus-token", "BURGER").await,
        Err(BridgeError::InvalidSession)
    ));

    assert!(matches!(
        lookup_by_barcode(&ctx, &unrelated, "8990001").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        lookup_product_by_sku(&ctx, &unrelated, "BUN").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    let by_barcode = lookup_by_barcode(&ctx, &read, "8990001")
        .await
        .unwrap()
        .expect("seeded barcode resolves");
    assert_eq!(by_barcode.sku, "BURGER");
    assert!(
        lookup_by_barcode(&ctx, &read, "0000000")
            .await
            .unwrap()
            .is_none()
    );
    let by_sku = lookup_product_by_sku(&ctx, &read, "BUN")
        .await
        .unwrap()
        .expect("seeded sku resolves");
    assert_eq!(by_sku.name, "Burger Bun");
    assert!(
        lookup_product_by_sku(&ctx, &read, "GHOST")
            .await
            .unwrap()
            .is_none()
    );

    // Owner ruling (2026-12-28): the Staff preset grants PRODUCTS_READ,
    // so a cashier session resolves both lookup doors — cost fields
    // included, per the ruling — while the unrelated-grant control
    // above stays refused.
    let staff_by_barcode = lookup_by_barcode(&ctx, "staff-token", "8990001")
        .await
        .unwrap()
        .expect("Staff session resolves seeded barcode");
    assert_eq!(staff_by_barcode.sku, "BURGER");
    assert_eq!(staff_by_barcode.cost_minor, 250);
    let staff_by_sku = lookup_product_by_sku(&ctx, "staff-token", "BUN")
        .await
        .unwrap()
        .expect("Staff session resolves seeded sku");
    assert_eq!(staff_by_sku.name, "Burger Bun");
}

#[tokio::test]
async fn slice11_list_and_delete_scoped_exact_gates_and_crud() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    let listed = list_scoped(&ctx, &read).await.unwrap();
    assert_eq!(listed.len(), 5);
    assert!(listed.iter().any(|p| p.sku == "BURGER"));
    assert!(matches!(
        list_scoped(&ctx, &update).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_scoped(&ctx, "bogus-token").await,
        Err(BridgeError::InvalidSession)
    ));

    // Delete rides its own gate: read and update both refuse, and
    // the product survives their attempts.
    for token in [&read, &update] {
        assert!(matches!(
            delete_scoped(&ctx, token, &DeleteProductScopedArgs { sku: "BUN".into() },).await,
            Err(BridgeError::PermissionDenied(_))
        ));
    }
    assert!(
        list_scoped(&ctx, &read)
            .await
            .unwrap()
            .iter()
            .any(|p| p.sku == "BUN")
    );

    delete_scoped(
        &ctx,
        &delete,
        &DeleteProductScopedArgs { sku: "BUN".into() },
    )
    .await
    .unwrap();
    assert!(
        !list_scoped(&ctx, &read)
            .await
            .unwrap()
            .iter()
            .any(|p| p.sku == "BUN"),
        "deleted product leaves the catalog"
    );
    let err = delete_scoped(
        &ctx,
        &delete,
        &DeleteProductScopedArgs { sku: "BUN".into() },
    )
    .await
    .expect_err("deleting an absent product must refuse");
    assert!(
        !matches!(
            err,
            BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
        ),
        "second delete refuses on absence, got {err:?}"
    );
    assert!(matches!(
        delete_scoped(
            &ctx,
            "bogus-token",
            &DeleteProductScopedArgs {
                sku: "BURGER".into()
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
}

// ── Slice 22c: product doors (tax assignment atomicity, attributes) ──

/// Seed one active and one archived tax rate in the session store
/// (`store-1`, where `seeded_cost_gate_bridge` sessions resolve).
fn slice22c_seed_tax_rates(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-1").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active)
             VALUES ('rate-s22c-active', 'VAT 11%', 1100, 0, 0, 1),
                    ('rate-s22c-archived', 'Old VAT', 1000, 0, 0, 0);",
    )
    .unwrap();
}

#[tokio::test]
async fn slice22c_create_with_unresolvable_tax_rate_leaves_no_product() {
    let bridge = seeded_cost_gate_bridge();
    slice22c_seed_tax_rates(&bridge);
    let ctx = bridge.ctx();

    // An unknown or archived rate id refuses the WHOLE create: the
    // product must not be left behind half-created, or the corrected
    // retry dies on the duplicate SKU the failed attempt planted.
    for rate in ["rate-s22c-ghost", "rate-s22c-archived"] {
        let mut args = create_args("SKU-S22C-TAX", 0);
        args.tax_rate_ids = vec![rate.into()];
        let err = create_scoped(&ctx, "manager-token", &args)
            .await
            .expect_err("unresolvable tax rate must refuse the create");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "{rate} must refuse on the rate, got {err:?}"
        );
        assert!(
            lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-TAX")
                .await
                .unwrap()
                .is_none(),
            "{rate}: a refused create leaves no product behind"
        );
    }

    // The corrected retry with the active rate lands under the same
    // SKU and carries the assignment.
    let mut args = create_args("SKU-S22C-TAX", 0);
    args.tax_rate_ids = vec!["rate-s22c-active".into()];
    create_scoped(&ctx, "manager-token", &args).await.unwrap();
    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-TAX")
        .await
        .unwrap()
        .expect("corrected create lands");
    assert_eq!(dto.tax_rate_ids, vec!["rate-s22c-active".to_string()]);
}

#[tokio::test]
async fn slice22c_update_with_unresolvable_tax_rate_leaves_product_unchanged() {
    let bridge = seeded_cost_gate_bridge();
    slice22c_seed_tax_rates(&bridge);
    let ctx = bridge.ctx();

    let mut create = create_args("SKU-S22C-UPD", 0);
    create.tax_rate_ids = vec!["rate-s22c-active".into()];
    create_scoped(&ctx, "manager-token", &create).await.unwrap();

    // A rename/reprice bundled with a bad rate id refuses as a whole:
    // the operator must not be told the update failed while the
    // catalog silently took the new name and price.
    let mut bad = update_args("SKU-S22C-UPD", None);
    bad.name = "Renamed".into();
    bad.price_minor = 999;
    bad.tax_rate_ids = vec!["rate-s22c-ghost".into()];
    update_scoped(&ctx, "manager-token", &bad)
        .await
        .expect_err("unresolvable tax rate must refuse the update");
    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-UPD")
        .await
        .unwrap()
        .expect("product survives the refused update");
    assert_eq!(dto.name, "SKU-S22C-UPD", "refused update must not rename");
    assert_eq!(
        dto.price.minor_units, 100,
        "refused update must not reprice"
    );
    assert_eq!(
        dto.tax_rate_ids,
        vec!["rate-s22c-active".to_string()],
        "refused update must not touch the assignments"
    );

    // The same update with the assignment cleared lands in full.
    let mut good = update_args("SKU-S22C-UPD", None);
    good.name = "Renamed".into();
    good.price_minor = 999;
    update_scoped(&ctx, "manager-token", &good).await.unwrap();
    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-UPD")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "Renamed");
    assert_eq!(dto.price.minor_units, 999);
    assert!(dto.tax_rate_ids.is_empty(), "empty list clears assignments");
}

#[tokio::test]
async fn slice22c_record_product_search_swallows_tracking_failure() {
    let bridge = TestBridge::new();
    let update = bridge.token_granting(permissions::PRODUCTS_READ).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    // Control: the signal records while the ledger exists.
    record_product_search(&ctx, &update, "BURGER")
        .await
        .unwrap();

    // ADR #37 D3: with the ledger gone the tracking write fails, and
    // the door still answers Ok — a popularity signal must never fail
    // the add-to-cart it rides on.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE product_activity").unwrap();
    }
    record_product_search(&ctx, &update, "BURGER")
        .await
        .expect("tracking failure is logged, never propagated");
}

#[tokio::test]
async fn slice22c_create_and_patch_product_attributes_round_trip() {
    let bridge = seeded_cost_gate_bridge();
    let ctx = bridge.ctx();

    let mut create = create_args("SKU-S22C-ATTR", 0);
    create.brand = Some("Acme".into());
    create.rack_location = Some("A3".into());
    create.notes = Some("fragile".into());
    create.unit = Some("pcs".into());
    create.is_active = false;
    create.barcode = Some("8990002".into());
    create_scoped(&ctx, "manager-token", &create).await.unwrap();

    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-ATTR")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.brand.as_deref(), Some("Acme"));
    assert_eq!(dto.rack_location.as_deref(), Some("A3"));
    assert_eq!(dto.notes.as_deref(), Some("fragile"));
    assert_eq!(dto.unit.as_deref(), Some("pcs"));
    assert!(!dto.is_active, "created inactive stays inactive");
    assert_eq!(dto.barcode.as_deref(), Some("8990002"));

    // PATCH semantics: an explicit null clears brand, an absent notes
    // field keeps the stored note, is_active flips back on.
    let mut patch = update_args("SKU-S22C-ATTR", None);
    patch.barcode = Some("8990002".into());
    patch.brand = Some(None);
    patch.is_active = Some(true);
    update_scoped(&ctx, "manager-token", &patch).await.unwrap();
    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-ATTR")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.brand, None, "explicit null clears the brand");
    assert_eq!(
        dto.notes.as_deref(),
        Some("fragile"),
        "absent notes field keeps the stored note"
    );
    assert_eq!(dto.rack_location.as_deref(), Some("A3"));
    assert!(dto.is_active);
}

#[tokio::test]
async fn slice22c_create_without_subscription_row_refuses_internal() {
    // A global DB with roles/users but NO tenant_subscription row:
    // the quota gate cannot price the tier, so the create refuses as
    // Internal before any product write — never a silent free pass.
    let conn = fresh_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         DELETE FROM tenant_subscription;",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "manager-token".into(),
        SessionContext::new(
            "user-manager".into(),
            "role-manager".into(),
            "terminal-1".into(),
            "store-1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = bridge.ctx();

    let err = create_scoped(&ctx, "manager-token", &create_args("SKU-S22C-NOSUB", 0))
        .await
        .expect_err("missing subscription must refuse the create");
    assert!(
        matches!(err, BridgeError::Internal(ref m) if m.contains("subscription")),
        "missing subscription refuses as Internal naming it, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S22C-NOSUB")
            .await
            .unwrap()
            .is_none(),
        "no product is written past the quota gate"
    );
}

// ── Slice 25a: product doors — store faults + refused-update truth ──
//
// Every scoped product door carries its own store-lock / store-open
// error mapping. A poisoned lock (a previous holder panicked
// mid-write) or an unopenable store file (damaged data directory)
// must surface as Internal naming the fault — never as an empty
// catalog, a phantom create, or a delete that silently did nothing.
// And an update whose ATTRIBUTE half refuses (negative cost, ghost
// supplier) must refuse as a whole: the rename/reprice/tax-clear the
// operator was told failed must not already be in the catalog.

fn s25a_assert_internal<T: std::fmt::Debug>(res: Result<T, BridgeError>, needle: &str, door: &str) {
    match res {
        Err(BridgeError::Internal(msg)) => {
            assert!(msg.contains(needle), "{door}: {msg}")
        }
        other => panic!("{door}: expected Internal containing {needle:?}, got {other:?}"),
    }
}

fn s25a_poison_store(bridge: &TestBridge, store_id: &str) {
    let conn = bridge.db_manager().open_store(store_id).unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("store lock");
        panic!("s25a deliberate poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
}

#[tokio::test]
async fn s25a_poisoned_store_lock_refuses_every_product_door() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    // Control: the catalog answers before the fault lands.
    assert_eq!(list_scoped(&ctx, &read).await.unwrap().len(), 5);

    s25a_poison_store(&bridge, "store-pin");

    s25a_assert_internal(list_scoped(&ctx, &read).await, "store db lock", "list");
    s25a_assert_internal(
        list_warehouse_products_at_location(&ctx, &adjust, "01926b3a-0000-7000-8000-000000000001")
            .await,
        "store db lock",
        "warehouse list",
    );
    s25a_assert_internal(
        lookup_by_barcode(&ctx, &read, "8990001").await,
        "store db lock",
        "barcode lookup",
    );
    s25a_assert_internal(
        lookup_product_by_sku(&ctx, &read, "BURGER").await,
        "store db lock",
        "sku lookup",
    );
    s25a_assert_internal(
        get_product_track_serial(&ctx, &read, "TRACKED").await,
        "store db lock",
        "serial single",
    );
    s25a_assert_internal(
        get_product_track_serial_batch(&ctx, &read, &["TRACKED".to_string()]).await,
        "store db lock",
        "serial batch",
    );
    s25a_assert_internal(
        create_scoped(&ctx, &create, &create_args("SKU-S25A-POISON", 0)).await,
        "store db lock",
        "create",
    );
    s25a_assert_internal(
        update_scoped(&ctx, &update, &update_args("BURGER", None)).await,
        "store db lock",
        "update",
    );
    s25a_assert_internal(
        record_product_search(&ctx, &read, "BURGER").await,
        "store db lock",
        "record search",
    );
    s25a_assert_internal(
        delete_scoped(
            &ctx,
            &delete,
            &DeleteProductScopedArgs {
                sku: "BURGER".into(),
            },
        )
        .await,
        "store db lock",
        "delete",
    );
    s25a_assert_internal(
        get_recipe_scoped(&ctx, &read, "p-burger").await,
        "store db lock",
        "get recipe",
    );
    s25a_assert_internal(
        set_recipe_scoped(
            &ctx,
            &update,
            &slice11_recipe_args(vec![("p-bun", 1, "pcs")]),
        )
        .await,
        "store db lock",
        "set recipe",
    );
    s25a_assert_internal(
        delete_recipe_scoped(&ctx, &update, "p-burger").await,
        "store db lock",
        "delete recipe",
    );

    // The faulted writes changed nothing: read the store file
    // directly, since its mutex is the poisoned one.
    let path = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let db = Connection::open(&path).unwrap();
    let count = |sql: &str| -> i64 { db.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        count("SELECT COUNT(*) FROM products WHERE sku = 'SKU-S25A-POISON'"),
        0,
        "a refused create plants no product"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM products WHERE sku = 'BURGER'"),
        1,
        "a refused delete removes nothing"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM product_recipes WHERE parent_product_id = 'p-burger'"),
        0,
        "a refused recipe set writes nothing"
    );
}

#[tokio::test]
async fn s25a_unopenable_store_refuses_open_store_product_doors() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let create = bridge.token_granting(permissions::PRODUCTS_CREATE).await;
    let update = bridge.token_granting(permissions::PRODUCTS_UPDATE).await;
    let delete = bridge.token_granting(permissions::PRODUCTS_DELETE).await;
    slice11_seed_store_products(&bridge);
    let ctx = bridge.ctx();

    // Block the open the way a damaged data directory does: the
    // store file is renamed aside (never deleted, so the state can
    // be read back after) and a directory takes its place.
    let manager = bridge.db_manager();
    let path = manager.checked_store_db_path("store-pin").unwrap();
    manager.close_store("store-pin");
    std::fs::rename(&path, path.with_extension("s25a-away")).unwrap();
    std::fs::create_dir(&path).unwrap();

    // The six doors that open the store directly (the resolve_store
    // doors map the same failure inside ctx, pinned there).
    s25a_assert_internal(
        create_scoped(&ctx, &create, &create_args("SKU-S25A-BLOCKED", 0)).await,
        "opening store db",
        "create",
    );
    s25a_assert_internal(
        update_scoped(&ctx, &update, &update_args("BURGER", None)).await,
        "opening store db",
        "update",
    );
    s25a_assert_internal(
        delete_scoped(
            &ctx,
            &delete,
            &DeleteProductScopedArgs {
                sku: "BURGER".into(),
            },
        )
        .await,
        "opening store db",
        "delete",
    );
    s25a_assert_internal(
        get_recipe_scoped(&ctx, &read, "p-burger").await,
        "opening store db",
        "get recipe",
    );
    s25a_assert_internal(
        set_recipe_scoped(
            &ctx,
            &update,
            &slice11_recipe_args(vec![("p-bun", 1, "pcs")]),
        )
        .await,
        "opening store db",
        "set recipe",
    );
    s25a_assert_internal(
        delete_recipe_scoped(&ctx, &update, "p-burger").await,
        "opening store db",
        "delete recipe",
    );

    // Restore and read the state the refused doors left.
    manager.close_store("store-pin");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(path.with_extension("s25a-away"), &path).unwrap();
    assert!(
        lookup_product_by_sku(&ctx, &read, "SKU-S25A-BLOCKED")
            .await
            .unwrap()
            .is_none(),
        "a refused create plants no product"
    );
    assert!(
        lookup_product_by_sku(&ctx, &read, "BURGER")
            .await
            .unwrap()
            .is_some(),
        "a refused delete removes nothing"
    );
    assert!(
        get_recipe_scoped(&ctx, &read, "p-burger")
            .await
            .unwrap()
            .is_empty(),
        "a refused recipe set writes nothing"
    );
}

#[tokio::test]
async fn s25a_update_refused_attributes_leave_product_unchanged() {
    let bridge = seeded_cost_gate_bridge();
    slice22c_seed_tax_rates(&bridge);
    let ctx = bridge.ctx();

    let mut create = create_args("SKU-S25A-ATTR", 500);
    create.tax_rate_ids = vec!["rate-s22c-active".into()];
    create_scoped(&ctx, "manager-token", &create).await.unwrap();

    // Each case bundles a rename + reprice + tax-clear with an
    // attribute half that refuses. The whole update must refuse:
    // the operator is told it failed, so the catalog must still
    // hold the old name, price, assignments and cost.
    let mut negative_cost = update_args("SKU-S25A-ATTR", Some(-1));
    negative_cost.name = "Renamed".into();
    negative_cost.price_minor = 999;
    let mut ghost_supplier = update_args("SKU-S25A-ATTR", None);
    ghost_supplier.name = "Renamed".into();
    ghost_supplier.price_minor = 999;
    ghost_supplier.default_supplier_id = Some(Some("supplier-s25a-ghost".into()));
    for (label, args) in [
        ("negative cost", negative_cost),
        ("ghost supplier", ghost_supplier),
    ] {
        let err = update_scoped(&ctx, "manager-token", &args)
            .await
            .expect_err("refused attributes must refuse the update");
        assert!(
            matches!(
                err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    ..
                }
            ),
            "{label} must refuse as Validation, got {err:?}"
        );
        let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-ATTR")
            .await
            .unwrap()
            .expect("product survives the refused update");
        assert_eq!(
            dto.name, "SKU-S25A-ATTR",
            "{label}: refused update must not rename"
        );
        assert_eq!(
            dto.price.minor_units, 100,
            "{label}: refused update must not reprice"
        );
        assert_eq!(
            dto.tax_rate_ids,
            vec!["rate-s22c-active".to_string()],
            "{label}: refused update must not clear assignments"
        );
        assert_eq!(
            dto.cost_minor, 500,
            "{label}: refused update must not touch cost"
        );
        assert_eq!(
            dto.default_supplier_id, None,
            "{label}: refused update must not point at a ghost supplier"
        );
    }

    // A create naming a ghost supplier refuses the same way and
    // leaves no half-created product for the corrected retry.
    let mut ghost_create = create_args("SKU-S25A-GHOSTSUP", 0);
    ghost_create.default_supplier_id = Some("supplier-s25a-ghost".into());
    let err = create_scoped(&ctx, "manager-token", &ghost_create)
        .await
        .expect_err("ghost supplier must refuse the create");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                ..
            }
        ),
        "ghost supplier create must refuse as Validation, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-GHOSTSUP")
            .await
            .unwrap()
            .is_none(),
        "a refused create leaves no product behind"
    );
}

/// A bridge whose global DB is mutated before the manager token is
/// minted, for the create door's subscription gates.
fn s25a_manager_bridge(mutate_global: &str) -> TestBridge {
    let conn = fresh_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    if !mutate_global.is_empty() {
        conn.execute_batch(mutate_global).unwrap();
    }
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "manager-token".into(),
        SessionContext::new(
            "user-manager".into(),
            "role-manager".into(),
            "terminal-1".into(),
            "store-1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

#[tokio::test]
async fn s25a_create_refuses_forged_subscription_and_clock_rollback() {
    // A forged signature on the default row: the quota gate cannot
    // trust the tier, so the create refuses before any product
    // write — never a silent free pass at a claimed tier.
    let bridge = s25a_manager_bridge(
        "UPDATE tenant_subscription SET signature = 'forged-s25a' WHERE tenant_id = 'default';",
    );
    let ctx = bridge.ctx();
    let err = create_scoped(&ctx, "manager-token", &create_args("SKU-S25A-FORGED", 0))
        .await
        .expect_err("forged subscription must refuse the create");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::InvalidSubscriptionSignature,
                ..
            }
        ),
        "forged signature refuses as InvalidSubscriptionSignature, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-FORGED")
            .await
            .unwrap()
            .is_none(),
        "no product is written past the signature gate"
    );

    // A ledger timestamp far in the future is a rolled-back clock:
    // the create refuses as SystemClockTampered, again writing
    // nothing.
    let bridge = s25a_manager_bridge(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
             VALUES ('aud-s25a', 'user-manager', 'login', 'user', 'user-manager', '{}', 'success',
                     '2999-01-01T00:00:00.000Z');",
    );
    let ctx = bridge.ctx();
    let err = create_scoped(&ctx, "manager-token", &create_args("SKU-S25A-CLOCK", 0))
        .await
        .expect_err("clock rollback must refuse the create");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::SystemClockTampered,
                ..
            }
        ),
        "clock rollback refuses as SystemClockTampered, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-CLOCK")
            .await
            .unwrap()
            .is_none(),
        "no product is written past the clock gate"
    );
}

#[tokio::test]
async fn s25a_create_refuses_at_the_free_product_quota() {
    let bridge = seeded_cost_gate_bridge();
    let ctx = bridge.ctx();
    // Fill the store catalog to the Free cap (200) by raw SQL, the
    // way an import could; the next scoped create must refuse at
    // the quota gate and plant nothing.
    {
        let conn = bridge.db_manager().open_store("store-1").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (
                 SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 200
             )
             INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             SELECT 'p-s25a-' || n, 'S25A-QUOTA-' || n, 'Quota ' || n, 100, 'USD',
                    '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'
             FROM seq;",
        )
        .unwrap();
    }
    let err = create_scoped(&ctx, "manager-token", &create_args("SKU-S25A-OVERQUOTA", 0))
        .await
        .expect_err("create at the quota cap must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded,
                ..
            }
        ),
        "quota refusal is SubscriptionLimitExceeded, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-OVERQUOTA")
            .await
            .unwrap()
            .is_none(),
        "the over-quota product is not planted"
    );
}

/// The product quota tier is judged at STORE ledger time, not the
/// wall clock: a Plus row expired 7 days ago is inside its 14-day
/// grace on the wall clock (cap 500), but the store ledger 40 days
/// ahead proves grace lapsed, so the Free cap (200) applies.
/// `validate_clock_rollback` reads the GLOBAL ledger, which trading
/// does not advance, so it cannot substitute for this judgement.
///
/// The Plus stamp rides the seeded `BOOTSTRAP_FREE` sentinel, which
/// only a debug build accepts on a paid row
/// (`seeded_row_reaches_a_paid_tier`); no fixture can mint a
/// verifying paid signature. Release therefore never reaches the
/// quota gate: the signature gate ahead of it refuses first, and
/// that precedence is what the release arm pins.
#[tokio::test]
async fn create_judges_product_quota_at_store_ledger_time() {
    let expiry = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
    let bridge = s25a_manager_bridge(&format!(
        "UPDATE tenant_subscription SET tier_key = 'plus', status = 'active', \
         expires_at = '{expiry}' WHERE tenant_id = 'default';"
    ));
    let ctx = bridge.ctx();
    {
        let conn = bridge.db_manager().open_store("store-1").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "WITH RECURSIVE seq(n) AS (
                 SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 200
             )
             INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
             SELECT 'p-ledger-' || n, 'LEDGER-QUOTA-' || n, 'Quota ' || n, 100, 'USD',
                    '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'
             FROM seq;",
        )
        .unwrap();
        let ledger_now = (chrono::Utc::now() + chrono::Duration::days(40)).to_rfc3339();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) \
             VALUES ('s-ledger', 'completed', 1000, 'USD', 1, ?1, ?1)",
            rusqlite::params![ledger_now],
        )
        .unwrap();
    }
    let result = create_scoped(
        &ctx,
        "manager-token",
        &create_args("SKU-LEDGER-OVERQUOTA", 0),
    )
    .await;
    if crate::testing::seeded_row_reaches_a_paid_tier() {
        let err = result.expect_err("ledger-proven grace lapse must apply the Free product cap");
        assert!(
            matches!(
                err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded,
                    ..
                }
            ),
            "quota refusal is SubscriptionLimitExceeded, got {err:?}"
        );
    } else {
        crate::testing::assert_refused_by_the_seeded_row(&bridge, result, "plus").await;
    }
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-LEDGER-OVERQUOTA")
            .await
            .unwrap()
            .is_none(),
        "the over-quota product is not planted"
    );
}

#[tokio::test]
async fn s25a_broken_tax_rates_table_refuses_create_and_update_atomically() {
    let bridge = seeded_cost_gate_bridge();
    slice22c_seed_tax_rates(&bridge);
    let ctx = bridge.ctx();
    let mut create = create_args("SKU-S25A-TAXOK", 0);
    create.tax_rate_ids = vec!["rate-s22c-active".into()];
    create_scoped(&ctx, "manager-token", &create).await.unwrap();

    // The rates table is gone (corrupt store): the pre-write
    // resolvability check itself faults, and neither door may
    // half-apply — no new product, no rename of the existing one.
    {
        let conn = bridge.db_manager().open_store("store-1").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE tax_rates;")
            .unwrap();
    }
    let mut bad_create = create_args("SKU-S25A-TAXBAD", 0);
    bad_create.tax_rate_ids = vec!["rate-s22c-active".into()];
    let err = create_scoped(&ctx, "manager-token", &bad_create)
        .await
        .expect_err("broken tax_rates must refuse the create");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "broken tax_rates surfaces as Db, got {err:?}"
    );
    assert!(
        lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-TAXBAD")
            .await
            .unwrap()
            .is_none(),
        "a refused create leaves no product behind"
    );

    let mut bad_update = update_args("SKU-S25A-TAXOK", None);
    bad_update.name = "Renamed".into();
    bad_update.tax_rate_ids = vec!["rate-s22c-active".into()];
    let err = update_scoped(&ctx, "manager-token", &bad_update)
        .await
        .expect_err("broken tax_rates must refuse the update");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "broken tax_rates surfaces as Db, got {err:?}"
    );
    let dto = lookup_product_by_sku(&ctx, "manager-token", "SKU-S25A-TAXOK")
        .await
        .unwrap()
        .expect("product survives the refused update");
    assert_eq!(dto.name, "SKU-S25A-TAXOK", "refused update must not rename");
}

#[tokio::test]
async fn s25a_product_dtos_carry_image_assignments() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    slice11_seed_store_products(&bridge);
    // Two assignments on BURGER (slot 2 seeded first, so ordering
    // is the mapper's, not insertion order) plus the slot-1 mirror.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO product_images (product_id, slot, hash, position) VALUES
                ('p-burger', 2, 'bbbbbbbbbbbbbbbb', 1),
                ('p-burger', 1, 'aaaaaaaaaaaaaaaa', 0);
             UPDATE products SET image_hash = 'aaaaaaaaaaaaaaaa' WHERE id = 'p-burger';",
        )
        .unwrap();
    }
    let ctx = bridge.ctx();

    // List door (batch mapper).
    let listed = list_scoped(&ctx, &read).await.unwrap();
    let burger = listed.iter().find(|p| p.sku == "BURGER").unwrap();
    assert_eq!(burger.image_hash.as_deref(), Some("aaaaaaaaaaaaaaaa"));
    let images = burger.images.as_ref().expect("list DTO carries images");
    assert_eq!(images.len(), 2);
    assert_eq!(
        (images[0].slot, images[0].hash.as_str(), images[0].position),
        (1, "aaaaaaaaaaaaaaaa", 0)
    );
    assert_eq!(
        (images[1].slot, images[1].hash.as_str(), images[1].position),
        (2, "bbbbbbbbbbbbbbbb", 1)
    );
    let bun = listed.iter().find(|p| p.sku == "BUN").unwrap();
    assert_eq!(
        bun.images.as_ref().map(Vec::len),
        Some(0),
        "a product without assignments carries an empty list, not None"
    );

    // Single-product doors (shared mapper): SKU and barcode agree
    // with the list door on the same assignments.
    for dto in [
        lookup_product_by_sku(&ctx, &read, "BURGER")
            .await
            .unwrap()
            .expect("sku lookup resolves"),
        lookup_by_barcode(&ctx, &read, "8990001")
            .await
            .unwrap()
            .expect("barcode lookup resolves"),
    ] {
        assert_eq!(dto.image_hash.as_deref(), Some("aaaaaaaaaaaaaaaa"));
        let images = dto.images.as_ref().expect("lookup DTO carries images");
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].hash, "aaaaaaaaaaaaaaaa");
        assert_eq!(images[1].slot, 2);
        assert_eq!(images[1].position, 1);
    }
}

// ── Slice 32b: adjust-stock fault doors ─────────────────────────────
//
// The slice-31 measurement left the whole refusal half of
// `adjust_stock_scoped` uncovered: only the happy path landed.
// Every arm below asserts the same invariant from the operator's
// side — a refused adjustment changes no quantity and writes no
// stock movement, and the store stays usable for the corrected
// retry.

/// Seed the session store with one adjustable product holding 10
/// at the canonical location (the `adjusting_stock...` shape).
fn s32b_seed_adjustable(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, price_updated_at)
            VALUES ('p-s32b', 'SKU-S32B', 'Adjustable', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty) VALUES ('p-s32b', 10);
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
            VALUES ('p-s32b', '01926b3a-0000-7000-8000-000000000001', 10, '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
}

/// `(summary qty, movement count)` read through the pooled store
/// connection.
fn s32b_stock_state(bridge: &TestBridge) -> (i64, i64) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    let qty = db
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'p-s32b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let movements = db
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE item_id = 'p-s32b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (qty, movements)
}

fn s32b_adjust_args(sku: &str, delta: i64, reason: &str) -> AdjustStockArgs {
    AdjustStockArgs {
        sku: sku.into(),
        delta,
        reason: reason.into(),
    }
}

#[tokio::test]
async fn slice32b_adjust_stock_gates_validation_and_core_refusals_change_nothing() {
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    let read = bridge.token_granting(permissions::PRODUCTS_READ).await;
    s32b_seed_adjustable(&bridge);
    let ctx = bridge.ctx();
    let valid = s32b_adjust_args("SKU-S32B", 5, "count");

    // Session and permission gates refuse before any write: a
    // bogus token is InvalidSession, a read-only token is
    // PermissionDenied — inventory:adjust is the exact gate.
    assert!(matches!(
        adjust_stock_scoped(&ctx, "bogus", &valid).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        adjust_stock_scoped(&ctx, &read, &valid).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Field validation: blank sku, blank reason and a zero
    // delta each refuse as Invalid naming the field.
    for (label, args, needle) in [
        ("blank sku", s32b_adjust_args("  ", 5, "count"), "sku"),
        (
            "blank reason",
            s32b_adjust_args("SKU-S32B", 5, " \t"),
            "reason",
        ),
        (
            "zero delta",
            s32b_adjust_args("SKU-S32B", 0, "count"),
            "delta",
        ),
    ] {
        let err = adjust_stock_scoped(&ctx, &adjust, &args)
            .await
            .expect_err("invalid adjustment must refuse");
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains(needle)),
            "{label}: {err:?}"
        );
    }

    // Core refusals propagate with their typed kind: an unknown
    // SKU is NotFound, an over-deduction is the typed shortfall
    // — neither degrades into a silent no-op or a negative qty.
    let err = adjust_stock_scoped(
        &ctx,
        &adjust,
        &s32b_adjust_args("SKU-S32B-GHOST", 5, "count"),
    )
    .await
    .expect_err("an unknown SKU must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            }
        ),
        "{err:?}"
    );
    let err = adjust_stock_scoped(&ctx, &adjust, &s32b_adjust_args("SKU-S32B", -11, "count"))
        .await
        .expect_err("an over-deduction must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::InsufficientStockAtLocation,
                ..
            }
        ),
        "{err:?}"
    );

    assert_eq!(
        s32b_stock_state(&bridge),
        (10, 0),
        "every refused adjustment left qty and movements untouched"
    );

    // Control: the same door lands once the arguments are valid.
    assert_eq!(
        adjust_stock_scoped(&ctx, &adjust, &valid).await.unwrap(),
        15
    );
    assert_eq!(s32b_stock_state(&bridge), (15, 1));
}

#[tokio::test]
async fn slice32b_adjust_stock_poisoned_and_unopenable_store_refuse() {
    // Poisoned store lock: Internal naming the lock, nothing
    // written behind the fault.
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    s32b_seed_adjustable(&bridge);
    let ctx = bridge.ctx();
    s25a_poison_store(&bridge, "store-pin");
    s25a_assert_internal(
        adjust_stock_scoped(&ctx, &adjust, &s32b_adjust_args("SKU-S32B", 5, "count")).await,
        "store db lock",
        "adjust stock (poisoned)",
    );
    let path = bridge
        .db_manager()
        .checked_store_db_path("store-pin")
        .unwrap();
    let db = Connection::open(&path).unwrap();
    let qty: i64 = db
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'p-s32b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let movements: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE item_id = 'p-s32b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!((qty, movements), (10, 0), "a poisoned lock writes nothing");
    drop(db);

    // Unopenable store (a directory squatting at the store
    // file): Internal naming the open, and the restored store
    // still holds the pre-fault quantity for the retry.
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    s32b_seed_adjustable(&bridge);
    let ctx = bridge.ctx();
    let manager = bridge.db_manager();
    let path = manager.checked_store_db_path("store-pin").unwrap();
    manager.close_store("store-pin");
    std::fs::rename(&path, path.with_extension("s32b-away")).unwrap();
    std::fs::create_dir(&path).unwrap();
    // Prefix, not contains: the downstream open error itself
    // mentions opening the store, so only the door's own stage
    // prefix proves this closure named the fault.
    match adjust_stock_scoped(&ctx, &adjust, &s32b_adjust_args("SKU-S32B", 5, "count")).await {
        Err(BridgeError::Internal(msg)) => {
            assert!(msg.starts_with("opening store db: "), "{msg}")
        }
        other => panic!("adjust stock (unopenable): expected Internal, got {other:?}"),
    }
    manager.close_store("store-pin");
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(path.with_extension("s32b-away"), &path).unwrap();
    assert_eq!(
        s32b_stock_state(&bridge),
        (10, 0),
        "a refused open writes nothing"
    );
    assert_eq!(
        adjust_stock_scoped(&ctx, &adjust, &s32b_adjust_args("SKU-S32B", 5, "count"))
            .await
            .unwrap(),
        15,
        "the restored store accepts the corrected retry"
    );
}

#[tokio::test]
async fn slice32b_adjust_stock_transaction_faults_roll_back_and_store_stays_usable() {
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    s32b_seed_adjustable(&bridge);
    let ctx = bridge.ctx();
    let valid = s32b_adjust_args("SKU-S32B", 5, "count");

    // A transaction leaked onto the pooled connection: starting
    // the adjustment's transaction faults as Internal naming
    // the stage, and nothing is written inside the leaked
    // transaction either.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("BEGIN").unwrap();
    }
    s25a_assert_internal(
        adjust_stock_scoped(&ctx, &adjust, &valid).await,
        "starting tx",
        "adjust stock (leaked tx)",
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("ROLLBACK").unwrap();
    }
    assert_eq!(s32b_stock_state(&bridge), (10, 0));

    // A mid-write fault after the movement row lands (the
    // summary upsert aborts): the whole transaction rolls
    // back, so no orphan movement survives a refused
    // adjustment.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s32b_summary_block BEFORE UPDATE ON stock_summary
             BEGIN SELECT RAISE(ABORT, 's32b summary blocked'); END;",
        )
        .unwrap();
    }
    let err = adjust_stock_scoped(&ctx, &adjust, &valid)
        .await
        .expect_err("a mid-write fault must refuse the adjustment");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TRIGGER s32b_summary_block").unwrap();
    }
    assert_eq!(
        s32b_stock_state(&bridge),
        (10, 0),
        "the movement rolled back with the refused adjustment"
    );

    // Every write succeeds and the COMMIT faults (a deferred
    // foreign key tripped by the movement insert): Internal
    // naming the commit, the quantity and movement roll back,
    // and the pooled connection is not left inside the failed
    // transaction.
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE s32b_commit_fk (
                 k TEXT REFERENCES products(id) DEFERRABLE INITIALLY DEFERRED);
             CREATE TRIGGER s32b_commit_ins AFTER INSERT ON stock_movements
             BEGIN INSERT INTO s32b_commit_fk VALUES ('s32b-ghost'); END;",
        )
        .unwrap();
    }
    s25a_assert_internal(
        adjust_stock_scoped(&ctx, &adjust, &valid).await,
        "commit tx",
        "adjust stock (commit fault)",
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TRIGGER s32b_commit_ins; DROP TABLE s32b_commit_fk;")
            .unwrap();
    }
    assert_eq!(
        s32b_stock_state(&bridge),
        (10, 0),
        "a failed commit leaves no quantity change and no movement"
    );
    assert_eq!(
        adjust_stock_scoped(&ctx, &adjust, &valid).await.unwrap(),
        15,
        "the store stays usable after every transaction fault"
    );
    assert_eq!(s32b_stock_state(&bridge), (15, 1));
}

// ── live-roster gate: trashed-but-active holder ────────────────────

/// Trashing sets `deleted_at` but leaves `is_active = 1`; the
/// permission gate checks `is_active` only and `resolve_session`
/// revalidation skips a token's first resolve. A trashed holder of
/// `inventory:adjust` could therefore move stock on first use. The
/// door must refuse directly, leave quantity and movements
/// untouched, and admit the same holder once restored live; a
/// deactivated holder refuses too.
#[tokio::test]
async fn adjust_stock_door_refuses_trashed_but_active_and_deactivated_holder() {
    let bridge = TestBridge::new();
    let adjust = bridge.token_granting(permissions::INVENTORY_ADJUST).await;
    s32b_seed_adjustable(&bridge);
    let ctx = bridge.ctx();
    let valid = s32b_adjust_args("SKU-S32B", 5, "count");

    // Trash the holder BEFORE the token is resolved: first resolve
    // skips revalidation by design, so only a direct live read refuses.
    {
        let global = ctx.lock_global().await;
        let trashed = global
            .execute(
                "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' \
                 WHERE id = 'user-pin-inventory:adjust' AND is_active = 1",
                [],
            )
            .unwrap();
        assert_eq!(trashed, 1, "holder trashed, still active");
    }
    let err = adjust_stock_scoped(&ctx, &adjust, &valid)
        .await
        .expect_err("trashed-but-active holder must not adjust stock");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    assert_eq!(
        s32b_stock_state(&bridge),
        (10, 0),
        "a refused adjustment left qty and movements untouched"
    );

    // Deactivated (restored from trash, is_active = 0) also refuses.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL, is_active = 0 \
                 WHERE id = 'user-pin-inventory:adjust'",
                [],
            )
            .unwrap();
    }
    assert!(matches!(
        adjust_stock_scoped(&ctx, &adjust, &valid).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(s32b_stock_state(&bridge), (10, 0));

    // Live control: the same holder, restored, adjusts.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET is_active = 1 WHERE id = 'user-pin-inventory:adjust'",
                [],
            )
            .unwrap();
    }
    assert_eq!(
        adjust_stock_scoped(&ctx, &adjust, &valid).await.unwrap(),
        15,
        "live holder adjusts"
    );
    assert_eq!(s32b_stock_state(&bridge), (15, 1));
}

use super::*;
use kasirmu_core::migrations;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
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

// ── DTO struct tests ──────────────────────────────────────────

#[test]
fn product_dto_debug() {
    let dto = ProductDto {
        id: "prod-1".into(),
        sku: "LATTE".into(),
        name: "Caffè Latte".into(),
        category: Some("Drinks".into()),
        price: MoneyDto {
            minor_units: 450,
            currency: "USD".into(),
        },
        barcode: Some("4901234567890".into()),
        in_stock: true,
        stock_qty: Some(50),
        tax_rate_ids: vec![],
        created_at: "2025-01-01T00:00:00Z".into(),
        price_updated_at: "2025-01-01T00:00:00Z".into(),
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
    assert!(d.contains("LATTE"));
    assert!(d.contains("Drinks"));
}

#[test]
fn money_dto_serialize() {
    let dto = MoneyDto {
        minor_units: 1000,
        currency: "IDR".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["minor_units"], 1000);
    assert_eq!(json["currency"], "IDR");
}

#[test]
fn adjust_stock_args_deserialize() {
    let json = r#"{"sku":"LATTE","delta":5,"reason":"restock"}"#;
    let args: AdjustStockArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "LATTE");
    assert_eq!(args.delta, 5);
    assert_eq!(args.reason, "restock");
}

#[test]
fn adjust_stock_args_debug() {
    let args = AdjustStockArgs {
        sku: "TEA".into(),
        delta: -2,
        reason: "damaged".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("TEA"));
    assert!(d.contains("damaged"));
}

#[test]
fn create_product_args_deserialize() {
    let json = r#"{"user_id":"u1","sku":"LATTE","name":"Latte","price_minor":450,"currency":"USD","category_id":null,"barcode":null,"initial_stock":10,"tax_rate_ids":[]}"#;
    let args: CreateProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "LATTE");
    assert_eq!(args.price_minor, 450);
    assert_eq!(args.initial_stock, 10);
}

#[test]
fn create_product_args_debug() {
    let args = CreateProductArgs {
        user_id: "u1".into(),
        sku: "TEA".into(),
        name: "Green Tea".into(),
        price_minor: 275,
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
    assert!(d.contains("Green Tea"));
}

#[test]
fn create_product_result_serialize() {
    let result = CreateProductResult {
        sku: "LATTE".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "LATTE");
}

#[test]
fn update_product_args_deserialize() {
    let json = r#"{"user_id":"u1","sku":"LATTE","name":"Latte XL","price_minor":500,"currency":"USD","category_id":null,"barcode":null,"tax_rate_ids":[]}"#;
    let args: UpdateProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Latte XL");
    assert_eq!(args.price_minor, 500);
}

#[test]
fn update_product_result_serialize() {
    let result = UpdateProductResult {
        sku: "LATTE".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["sku"], "LATTE");
}

#[test]
fn delete_product_args_deserialize() {
    let json = r#"{"user_id":"u1","sku":"OLD-SKU"}"#;
    let args: DeleteProductArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.sku, "OLD-SKU");
}

#[test]
fn delete_product_args_debug() {
    let args = DeleteProductArgs {
        user_id: "u1".into(),
        sku: "OLD".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("OLD"));
}

// ── R3: page_window ────────────────────────────────────────────────────
//
// `page_window` is the Rust half of the bounded list path and `paginate()` in
// `ui/src/utils/list-policy.ts` is the other. The doc comment on
// `page_window` claims the two halves cannot drift apart; these tests are what
// make that claim true rather than an assertion in a comment. The same
// property is proved for the UI half at `list-policy.test.ts:65`.

#[test]
fn page_window_no_bounds_is_the_whole_list() {
    assert_eq!(page_window(10, None, None), (0, 10));
}

#[test]
fn page_window_limits_without_offset() {
    assert_eq!(page_window(10, Some(3), None), (0, 3));
}

/// R3 acceptance: "one assert proves page 2 offsets correctly".
///
/// The failure this guards is an offset that is accepted but not applied: the
/// window then starts at 0, so page 2 IS page 1. On a POS screen that reads
/// as a broken pager rather than as a wrong offset, which is why it is worth
/// an explicit test and not just the happy path above.
#[test]
fn page_window_page_two_offsets_correctly() {
    // 10 rows at 3 per page: page 1 [0,3), page 2 [3,6), page 3 [6,9),
    // page 4 [9,10).
    assert_eq!(page_window(10, Some(3), Some(0)), (0, 3));
    assert_eq!(page_window(10, Some(3), Some(3)), (3, 6));
    assert_eq!(page_window(10, Some(3), Some(6)), (6, 9));
    assert_eq!(page_window(10, Some(3), Some(9)), (9, 10));
}

#[test]
fn page_window_clamps_past_the_end_instead_of_panicking() {
    // Both callers do `drain(start..end)`, which panics if `end < start`, so
    // the clamp is load-bearing rather than cosmetic.
    // An offset beyond the row set clamps to the end...
    assert_eq!(page_window(10, Some(3), Some(999)), (10, 10));
    // ...and a limit running past the end stops at the end.
    assert_eq!(page_window(10, Some(999), Some(6)), (6, 10));
}

#[test]
fn page_window_never_returns_end_before_start() {
    // The same clamp reached from an empty list, which is the state of a
    // freshly seeded store.
    assert_eq!(page_window(0, Some(3), Some(6)), (0, 0));
    assert_eq!(page_window(0, None, None), (0, 0));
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

/// MOBILE-ADJUST-STOCK-SKIPS-PERMISSION-01, the attribution half: the tablet's
/// adjustment must land in `stock_movements` WITH the reason and the actor. The
/// deployed door used the deprecated `store.adjust_stock`, which wrote
/// `reason = NULL`, no terminal and no user — a stock move no one can trace, and
/// no permission check in front of it either (the `inventory:adjust` gate the
/// desktop bridge has is pinned by the command wrapper, not reachable here).
#[test]
fn a_stock_adjustment_records_its_reason_and_actor() {
    let conn = fresh_conn();
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type)
         VALUES ('01926b3a-0000-7000-8000-000000000001', 'Default', 'store')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
         VALUES ('p-1', 'WIDGET', 'Widget', 500, 'USD', 'retail')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty)
         VALUES ('p-1', '01926b3a-0000-7000-8000-000000000001', 10)",
        [],
    )
    .unwrap();

    let store = kasirmu_core::db::Store::new(&conn);
    let qty = apply_stock_adjustment(
        &store,
        &conn,
        "WIDGET",
        5,
        "restock",
        &kasirmu_core::terminal::TerminalId::from("term-mobile"),
        &kasirmu_core::user::UserId::from("user-stock"),
    )
    .unwrap();
    assert_eq!(qty, 15);

    let (reason, terminal, user): (Option<String>, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT reason, source_terminal_id, source_user_id FROM stock_movements
             WHERE item_id = 'p-1' AND delta = 5",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(reason.as_deref(), Some("restock"));
    assert_eq!(terminal.as_deref(), Some("term-mobile"));
    assert_eq!(user.as_deref(), Some("user-stock"));
}

// Wave5 IPC census: a session alone must not open this door.
fn wave5_lite_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        ).unwrap();
    }
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "lite-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

#[tokio::test]
async fn wave5_product_read_doors_deny_session_without_products_read() {
    use tauri::Manager as _;
    let (app, _dir) = wave5_lite_app();
    assert!(matches!(
        list_products_scoped("lite-token".into(), None, None, app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_warehouse_products_scoped("lite-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        lookup_by_barcode_scoped("lite-token".into(), "4901234567890".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        lookup_product_by_sku_scoped("lite-token".into(), "LATTE".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_product_track_serial_scoped("lite-token".into(), "LATTE".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_product_track_serial_batch_scoped(
            "lite-token".into(),
            vec!["LATTE".into()],
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

// ── Create/update atomicity vs bridge twin ─────────────────────────
// Bridge create_scoped/update_scoped pre-validate tax rates, cost and
// supplier (ensure_tax_rates_resolvable /
// ensure_product_attributes_resolvable) BEFORE any write. The tablet
// fork never received that fix: a bad tax id left a half-created
// product (corrected retry dies on duplicate SKU) or a rename/reprice
// the operator was told had failed; a negative cost / ghost supplier
// refused only in update_product_attributes, after rename+tax landed.

fn create_args(sku: &str) -> CreateProductScopedArgs {
    CreateProductScopedArgs {
        sku: sku.into(),
        name: "Widget".into(),
        price_minor: 500,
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
    }
}

fn update_args(sku: &str, name: &str) -> UpdateProductScopedArgs {
    UpdateProductScopedArgs {
        sku: sku.into(),
        name: name.into(),
        price_minor: 900,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        tax_rate_ids: vec![],
        product_type: None,
        cost_minor: None,
        brand: None,
        rack_location: None,
        notes: None,
        unit: None,
        is_active: None,
        default_supplier_id: None,
    }
}

fn product_count(conn: &Connection, sku: &str) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM products WHERE sku = ?1", [sku], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn create_with_unknown_tax_rate_leaves_no_product() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let mut args = create_args("TAX-GHOST");
    args.tax_rate_ids = vec!["no-such-rate".into()];
    assert!(run_create_product(&store, &args).is_err());
    assert_eq!(
        product_count(&conn, "TAX-GHOST"),
        0,
        "half-created product left behind"
    );
}

#[test]
fn create_with_ghost_supplier_leaves_no_product() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let mut args = create_args("SUP-GHOST");
    args.default_supplier_id = Some("no-such-supplier".into());
    assert!(run_create_product(&store, &args).is_err());
    assert_eq!(product_count(&conn, "SUP-GHOST"), 0);
}

#[test]
fn update_with_unknown_tax_rate_keeps_old_name_and_price() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("UPD-TAX")).unwrap();
    let mut args = update_args("UPD-TAX", "Renamed");
    args.tax_rate_ids = vec!["no-such-rate".into()];
    assert!(run_update_product(&store, &args).is_err());
    let (name, price): (String, i64) = conn
        .query_row(
            "SELECT name, price_minor FROM products WHERE sku = 'UPD-TAX'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (name.as_str(), price),
        ("Widget", 500),
        "refused update still landed"
    );
}

#[test]
fn update_with_negative_cost_keeps_old_name_and_price() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("UPD-COST")).unwrap();
    let mut args = update_args("UPD-COST", "Renamed");
    args.cost_minor = Some(-1);
    assert!(run_update_product(&store, &args).is_err());
    let (name, price): (String, i64) = conn
        .query_row(
            "SELECT name, price_minor FROM products WHERE sku = 'UPD-COST'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (name.as_str(), price),
        ("Widget", 500),
        "refused update still landed"
    );
}

#[test]
fn update_with_ghost_supplier_keeps_old_name_and_price() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("UPD-SUP")).unwrap();
    let mut args = update_args("UPD-SUP", "Renamed");
    args.default_supplier_id = Some(Some("no-such-supplier".into()));
    assert!(run_update_product(&store, &args).is_err());
    let (name, price): (String, i64) = conn
        .query_row(
            "SELECT name, price_minor FROM products WHERE sku = 'UPD-SUP'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        (name.as_str(), price),
        ("Widget", 500),
        "refused update still landed"
    );
}

#[test]
fn delete_returns_version_above_the_deleted_row() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("DEL-VER")).unwrap();
    let row_version: i64 = conn
        .query_row(
            "SELECT version FROM products WHERE sku = 'DEL-VER'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let delete_version = run_delete_product(&store, "DEL-VER").unwrap();
    assert_eq!(delete_version, row_version + 1);
    assert_eq!(product_count(&conn, "DEL-VER"), 0);
}

#[test]
fn delete_unknown_sku_refuses() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    assert!(run_delete_product(&store, "NO-SUCH-SKU").is_err());
}

#[test]
fn warehouse_list_excludes_services() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("WH-RETAIL")).unwrap();
    let mut svc = create_args("WH-SERVICE");
    svc.product_type = "service".into();
    run_create_product(&store, &svc).unwrap();
    let rows = run_list_warehouse_products(&conn).unwrap();
    assert!(rows.iter().any(|r| r.sku == "WH-RETAIL"));
    assert!(
        !rows.iter().any(|r| r.sku == "WH-SERVICE"),
        "service leaked into warehouse list"
    );
}

#[test]
fn recipe_roundtrip_replace_and_delete() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    run_create_product(&store, &create_args("BURGER")).unwrap();
    run_create_product(&store, &create_args("BUN")).unwrap();
    run_create_product(&store, &create_args("PATTY")).unwrap();
    let id_of = |sku: &str| -> String {
        conn.query_row("SELECT id FROM products WHERE sku = ?1", [sku], |r| {
            r.get(0)
        })
        .unwrap()
    };
    let (burger, bun, patty) = (id_of("BURGER"), id_of("BUN"), id_of("PATTY"));
    assert!(run_get_recipe(&store, &burger).unwrap().is_empty());

    let set = run_set_recipe(
        &store,
        &SetRecipeScopedArgs {
            parent_product_id: burger.clone(),
            ingredients: vec![
                RecipeIngredientInputDto {
                    ingredient_product_id: bun.clone(),
                    quantity_required: 1,
                    unit: "pcs".into(),
                },
                RecipeIngredientInputDto {
                    ingredient_product_id: patty.clone(),
                    quantity_required: 2,
                    unit: "pcs".into(),
                },
            ],
        },
    )
    .unwrap();
    assert_eq!(set.len(), 2);
    let bun_row = set.iter().find(|r| r.ingredient_sku == "BUN").unwrap();
    assert_eq!(
        (bun_row.quantity_required, bun_row.unit.as_str()),
        (1, "pcs")
    );
    assert_eq!(run_get_recipe(&store, &burger).unwrap().len(), 2);

    // Replace, not append.
    let replaced = run_set_recipe(
        &store,
        &SetRecipeScopedArgs {
            parent_product_id: burger.clone(),
            ingredients: vec![RecipeIngredientInputDto {
                ingredient_product_id: bun,
                quantity_required: 3,
                unit: "pcs".into(),
            }],
        },
    )
    .unwrap();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].quantity_required, 3);

    assert_eq!(run_delete_recipe(&store, &burger).unwrap(), 1);
    assert!(run_get_recipe(&store, &burger).unwrap().is_empty());
}

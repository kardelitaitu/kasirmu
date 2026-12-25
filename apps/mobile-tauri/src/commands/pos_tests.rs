//! Tablet POS door tests. The command bodies live in
//! `kasirmu_bridge::pos` (shared with desktop) and are pinned there —
//! cart gates, hold/open-bill verticals, preview plugin/tip rules and
//! the COR-7 replay guard all have bridge tests. What stays here is
//! what only this shell can prove: the DTO wire shapes the UI sends,
//! that the scoped doors authenticate, and that the tablet doors
//! actually delegate (a below-catalog add is refused for a
//! process-only cashier, a replayed checkout attempt answers with the
//! original receipt, the shortfall gates fire).

use super::*;
use kasirmu_core::Sku;
use kasirmu_core::migrations;
use kasirmu_core::{Currency, Money};
use rusqlite::Connection;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

#[test]
fn start_cart_add_line() {
    let mut cart = kasirmu_core::Cart::new(usd());
    let cart_id = cart.id();

    let line = kasirmu_core::CartLine::new(Sku::new("COFFEE"), 2, price(350));
    cart.add_line(line).unwrap();

    assert_eq!(cart.line_count(), 1);
    let total = cart.total();
    assert_eq!(total.unwrap().minor_units, 700);
    assert_eq!(total.unwrap().currency, usd());
    assert!(!cart_id.to_string().is_empty());

    let line2 = kasirmu_core::CartLine::new(Sku::new("BAGEL"), 1, price(450));
    cart.add_line(line2).unwrap();
    assert_eq!(cart.line_count(), 2);
    assert_eq!(cart.total().unwrap().minor_units, 1150);
}

#[test]
fn start_sale_args_defaults_currency() {
    let args: StartSaleArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.currency, "");
}

#[test]
fn add_line_args_deserialize() {
    let json = r#"{"cartId":"550e8400-e29b-41d4-a716-446655440000","sku":"COFFEE","qty":3,"unitPriceMinor":350}"#;
    let args: AddLineArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku.as_str(), "COFFEE");
    assert_eq!(args.qty, 3);
    assert_eq!(args.unit_price_minor, 350);
}

#[test]
fn set_cart_discount_args_deserialize() {
    let json = r#"{"cartId":"660e8400-e29b-41d4-a716-446655440001","percent":10,"label":"Senior Discount","userId":"u1"}"#;
    let args: SetCartDiscountArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.percent, 10);
    assert_eq!(args.label, Some("Senior Discount".into()));
    assert_eq!(args.user_id, "u1");
}

#[test]
fn complete_sale_args_deserialize_minimal() {
    let json =
        r#"{"cartId":"770e8400-e29b-41d4-a716-446655440002","paymentMethod":"cash","userId":"u2"}"#;
    let args: CompleteSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.payment_method, "cash");
    assert!(args.tendered_minor.is_none());
    assert!(args.customer_id.is_none());
    assert!(args.serial_numbers.is_none());
}

#[test]
fn scoped_args_accept_every_field_the_shipped_ui_sends() {
    // The `deny_unknown_fields` decision, pinned: this JSON is the union of
    // what the two PaymentModal senders actually put on the wire (main path +
    // QRIS path, including the `tenderSnapshot` spread), so it must parse.
    let json = r#"{"cartId":"550e8400-e29b-41d4-a716-446655440009",
        "paymentMethod":"SPLIT","tenderedMinor":null,"customerId":"cust-1",
        "paymentSplits":[{"method":"CASH","amountMinor":300}],
        "customerName":"Ann","serialNumbers":[{"sku":"COFFEE","serial":"S-1"}],
        "promotionIds":["promo-1"],"attemptId":"att-1","taxEstimated":true,
        "tipMinor":50,"serviceChargeMinor":25,"baseCurrency":"IDR",
        "baseTotalMinor":1000,"tenderRateMillionths":1500000}"#;
    let args: CompleteSaleScopedArgs = serde_json::from_str(json)
        .unwrap_or_else(|e| panic!("the live checkout payload must deserialize, got {e}"));
    assert_eq!(args.attempt_id.as_deref(), Some("att-1"));

    // And the reason the attribute went on: a key the DTO does not have is
    // now a loud failure instead of a silently dropped attempt id.
    let typo = r#"{"cartId":"550e8400-e29b-41d4-a716-446655440009",
        "paymentMethod":"CASH","tenderedMinor":null,"attemptIden":"att-1"}"#;
    assert!(
        serde_json::from_str::<CompleteSaleScopedArgs>(typo).is_err(),
        "an unknown field must be refused, not dropped"
    );
}

#[test]
fn shortfall_args_refuse_unknown_fields() {
    // The shared shortfall DTO carries `deny_unknown_fields`, so a key
    // forwarded through the PaymentModal `as CompleteSaleScopedArgs`
    // casts (which suppress excess-property checking) hard-fails instead
    // of silently dropping — on both shells, since the DTO is shared.
    let base = r#"{"cartId":"550e8400-e29b-41d4-a716-446655440009","paymentMethod":"CASH","tenderedMinor":700,"lines":[{"sku":"SF-COLLIDE","qty":2,"unitPriceMinor":350}],"totalMinor":700,"currency":"USD","discountPercent":0,"resolutions":[],"attemptId":"att-1"}"#;
    let ok = serde_json::from_str::<CompleteSaleWithResolvedShortfallsArgs>(base);
    assert!(
        ok.is_ok(),
        "the live shortfall payload must parse, got {ok:?}"
    );

    let with_extra = base.replace(
        "\"attemptId\":\"att-1\"",
        "\"attemptId\":\"att-1\",\"tenderSnapshotExtra\":1",
    );
    assert!(
        serde_json::from_str::<CompleteSaleWithResolvedShortfallsArgs>(&with_extra).is_err(),
        "an unknown field must hard-fail, not drop"
    );
}

// ── Door harness ───────────────────────────────────────────────────

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

/// Seed a user with ONLY sales:process permission (no SALES_OVERRIDE_PRICE).
fn seed_cashier_without_override_permission(conn: &Connection, user_id: &str) {
    conn.execute_batch(&format!(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited sales', '[\"sales:process\"]', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, display_name, role_id, pin_hash, is_active, created_at, updated_at) VALUES
            ('{user_id}', '{user_id}', 'Cashier', 'role-lite', 'hashed', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ))
    .unwrap();
}

/// Insert an active cart row and return its `CartId`.
fn seed_active_cart(conn: &Connection) -> CartId {
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, created_at, updated_at)
         VALUES ('loc-warehouse-1', 'Warehouse', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let cart = kasirmu_core::Cart::new(usd());
    let cart_id = cart.id();
    conn.execute(
        "INSERT INTO active_carts (id, cart_data, deduction_location_id, updated_at)
         VALUES (?1, ?2, 'loc-warehouse-1', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![cart_id.to_string(), serde_json::to_string(&cart).unwrap()],
    )
    .unwrap();
    cart_id
}

fn replay_session() -> kasirmu_core::session::SessionContext {
    kasirmu_core::session::SessionContext::new(
        "user-cashier".into(),
        "role-lite".into(),
        "tablet-terminal".into(),
        "store-replay".into(),
        "tablet-instance".into(),
        "store-pos".into(),
        None,
        0,
    )
}

/// Seed a sellable product (350 minor) with ample stock at the location
/// the door fixture's workspace instance binds to.
fn seed_stock(conn: &Connection, sku: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO inventory_locations (id, name, type)
         VALUES ('01926b3a-0000-7000-8000-000000000001', 'Default', 'store')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency, product_type)
         VALUES (?1, ?1, ?1, 350, 'USD', 'retail')",
        rusqlite::params![sku],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO stock_summary (item_id, location_id, qty)
         VALUES (?1, '01926b3a-0000-7000-8000-000000000001', 1000)",
        rusqlite::params![sku],
    )
    .unwrap();
}

/// AppState wired for the POS command doors: a process-only cashier in
/// the global DB, a signed provisioned baseline, and the catalog/stock
/// fixture in the session store DB the commands resolve.
fn pos_door_state(sku: &str) -> AppState {
    let global = fresh_conn();
    migrations::seed_provisioned_baseline(&global);
    seed_cashier_without_override_permission(&global, "user-cashier");
    let state = AppState::for_test_with_conn(global);
    {
        let conn = state.db_manager.open_store("store-replay").unwrap();
        let db = conn.lock().unwrap();
        seed_stock(&db, sku);
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary)
                 VALUES ('store-replay', 'Replay Store', 0);
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                 VALUES ('tablet-instance', 'store-pos', 'store-replay', 'Replay Tablet',
                         '01926b3a-0000-7000-8000-000000000001');",
        )
        .unwrap();
    }
    state
        .session_store
        .write()
        .unwrap()
        .insert("pos-tok".into(), replay_session());
    state
}

fn scoped_args(cart_id: CartId, attempt: Option<&str>) -> CompleteSaleScopedArgs {
    CompleteSaleScopedArgs {
        cart_id,
        payment_method: "cash".into(),
        tendered_minor: Some(700),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: None,
        service_charge_minor: None,
        promotion_ids: None,
        attempt_id: attempt.map(str::to_owned),
        tax_estimated: None,
        document_kind: None,
    }
}

fn shortfall_args(sku: &str, attempt: Option<&str>) -> CompleteSaleWithResolvedShortfallsArgs {
    CompleteSaleWithResolvedShortfallsArgs {
        cart_id: kasirmu_core::Cart::new(usd()).id(),
        payment_method: "cash".into(),
        tendered_minor: Some(700),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines: vec![CartLineData {
            sku: sku.into(),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        }],
        total_minor: 700,
        currency: "USD".into(),
        discount_percent: 0,
        discount_label: None,
        resolutions: vec![],
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: None,
        service_charge_minor: None,
        promotion_ids: None,
        attempt_id: attempt.map(str::to_owned),
    }
}

/// ADR #7: the scoped deduction-location lookup must authenticate, not
/// merely accept a token argument — the ambient twin that skipped the
/// session entirely is retired, so this door is the only one left.
#[tokio::test]
async fn get_cart_deduction_location_scoped_rejects_invalid_token() {
    use tauri::Manager as _;

    let conn = fresh_conn();
    let cart_id = seed_active_cart(&conn);
    let state = AppState::for_test_with_conn(conn);
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result =
        get_cart_deduction_location_scoped("never-minted-token".into(), cart_id, app.state()).await;
    assert!(
        matches!(result, Err(AppError::InvalidSession)),
        "an unauthenticated call must not reach the store, got: {result:?}",
    );
}

/// The tablet checkout door delegates to the bridge: one attempt id,
/// one sale, and the replay answers with the original receipt (COR-7).
#[tokio::test]
async fn complete_sale_on_tablet_replays_one_attempt() {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(pos_door_state("DOOR-COFFEE"))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let started = start_sale_scoped(
        "pos-tok".into(),
        StartSaleArgs {
            currency: "USD".into(),
        },
        app.state(),
    )
    .await
    .expect("cart starts");
    add_line_scoped(
        "pos-tok".into(),
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("DOOR-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
        app.state(),
    )
    .await
    .expect("line adds at catalog price");

    let first = complete_sale_scoped(
        "pos-tok".into(),
        scoped_args(started.cart_id, Some("att-door")),
        app.state(),
    )
    .await
    .expect("first settlement succeeds");
    let second = complete_sale_scoped(
        "pos-tok".into(),
        scoped_args(started.cart_id, Some("att-door")),
        app.state(),
    )
    .await
    .expect("a replay answers with a receipt, not an error");
    assert_eq!(
        first.sale_id, second.sale_id,
        "the second submit must return the FIRST sale id, not a new one"
    );
    assert_eq!(first.total.map(|t| t.minor_units), Some(700));
}

/// MOBILE-ADD-LINE-SKIPS-PRICE-OVERRIDE-01 at the door: a process-only
/// cashier adding below the catalog price needs SALES_OVERRIDE_PRICE.
#[tokio::test]
async fn add_line_below_catalog_price_needs_override_permission_on_tablet() {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(pos_door_state("DOOR-BELT"))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let started = start_sale_scoped(
        "pos-tok".into(),
        StartSaleArgs {
            currency: "USD".into(),
        },
        app.state(),
    )
    .await
    .expect("cart starts");
    let err = add_line_scoped(
        "pos-tok".into(),
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("DOOR-BELT"),
            qty: 1,
            unit_price_minor: 1,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
        app.state(),
    )
    .await
    .expect_err("a below-catalog add must need SALES_OVERRIDE_PRICE");
    match err {
        AppError::PermissionDenied(message) => assert!(
            message.contains("sales:override_price"),
            "the refusal must be the SALES_OVERRIDE_PRICE gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

async fn run_shortfall_door(
    state: AppState,
    args: CompleteSaleWithResolvedShortfallsArgs,
) -> Result<CompleteSaleResult, AppError> {
    use tauri::Manager as _;
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    complete_sale_with_resolved_shortfalls_scoped("pos-tok".into(), args, app.state()).await
}

#[tokio::test]
async fn shortfall_retry_below_catalog_price_needs_override_permission_on_tablet() {
    let mut args = shortfall_args("SF-GATE-PRICE", Some("att-sf-gate-price"));
    args.lines[0].unit_price_minor = 1;
    args.total_minor = 2;
    let err = run_shortfall_door(pos_door_state("SF-GATE-PRICE"), args)
        .await
        .expect_err("a below-catalog shortfall line must need SALES_OVERRIDE_PRICE");
    match err {
        AppError::PermissionDenied(message) => assert!(
            message.contains("sales:override_price"),
            "the refusal must be the SALES_OVERRIDE_PRICE gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[tokio::test]
async fn shortfall_retry_discount_needs_discount_permission_on_tablet() {
    let mut args = shortfall_args("SF-GATE-DISC", Some("att-sf-gate-disc"));
    args.discount_percent = 50;
    let err = run_shortfall_door(pos_door_state("SF-GATE-DISC"), args)
        .await
        .expect_err("a nonzero shortfall discount must need SALES_DISCOUNT");
    match err {
        AppError::PermissionDenied(message) => assert!(
            message.contains("sales:discount"),
            "the refusal must be the SALES_DISCOUNT gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[tokio::test]
async fn shortfall_retry_at_catalog_price_without_discount_settles_on_tablet() {
    let args = shortfall_args("SF-GATE-LEGIT", Some("att-sf-gate-legit"));
    let settled = run_shortfall_door(pos_door_state("SF-GATE-LEGIT"), args)
        .await
        .expect("a catalog-price, undiscounted shortfall retry settles");
    assert_eq!(
        settled.total.map(|t| t.minor_units),
        Some(700),
        "the settled total is the catalog price times qty"
    );
}

//! Unit tests for the POS bridge module.
//!
//! Relocated from `apps/desktop-client/src/commands/pos_tests.rs`, since renamed to desktop-tauri (Wave D /
//! D-rel-1). The shell's `tauri::test` mock app is replaced by the headless
//! `TestBridge` harness ([`crate::testing`]) and every scoped command call
//! targets `kasirmu_bridge::pos` directly through a borrowed `BridgeCtx` — the
//! same delegation the landed desktop shims perform.

use super::*;

use crate::testing::seeded_row_loads;
use kasirmu_core::session::SessionContext;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_core::workspace_type::RESTAURANT_POS;

// ── Discount percent: the two doors must agree ──────────────────────

/// A `discount_percent` above 100 must be handled the SAME way at both
/// checkout doors.
///
/// `discount_percent` is an `i64` on the wire but `Percentage` holds a `u8`
/// capped at 100, so the narrowing needs a decision. The PREVIEW door
/// (`build_preview_cart`) clamps with `.min(100)`; the SHORTFALL CHECKOUT
/// door cast raw (`args.discount_percent as u8`), and `as` TRUNCATES: 300
/// becomes 44, 357 becomes 101, 256 becomes 0. So a caller sending 300 got
/// a preview computed at 100% and a sale charged at 44% — the operator
/// confirms one number and the customer is charged another.
///
/// 256 is the sharpest case: it truncates to 0, so the discount is silently
/// DROPPED. `Percentage::new` returns `None` for anything over 100 and the
/// deserializer REJECTS it with an error, so the truncating cast was the
/// only path that could turn an out-of-range value into a wrong-but-valid
/// one instead of a refusal.
#[test]
fn preview_and_shortfall_doors_treat_a_high_discount_percent_identically() {
    let line = PreviewLineArgs {
        sku: "SKU-1".into(),
        qty: 1,
        unit_price_minor: 10_000,
        unit_price_currency: "USD".into(),
    };

    // The value the preview door resolves for an out-of-range percentage.
    let preview_pct = build_preview_cart(std::slice::from_ref(&line), 300)
        .expect("preview builds")
        .discount_percent();
    assert_eq!(
        preview_pct, 100,
        "the preview door clamps an over-100 percentage to the maximum"
    );

    // The checkout door must resolve the SAME value. Asserted at the helper...
    assert_eq!(
        checkout_discount_percent(300),
        preview_pct,
        "the checkout door must not alter the percentage the preview showed"
    );
    assert_eq!(checkout_discount_percent(256), 100, "256 must not become 0");
    assert_eq!(checkout_discount_percent(0), 0);

    // ...and then in SOURCE, because the helper alone proves nothing: the
    // defect was a call site that bypassed the narrowing, and a behavioural
    // test of the helper passes against the broken checkout door. Verified by
    // restoring the raw cast and watching this file still pass without the
    // scan below. Every narrowing of `discount_percent` to the `u8` the
    // Percentage takes must therefore route through the one helper.
    // WHITESPACE-NORMALISED, and that is the whole difficulty. The first version
    // of this scan tested one LINE at a time, and a line-based scan can be
    // evaded by FORMATTING ALONE: with the cast written as
    //
    //     foundation::Percentage::new(
    //         (args.discount_percent) as u8,
    //     )
    //
    // no single line contains both `Percentage::new(` and `discount_percent as
    // u8`, so every predicate missed and the test passed with the truncating
    // cast restored - verified by doing exactly that and watching it go green.
    // EVERY FILE THAT CAN SPELL A DOOR IS SCANNED, and the two 2026-09-27
    // `pos.rs` splits are why. The first moved the clamp's definition and the
    // preview door into `pos/preview.rs`; the second moved the checkout half -
    // including the second door - into `pos/checkout.rs`. A scan of `pos.rs`
    // alone saw two occurrences and its own floor failed correctly. The
    // invariant is "both doors route through the one clamp", a property of the
    // `pos` MODULE, so the subject is every file that can spell a door - and
    // that set changed twice in one day, which is the argument for the floor
    // below rather than against it.
    let src = concat!(
        include_str!("pos.rs"),
        "\n",
        include_str!("pos/preview.rs"),
        "\n",
        include_str!("pos/checkout.rs"),
    );
    let flat: String = src.split_whitespace().collect::<Vec<_>>().join(" ");

    // A FLOOR, so this cannot pass by finding nothing. A source scan whose
    // subject disappears reads exactly like a clean sweep; that is the failure
    // mode `license_writer_literals_are_swept_from_license_rs_not_from_a_transcription`
    // guards against with its own `>= 5` assertion, and the same discipline is
    // owed here. The shared clamp is defined once and called at two doors, so
    // three occurrences is the floor a healthy tree must show. The re-export
    // line in `pos.rs` is the fourth, which is why the floor stays comfortable
    // across the split.
    let call_sites = flat.matches("checkout_discount_percent").count();
    assert!(
        call_sites >= 3,
        "expected the shared clamp to appear at least 3 times (definition + two doors) across pos.rs + pos/preview.rs, found {call_sites} - the scan is reading files that no longer spell it, so this test would pass vacuously"
    );

    // Every narrowing of the i64 wire field, in any formatting.
    for (needle, what) in [
        ("Percentage::new(discount_percent as u8)", "preview door"),
        (
            "Percentage::new(args.discount_percent as u8)",
            "shortfall checkout door",
        ),
        (
            "Percentage::new((args.discount_percent) as u8)",
            "shortfall checkout door",
        ),
        ("Percentage::new((discount_percent) as u8)", "preview door"),
    ] {
        assert!(
            !flat.contains(needle),
            "{what} narrows discount_percent without the shared clamp, so an over-100 value truncates instead of clamping: {needle}"
        );
    }

    // And the truncation trap itself, stated so a future edit cannot
    // reintroduce it by "simplifying" the clamp away.
    assert_eq!(300i64 as u8, 44, "as u8 truncates rather than clamps");
    assert_eq!(
        256i64 as u8, 0,
        "256 truncates to 0 - the discount vanishes"
    );
}
// -- The broken-seed leg for a PROPAGATING command (crate::testing, RULE at :217-221) --

/// The settlement commands this file drives do NOT project a fail-closed
/// entitlement when the seeded row will not verify: they carry
/// `verify_signature()?` straight out as an error, exactly the way
/// `terminals.rs:432` does. So this leg has no tier, no state and no
/// verdict to name - the settlement never happens, and every downstream
/// assertion about a written sale row, a stamped idempotency key or a deducted
/// stock quantity would describe a write that was refused. Since 19-09-26 the
/// seeded Free row verifies in BOTH profiles, so a healthy tree never enters
/// this leg and the downstream assertions run in both.
///
/// Existence is pinned FIRST: `seeded_row_loads() == false` collapses five
/// causes (lost row, load Err, public-key failure, the intended base64 reject,
/// a real RSA mismatch) and only one of them is this fixture.
async fn assert_signature_denial(
    bridge: &crate::testing::TestBridge,
    settled: Result<CompleteSaleResult, BridgeError>,
    stamped_tier: &str,
) {
    let ctx = bridge.ctx();
    let db = ctx.lock_global().await;
    let row = TenantSubscription::load(&db, "default")
        .expect("the tenant_subscription read must succeed")
        .expect("the seeded default row must EXIST: seeded_row_loads() == false is also the answer for a lost seed, and a fork must never read a broken migration as a profile difference");
    assert_eq!(
        row.tier.tier_key(),
        stamped_tier,
        "the tier this fixture inherits must be on the row the release arm reads"
    );
    assert_eq!(
        row.verify_signature().is_ok(),
        seeded_row_loads(),
        "the row this fixture settles against must be the row the fork predicate is about"
    );
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let err = match settled {
        Err(err) => err,
        Ok(_) => panic!(
            "this leg runs only where the seeded row does not verify, so the settlement must have been refused"
        ),
    };
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::InvalidSubscriptionSignature,
                ..
            }
        ),
        "the refusal must be the propagated signature error, not a looser failure: {err:?}"
    );
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

// ── DTO struct tests ─────────────────────────────────────────────

#[test]
fn set_cart_discount_args_debug() {
    let args = SetCartDiscountArgs {
        cart_id: CartId::new(),
        percent: 10,
        label: Some("Senior".into()),
        user_id: "user-1".into(),
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("Senior"));
    assert!(debug.contains("10"));
}

#[test]
fn start_sale_args_default_currency() {
    let json = r#"{}"#;
    let args: StartSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.currency, "");
}

#[test]
fn start_sale_result_debug() {
    let cart_id = CartId::new();
    let result = StartSaleResult {
        cart_id,
        deduction_location_id: None,
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("StartSaleResult"));
}

#[test]
fn add_line_args_fields() {
    let args = AddLineArgs {
        cart_id: CartId::new(),
        sku: Sku::new("COFFEE"),
        qty: 3,
        unit_price_minor: 350,
        unit_price_currency: None,
        course: None,
        modifiers_json: None,
        note: None,
    };
    assert_eq!(args.qty, 3);
    assert_eq!(args.unit_price_minor, 350);
    assert_eq!(args.sku.as_str(), "COFFEE");
}

// ── FRONTEND-03: line currency crosses the IPC boundary ─────────

#[test]
fn add_line_args_unit_price_currency_shape() {
    // camelCase wire shape: present → Some, absent → None (legacy callers).
    let with_cur: AddLineArgs = serde_json::from_str(
        r#"{"cartId":"11111111-1111-1111-1111-111111111111","sku":"BAGEL","qty":2,"unitPriceMinor":500,"unitPriceCurrency":"EUR"}"#,
    )
    .unwrap();
    assert_eq!(with_cur.unit_price_currency.as_deref(), Some("EUR"));
    let without_cur: AddLineArgs = serde_json::from_str(
        r#"{"cartId":"11111111-1111-1111-1111-111111111111","sku":"BAGEL","qty":2,"unitPriceMinor":500}"#,
    )
    .unwrap();
    assert_eq!(without_cur.unit_price_currency, None);
}

#[test]
fn line_unit_price_uses_wire_currency_over_cart_currency() {
    // FRONTEND-03: an EUR line against a USD cart must be BUILT in EUR so
    // Cart::add_line can reject it — previously the command re-stamped the
    // cart's currency and the mismatch check could never fire.
    let args = AddLineArgs {
        cart_id: CartId::new(),
        sku: Sku::new("IMPORT"),
        qty: 1,
        unit_price_minor: 500,
        unit_price_currency: Some("EUR".into()),
        course: None,
        modifiers_json: None,
        note: None,
    };
    let money = line_unit_price(&args, usd()).unwrap();
    assert_eq!(money.currency, "EUR".parse::<Currency>().unwrap());
    assert_eq!(money.minor_units, 500);
}

#[test]
fn line_unit_price_falls_back_to_cart_currency_when_absent() {
    let args = AddLineArgs {
        cart_id: CartId::new(),
        sku: Sku::new("COFFEE"),
        qty: 1,
        unit_price_minor: 350,
        unit_price_currency: None,
        course: None,
        modifiers_json: None,
        note: None,
    };
    let money = line_unit_price(&args, usd()).unwrap();
    assert_eq!(money.currency, usd());
}

#[test]
fn line_unit_price_rejects_invalid_currency() {
    let args = AddLineArgs {
        cart_id: CartId::new(),
        sku: Sku::new("COFFEE"),
        qty: 1,
        unit_price_minor: 350,
        unit_price_currency: Some("NOPE!".into()),
        course: None,
        modifiers_json: None,
        note: None,
    };
    let err = line_unit_price(&args, usd()).unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("currency"),
        "invalid currency must surface as a clear error, got: {err}"
    );
}

// ── FRONTEND-03 follow-up: shortfall line currency ─────────────

#[test]
fn cart_line_data_unit_price_currency_shape() {
    let with_cur: CartLineData = serde_json::from_str(
        r#"{"sku":"IMPORT","qty":2,"unitPriceMinor":500,"unitPriceCurrency":"EUR"}"#,
    )
    .unwrap();
    assert_eq!(with_cur.unit_price_currency.as_deref(), Some("EUR"));
    let without_cur: CartLineData =
        serde_json::from_str(r#"{"sku":"COFFEE","qty":1,"unitPriceMinor":350}"#).unwrap();
    assert_eq!(without_cur.unit_price_currency, None);
}

#[test]
fn shortfall_line_unit_price_uses_wire_currency_over_sale_currency() {
    let line_data = CartLineData {
        sku: "IMPORT".into(),
        qty: 1,
        unit_price_minor: 500,
        unit_price_currency: Some("EUR".into()),
        course: None,
        modifiers_json: None,
        note: None,
    };
    let money = shortfall_line_unit_price(&line_data, usd()).unwrap();
    assert_eq!(money.currency, "EUR".parse::<Currency>().unwrap());
    assert_eq!(money.minor_units, 500);
}

#[test]
fn shortfall_line_unit_price_falls_back_to_sale_currency_when_absent() {
    let line_data = CartLineData {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 350,
        unit_price_currency: None,
        course: None,
        modifiers_json: None,
        note: None,
    };
    let money = shortfall_line_unit_price(&line_data, usd()).unwrap();
    assert_eq!(money.currency, usd());
}

#[test]
fn shortfall_line_unit_price_rejects_invalid_currency() {
    let line_data = CartLineData {
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 350,
        unit_price_currency: Some("NOPE!".into()),
        course: None,
        modifiers_json: None,
        note: None,
    };
    let err = shortfall_line_unit_price(&line_data, usd()).unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("currency"),
        "invalid currency must surface as a clear error, got: {err}"
    );
}

#[test]
fn serial_number_arg_fields() {
    let arg = SerialNumberArg {
        sku: "LAPTOP".into(),
        serial: "SN12345".into(),
    };
    assert_eq!(arg.sku, "LAPTOP");
    assert_eq!(arg.serial, "SN12345");
}

#[test]
fn hold_cart_args_default_bill_type() {
    let json =
        r#"{"label":"Test","cartData":"{}","itemCount":1,"totalMinor":100,"currency":"USD"}"#;
    let args: HoldCartArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.bill_type, "hold");
}

#[test]
fn complete_sale_result_debug() {
    let result = CompleteSaleResult {
        sale_id: "sale-1".into(),
        total: Some(price(1000)),
        line_count: 2,
        receipt_number: None,
        statutory_number: None,
        stock_warnings: vec![],
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("sale-1"));
    assert!(debug.contains("1000"));
}

// ── Serde regression: all DTOs accept camelCase from JS ────────

#[test]
fn add_line_args_from_camel_case_json() {
    let json = r#"{"cartId":"11111111-1111-1111-1111-111111111111","sku":"BAGEL","qty":2,"unitPriceMinor":500}"#;
    let args: AddLineArgs = serde_json::from_str(json).unwrap();
    assert_eq!(
        args.cart_id.to_string(),
        "11111111-1111-1111-1111-111111111111"
    );
    assert_eq!(args.sku.as_str(), "BAGEL");
    assert_eq!(args.qty, 2);
    assert_eq!(args.unit_price_minor, 500);
}

#[test]
fn complete_sale_args_from_camel_case_json() {
    let json = r#"{"cartId":"22222222-2222-2222-2222-222222222222","paymentMethod":"cash","tenderedMinor":50000,"userId":"user-1"}"#;
    let args: CompleteSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(
        args.cart_id.to_string(),
        "22222222-2222-2222-2222-222222222222"
    );
    assert_eq!(args.payment_method, "cash");
    assert_eq!(args.tendered_minor, Some(50000));
    assert_eq!(args.user_id, "user-1");
}

#[test]
fn hold_cart_args_from_camel_case_json() {
    let json = r#"{"label":"Table 5","cartData":"{}","itemCount":3,"totalMinor":15000,"currency":"IDR","customerName":"Budi"}"#;
    let args: HoldCartArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.label, "Table 5");
    assert_eq!(args.item_count, 3);
    assert_eq!(args.total_minor, 15000);
    assert_eq!(args.currency, "IDR");
    assert_eq!(args.customer_name.as_deref(), Some("Budi"));
    assert_eq!(args.bill_type, "hold");
}

// ── Scoped command token rejection tests ───────────────────────

#[test]
fn pos_scoped_rejects_invalid_token() {
    let bridge = crate::testing::TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn complete_sale_scoped_rejects_invalid_token() {
    let bridge = crate::testing::TestBridge::new();
    let result = bridge.ctx().resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_sale_deducts_from_topology_warehouse_not_pos_location() {
    let store_id = "store-stock-route-e2e";
    let pos_instance_id = "pos-stock-route-e2e";
    let warehouse_instance_id = "warehouse-stock-route-e2e";
    let global = crate::testing::temp_conn();
    let runtime_key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}");
    let runtime_plan = serde_json::json!({
        "routes": [{
            "source_instance_id": pos_instance_id,
            "target_instance_id": warehouse_instance_id,
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing"
        }]
    });
    kasirmu_core::Settings::set(&global, &runtime_key, &runtime_plan.to_string()).unwrap();
    {
        let identity_store = Store::new(&global);
        identity_store.seed_default_roles().unwrap();
        global.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('stock-route-user', 'stock-route-user', 'hash', 'Stock Route User', 'role-owner', 1, '2026-08-09T00:00:00Z', '2026-08-09T00:00:00Z')",
            [],
        )
        .unwrap();
    }

    // The harness owns a file-backed per-store manager over a unique temp
    // directory (tempfile is not a bridge dependency), so the store DB is
    // seeded through the bridge's own manager — the same shape the shell's
    // `AppState::for_test_with_conn` + manager swap produced.
    let bridge = crate::testing::TestBridge::new().with_conn(global);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('store-stock-route-e2e', 'Stock Route E2E', 0);
             INSERT INTO inventory_locations (id, name, type) VALUES
                ('stock-route-pos-location', 'Stock Route POS', 'store'),
                ('stock-route-warehouse-location', 'Stock Route Warehouse', 'warehouse');
             INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                VALUES ('pos-stock-route-e2e', 'restaurant-pos', 'store-stock-route-e2e', 'Route POS', 'stock-route-pos-location');
             INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                VALUES ('warehouse-stock-route-e2e', 'warehouse', 'store-stock-route-e2e', 'Route Warehouse', 'stock-route-warehouse-location');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                VALUES ('stock-route-product', 'STOCK-ROUTE-COFFEE', 'Stock Route Coffee', 1000, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty)
                VALUES ('stock-route-product', 'stock-route-pos-location', 20),
                       ('stock-route-product', 'stock-route-warehouse-location', 20);",
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "stock-route-token".into(),
        SessionContext::new(
            "stock-route-user".into(),
            "role-owner".into(),
            "stock-route-terminal".into(),
            store_id.into(),
            pos_instance_id.into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );

    let started = start_sale_scoped(
        &bridge.ctx(),
        "stock-route-token",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "stock-route-token",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("STOCK-ROUTE-COFFEE"),
            qty: 3,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let completed = complete_sale_scoped(
        &bridge.ctx(),
        "stock-route-token",
        CompleteSaleScopedArgs {
            cart_id: started.cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(3000),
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
            // No attempt id: this fixture exercises the unguarded legacy path.
            attempt_id: None,
            // F2-6: no estimate claim — the note must stay NULL.
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the settlement below lands in both and
    // the stock quantities are asserted in both. This arm is reached only when
    // the row exists but does not verify - then the quantities never change,
    // and asserting them would be asserting that nothing happened rather than
    // that the route prefers the warehouse.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, completed, "free").await;
        return;
    }
    completed.unwrap();

    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    let pos_qty: i64 = db
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'stock-route-product' AND location_id = 'stock-route-pos-location'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let warehouse_qty: i64 = db
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'stock-route-product' AND location_id = 'stock-route-warehouse-location'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(pos_qty, 20, "POS stock must remain untouched by the route");
    assert_eq!(
        warehouse_qty, 17,
        "Warehouse stock must fund the completed sale"
    );
}

#[test]
fn runtime_plan_selects_stock_target_for_pos_source() {
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "pos-main",
            "target_instance_id": "warehouse-main",
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing"
        }]
    });
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["warehouse-main"]
    );
    assert_eq!(
        runtime_stock_target_instances(&plan, "other-pos"),
        [] as [std::string::String; 0]
    );
}

#[test]
fn runtime_plan_uses_retail_operation_route_for_warehouse_stock_target() {
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "pos-main",
            "target_instance_id": "warehouse-main",
            "from_port_id": "operation-out",
            "to_port_id": "operation-in",
            "relationship_type": "generic",
            "target_node_kind": "warehouse"
        }]
    });
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["warehouse-main"]
    );
}

#[test]
fn runtime_plan_does_not_treat_operation_feed_to_kds_as_stock() {
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": "restaurant-pos",
            "target_instance_id": "kds-main",
            "from_port_id": "operation-out",
            "to_port_id": "operation-in",
            "relationship_type": "generic",
            "target_node_kind": "workspace"
        }]
    });
    assert_eq!(
        runtime_stock_target_instances(&plan, "restaurant-pos"),
        [] as [std::string::String; 0]
    );
}

#[test]
fn runtime_plan_preserves_distinct_stock_targets_in_route_order() {
    let plan = serde_json::json!({
        "routes": [
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "warehouse-b",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            },
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "warehouse-a",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            },
            {
                "source_instance_id": "pos-main",
                "target_instance_id": "warehouse-b",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            }
        ]
    });
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["warehouse-b", "warehouse-a"]
    );
}

// ── Scoped command integration tests ─────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// The workspace `type_key` a fixture session carries when the test does not
/// care which terminal it is.
///
/// Deliberately NOT [`RESTAURANT_POS`]: a session's `type_key` now
/// decides whether the open-bill paths are reachable, so the default fixture
/// must not silently hold the restaurant terminal's extra rights. Tests that
/// need the restaurant terminal use [`scoped_bridge_typed`].
const DEFAULT_TEST_TYPE_KEY: &str = "pos";

fn scoped_bridge(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> crate::testing::TestBridge {
    scoped_bridge_typed(
        conn,
        token,
        user_id,
        role_id,
        store_id,
        DEFAULT_TEST_TYPE_KEY,
    )
}

/// As [`scoped_bridge`], but with an explicit workspace `type_key`, so a test can
/// place the session on a named terminal and assert what that terminal may and
/// may not do.
fn scoped_bridge_typed(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
    type_key: &str,
) -> crate::testing::TestBridge {
    let bridge = crate::testing::TestBridge::new().with_conn(conn);

    // The session below names `instance-1`, and the cart-start and settlement doors
    // resolve that id to decide WHERE to deduct from. Nothing seeded it, so this
    // helper handed every caller a session whose own workspace did not exist — the
    // tests passed only while those doors swallowed the resulting `NotFound` and
    // substituted the canonical default location. They now PROPAGATE it, so the
    // instance must exist wherever the session claims it.
    //
    // Seeded into the STORE db, not the global one: `start_sale_scoped` takes its
    // connection from `ctx.resolve_store(token)` (`pos/cart.rs:122`) and resolves the
    // location against THAT (`:158`), while `with_conn` above supplies the global
    // identity db. Seeding into the global connection is the obvious-looking mistake
    // here and it does not work — measured: the assertion still failed with the row
    // present in the wrong database.
    //
    // The store id is the one these tests pass as `store_id` (`"s1"`), matching how
    // `:1997` reaches the same DB. Seeded once in the shared helper rather than per
    // test, because the gap is a property of the helper, not of any single caller.
    //
    // `bound_location_id` is deliberately NULL: it FKs to `inventory_locations`
    // (`20260813_init.sql:996`), a different table from `location_id`'s `locations`.
    // NULL is also the honest shape — unbound takes the resolver's documented
    // multi-binding / tier-4 path, which is what these tests were actually exercising
    // before the fallback made the outcome unobservable.
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary)
                 VALUES ('scoped-store', 'Scoped Store', 0);
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name)
                 VALUES ('instance-1', 'store-pos', 'scoped-store', 'Scoped Instance');",
        )
        .expect("seed the workspace instance `scoped_bridge_typed` names");
    }

    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            type_key.into(),
            None,
            0,
        ),
    );
    bridge
}

// ── Session validation ────────────────────────────────────────

#[tokio::test]
async fn scoped_hold_cart_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = hold_cart_scoped(
        &bridge.ctx(),
        "bad-token",
        HoldCartArgs {
            label: "Test".into(),
            cart_data: "{}".into(),
            item_count: 1,
            total_minor: 500,
            currency: "USD".into(),
            bill_type: "regular".into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_list_held_carts_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = list_held_carts_scoped(&bridge.ctx(), "bad-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Owner hold_cart CRUD ─────────────────────────────────────────

#[tokio::test]
async fn owner_can_hold_cart() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = hold_cart_scoped(
        &bridge.ctx(),
        "tok",
        HoldCartArgs {
            label: "Table 5".into(),
            cart_data: r#"{"lines":[]}"#.into(),
            item_count: 2,
            total_minor: 1500,
            currency: "USD".into(),
            bill_type: "regular".into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await;
    assert!(result.is_ok(), "owner should hold a cart");
}

#[test]
fn hold_cart_args_deserializes_from_both_camel_and_snake_case() {
    let snake_json = r#"{
        "label": "T1",
        "cart_data": "{}",
        "item_count": 3,
        "total_minor": 45000,
        "currency": "IDR",
        "bill_type": "open_bill",
        "customer_name": "John",
        "deduction_location_id": "loc-1"
    }"#;
    let snake: HoldCartArgs =
        serde_json::from_str(snake_json).expect("snake_case should deserialize");
    assert_eq!(snake.label, "T1");
    assert_eq!(snake.cart_data, "{}");
    assert_eq!(snake.item_count, 3);
    assert_eq!(snake.total_minor, 45000);
    assert_eq!(snake.currency, "IDR");
    assert_eq!(snake.bill_type, "open_bill");
    assert_eq!(snake.customer_name.as_deref(), Some("John"));
    assert_eq!(snake.deduction_location_id.as_deref(), Some("loc-1"));

    let camel_json = r#"{
        "label": "T2",
        "cartData": "{}",
        "itemCount": 2,
        "totalMinor": 30000,
        "currency": "IDR",
        "billType": "hold",
        "customerName": null,
        "deductionLocationId": null
    }"#;
    let camel: HoldCartArgs =
        serde_json::from_str(camel_json).expect("camelCase should deserialize");
    assert_eq!(camel.label, "T2");
    assert_eq!(camel.cart_data, "{}");
    assert_eq!(camel.item_count, 2);
    assert_eq!(camel.total_minor, 30000);
    assert_eq!(camel.bill_type, "hold");
    assert_eq!(camel.customer_name, None);
    assert_eq!(camel.deduction_location_id, None);
}

#[tokio::test]
async fn owner_can_list_held_carts() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    // Hold two carts.
    for i in 0..2 {
        hold_cart_scoped(
            &bridge.ctx(),
            "tok",
            HoldCartArgs {
                label: format!("Table {i}"),
                cart_data: "{}".into(),
                item_count: 1,
                total_minor: 500,
                currency: "USD".into(),
                bill_type: "regular".into(),
                customer_name: None,
                deduction_location_id: None,
            },
        )
        .await
        .unwrap();
    }

    let carts = list_held_carts_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert_eq!(carts.len(), 2);
}

#[tokio::test]
async fn list_held_carts_empty_when_none() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let carts = list_held_carts_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert!(carts.is_empty());
}

// ── Owner open_bills ─────────────────────────────────────────────

/// A hold request, so each terminal test states only the `bill_type` it is about.
fn hold_args(bill_type: &str) -> HoldCartArgs {
    HoldCartArgs {
        label: "Table 5".into(),
        cart_data: r#"{"lines":[]}"#.into(),
        item_count: 1,
        total_minor: 500,
        currency: "USD".into(),
        bill_type: bill_type.into(),
        customer_name: None,
        deduction_location_id: None,
    }
}

#[tokio::test]
async fn owner_can_list_open_bills_empty() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge_typed(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        RESTAURANT_POS,
    );

    let bills = list_open_bills_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert!(bills.is_empty());
}

// ── Terminal identity: the open-bill paths are restaurant-only ───
//
// `bill_type` used to be written through exactly as the client sent it, which
// let a store-pos session create an open bill — reachable in practice through
// the shared `PaymentModal`, whose Open Bill tender was not workspace-gated.
// The checks below pin the value against the session's workspace type instead.

#[tokio::test]
async fn restaurant_pos_can_create_and_read_an_open_bill() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge_typed(
        conn,
        "tok",
        "user-owner",
        "role-owner",
        "s1",
        RESTAURANT_POS,
    );

    hold_cart_scoped(&bridge.ctx(), "tok", hold_args(BILL_TYPE_OPEN_BILL))
        .await
        .expect("the restaurant terminal owns the open bill");

    let bills = list_open_bills_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert_eq!(bills.len(), 1, "the open bill must read back");
}

#[tokio::test]
async fn store_pos_cannot_create_open_bill() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge_typed(conn, "tok", "user-owner", "role-owner", "s1", "store-pos");

    let err = hold_cart_scoped(&bridge.ctx(), "tok", hold_args(BILL_TYPE_OPEN_BILL))
        .await
        .expect_err("a store-pos session must not be able to create an open bill");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal must be fail-closed, got {err:?}"
    );
}

#[tokio::test]
async fn store_pos_can_still_hold_a_plain_cart() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge_typed(conn, "tok", "user-owner", "role-owner", "s1", "store-pos");

    hold_cart_scoped(&bridge.ctx(), "tok", hold_args("hold"))
        .await
        .expect("the enforcement must not remove the plain hold from any terminal");
}

// ── The open-bill gate is on EVERY held-cart command, and this is the check ──
//
// Rounds 302 and 303 closed three gaps in a row, each one a command that shipped
// without the workspace gate its siblings had. The module doc's own invariant listed only
// the gated commands — "gates creation AND listing" — which is what made the ungated
// ones look unremarkable. Prose drifted; it is now a table, and this pins the table.
//
// WHY A SOURCE SWEEP rather than more behavioural cases: the five commands each have
// their own gate test already. What none of them can assert is that a SIXTH command
// arriving tomorrow carries a gate at all — a behavioural test is written for commands
// that exist. This one reads the module and fails when a command has no gate.
//
// A FLOOR, so the sweep cannot pass by finding nothing: the two rounds that closed these
// gaps each ended with an ungated command present, and a scan whose subject vanished
// reads exactly like a clean tree. Five is the number of commands today; if the count
// drops the assertion below says so rather than quietly widening to zero.
#[test]
fn every_held_cart_command_carries_the_workspace_gate() {
    let src = include_str!("pos/hold_orders.rs");
    let flat: String = src.split_whitespace().collect::<Vec<_>>().join(" ");

    // The commands, paired with the gate each must spell. A command whose gate
    // expression changes must be updated here — which is the point: the pairing is
    // explicit and reviewable rather than implicit in prose.
    // ⚠️ SCOPED PER FUNCTION, and the first version was not — which a kill-test caught.
    //
    // The initial sweep searched the WHOLE FILE for each gate string. Removing `get`'s
    // gate therefore still passed, because `delete` spells the identical call and the
    // file-wide search found it. Verified by deleting the gate and watching this stay
    // green: a completeness check that cannot tell which function carries the gate is
    // exactly the vacuous guard the chapter above warns about.
    //
    // Each command's body is therefore sliced out by name and searched alone.
    let body_of = |name: &str| -> String {
        let start = match src.find(&format!("pub async fn {name}")) {
            Some(i) => i,
            None => return String::default(),
        };
        // The next `pub async fn` (or the helper, or EOF) ends this one. Sliced on the
        // declaration rather than on braces so a nested block cannot truncate it.
        let rest = &src[start + 1..];
        let end = rest
            .find("\npub async fn ")
            .or_else(|| rest.find("\nfn "))
            .unwrap_or(rest.len());
        rest[..end].split_whitespace().collect::<Vec<_>>().join(" ")
    };

    let commands: [(&str, &str); 5] = [
        (
            "hold_cart_scoped",
            "BILL_TYPE_OPEN_BILL && !is_restaurant_pos_workspace",
        ),
        (
            "list_held_carts_scoped",
            "is_restaurant_pos_workspace(&session) {",
        ),
        (
            "list_open_bills_scoped",
            "!is_restaurant_pos_workspace(&session) {",
        ),
        (
            "get_held_cart_scoped",
            "refuse_cross_vertical_open_bill(&store, &session, &id)?",
        ),
        (
            "delete_held_cart_scoped",
            "refuse_cross_vertical_open_bill(&store, &session, &id)?",
        ),
    ];

    for (cmd, gate) in commands {
        let body = body_of(cmd);
        assert!(
            !body.is_empty(),
            "{cmd} is no longer declared in the module — drop it from this list rather \
             than leaving a floor that measures nothing"
        );
        assert!(
            body.contains(gate),
            "{cmd} no longer carries its workspace gate ({gate}) IN ITS OWN BODY. An \
             open bill is a Restaurant POS concept: rounds 302 and 303 each found a \
             command that lost this and served (or DESTROYED) a retail session's access."
        );
    }

    // A FLOOR on the slice itself: five bodies must have been extracted, not one body
    // five times. Without this a slicing bug that returned the last match for every
    // name would pass everything above.
    let bodies: Vec<String> = commands.iter().map(|(c, _)| body_of(c)).collect();
    let distinct: std::collections::BTreeSet<&String> = bodies.iter().collect();
    assert_eq!(
        distinct.len(),
        commands.len(),
        "the per-command slices are not distinct, so one body is standing in for \
         several and the scoping above is not actually scoped"
    );

    // AND THE DENOMINATOR: count the scoped commands in the module and compare. A sixth
    // command cannot arrive ungraded, because it would raise this count above the list.
    // The workspace predicate itself now lives in
    // `modules_sales::pos_helpers` and is re-exported here, so the
    // denominator is the scoped commands alone: a sixth command
    // raises this count above the graded list.
    let declared = flat.matches("pub async fn ").count();
    assert_eq!(
        declared,
        commands.len(),
        "the module declares {declared} scoped command(s) but this list grades {}. \
         A new command needs its gate AND an entry above.",
        commands.len()
    );
}
// A store-pos session must not READ or DELETE a restaurant open bill by id.
//
// ⚠️ MEASURED BEFORE THE FIX (round 303), and the measurement is the reason:
//
//     PROBE get_ok=true leaked=Some("{\"secret\":true}") delete_ok=true restaurant_still_has_it=false
//
// `get_held_cart_scoped` and `delete_held_cart_scoped` both took an arbitrary id with
// only a permission check and no workspace gate, so a retail session could fetch the
// restaurant's open bill — cart_data and all — and then DELETE it. The last field is
// the one that matters: the restaurant's tab was gone.
//
// This is round 302's finding completed. That round gated the LIST so a store-pos
// session could no longer enumerate open bills; the BY-ID pair stayed open, and
// enumerating was never the requirement to reach them.
//
// The rule the UI already applies everywhere (the payment modal refuses the
// open_bill tender off a restaurant terminal, RetailPosScreen filters open bills out of
// its held-cart list) was therefore enforced on ONE layer and in THREE of five commands.
// These two are the remainder.
#[tokio::test]
async fn store_pos_cannot_read_or_delete_an_open_bill_by_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);

    let bridge = scoped_bridge_typed(
        conn,
        "tok-r",
        "user-owner",
        "role-owner",
        "s1",
        "restaurant-pos",
    );
    bridge.sessions().write().unwrap().insert(
        "tok-s".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    let id = hold_cart_scoped(
        &bridge.ctx(),
        "tok-r",
        HoldCartArgs {
            label: "Table 9".into(),
            cart_data: "{\"secret\":true}".into(),
            item_count: 1,
            total_minor: 500,
            currency: "USD".into(),
            bill_type: BILL_TYPE_OPEN_BILL.into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await
    .expect("restaurant may create an open bill");

    // GET: refused, not merely empty. An empty answer would read as "no such tab"
    // instead of "not yours", which is the distinction list_open_bills_scoped's doc
    // already makes for the list.
    let got = get_held_cart_scoped(&bridge.ctx(), "tok-s", id.id.clone()).await;
    assert!(
        matches!(got, Err(BridgeError::PermissionDenied(_))),
        "a store-pos session must not read a restaurant open bill by id; got {got:?}",
    );

    // DELETE: refused, and the tab SURVIVES. This is the half that destroys data.
    let del = delete_held_cart_scoped(&bridge.ctx(), "tok-s", id.id.clone()).await;
    assert!(
        matches!(del, Err(BridgeError::PermissionDenied(_))),
        "a store-pos session must not delete a restaurant open bill; got {del:?}",
    );
    let still = list_open_bills_scoped(&bridge.ctx(), "tok-r")
        .await
        .unwrap();
    assert!(
        still.iter().any(|c| c.id == id.id),
        "the restaurant's open bill must survive a refused delete",
    );

    // AND THE OVER-CORRECTION: the restaurant may still read and delete its OWN bill.
    // A gate that blocked everyone would break the feature it protects.
    let own = get_held_cart_scoped(&bridge.ctx(), "tok-r", id.id.clone()).await;
    assert!(
        matches!(own, Ok(Some(_))),
        "restaurant-pos must still read its own open bill",
    );
    delete_held_cart_scoped(&bridge.ctx(), "tok-r", id.id.clone())
        .await
        .expect("restaurant-pos must still delete its own open bill");
}
// A store-pos session must NOT be handed another vertical's open bill by the general
// held-cart list.
//
// ⚠️ MEASURED BEFORE THE FIX, and the measurement is why this case exists:
//
//     PROBE total=1 open_bills_visible=1 our_id_visible=true
//
// `list_held_carts_scoped` carried no workspace gate, and it returns
// `Store::list_held_carts()` — an UNFILTERED query over every held cart, including
// `open_bill` rows. So a store-pos session received the restaurant's open bill.
//
// The two commands that LOOK like the boundary were both gated: `hold_cart_scoped`
// refuses to CREATE an open bill off a restaurant terminal, and `list_open_bills_scoped`
// refuses to LIST them. The general list sits between them and had neither — the same
// shape this session kept finding elsewhere: enforcement at two doors, absent at the third.
//
// WHAT MADE IT INVISIBLE: the retail screen filters the rows itself
// (the retail POS screen: `carts.filter((c) => c.bill_type === 'hold')`). A front-end
// filter is not an authorization boundary — it is a UI convenience that any other caller
// of the same command (a new screen, a script, a future shell) inherits none of.
#[tokio::test]
async fn store_pos_does_not_see_open_bills_in_the_general_list() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);

    // ONE bridge, TWO sessions differing only in type_key — the field the gate reads.
    let bridge = scoped_bridge_typed(
        conn,
        "tok-r",
        "user-owner",
        "role-owner",
        "s1",
        "restaurant-pos",
    );
    bridge.sessions().write().unwrap().insert(
        "tok-s".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    let id = hold_cart_scoped(
        &bridge.ctx(),
        "tok-r",
        HoldCartArgs {
            label: "Table 9".into(),
            cart_data: "{}".into(),
            item_count: 1,
            total_minor: 500,
            currency: "USD".into(),
            bill_type: BILL_TYPE_OPEN_BILL.into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await
    .expect("restaurant may create an open bill");

    let carts = list_held_carts_scoped(&bridge.ctx(), "tok-s")
        .await
        .unwrap();
    assert!(
        !carts.iter().any(|c| c.bill_type == "open_bill"),
        "a store-pos session received an open bill from the general held-cart list",
    );

    // AND THE OVER-CORRECTION: a plain hold must still reach it. A fix that hid every
    // row would break retail's own held carts, which is the capability this gate is
    // protecting rather than removing.
    hold_cart_scoped(
        &bridge.ctx(),
        "tok-s",
        HoldCartArgs {
            label: "Counter hold".into(),
            cart_data: "{}".into(),
            item_count: 1,
            total_minor: 250,
            currency: "USD".into(),
            bill_type: "hold".into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await
    .expect("store-pos may hold a plain cart");

    let after = list_held_carts_scoped(&bridge.ctx(), "tok-s")
        .await
        .unwrap();
    assert!(
        after.iter().any(|c| c.label == "Counter hold"),
        "the general list must still serve a store-pos session its own holds",
    );
    let _ = id;
}

#[tokio::test]
async fn store_pos_cannot_list_open_bills() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge_typed(conn, "tok", "user-owner", "role-owner", "s1", "store-pos");

    let err = list_open_bills_scoped(&bridge.ctx(), "tok")
        .await
        .expect_err("a store-pos session must not be able to list open bills");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal must be fail-closed, got {err:?}"
    );
}

// ── Permission matrix: staff (has SALES_PROCESS) ─────────────────

#[tokio::test]
async fn staff_can_hold_cart() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = hold_cart_scoped(
        &bridge.ctx(),
        "tok",
        HoldCartArgs {
            label: "Staff hold".into(),
            cart_data: "{}".into(),
            item_count: 1,
            total_minor: 500,
            currency: "USD".into(),
            bill_type: "regular".into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await;
    assert!(result.is_ok(), "staff has SALES_PROCESS permission");
}

#[tokio::test]
async fn staff_can_list_held_carts() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = list_held_carts_scoped(&bridge.ctx(), "tok").await;
    assert!(result.is_ok(), "staff has SALES_PROCESS permission");
    assert!(result.unwrap().is_empty());
}

// ── COR-7: attempt id to per-split idempotency keys ────────────────

fn tender_split(method: &str, amount_minor: i64) -> PaymentSplitArg {
    PaymentSplitArg {
        method: method.into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }
}

#[test]
fn attempt_keys_are_indexed_per_split() {
    // One key shared by every split would make a two-tender sale collide with
    // itself on its own second row and reject a legitimate sale. The index is
    // the whole point of the format.
    let mut splits = vec![tender_split("cash", 400), tender_split("card", 300)];
    stamp_attempt_split_keys(Some("att-1"), &mut splits);
    let keys: Vec<Option<&str>> = splits
        .iter()
        .map(|s| s.idempotency_key.as_deref())
        .collect();
    assert_eq!(keys, vec![Some("att-1:0"), Some("att-1:1")]);
}

#[test]
fn attempt_keys_are_deterministic_across_retries() {
    // A replay has to reproduce the same keys, or the UNIQUE index cannot
    // recognise it as the same attempt and the guard never fires.
    let mut first = vec![tender_split("cash", 700)];
    let mut second = vec![tender_split("cash", 700)];
    stamp_attempt_split_keys(Some("att-1"), &mut first);
    stamp_attempt_split_keys(Some("att-1"), &mut second);
    assert_eq!(first[0].idempotency_key, second[0].idempotency_key);
}

#[test]
fn no_attempt_id_leaves_the_sale_unguarded() {
    // Legacy callers and CLI imports keep working unchanged; they simply get
    // no replay protection rather than a half-applied one.
    let mut splits = vec![tender_split("cash", 700)];
    stamp_attempt_split_keys(None, &mut splits);
    assert_eq!(splits[0].idempotency_key, None);
}

// ── COR-7: a replayed key must never match a different basket ──────

/// Settle one cart through `complete_sale_scoped` with a cash tender.
///
/// Every field except cart and attempt id is the neutral default, so the
/// test's two settlements differ ONLY in basket and (deliberately) not in
/// the attempt id.
async fn settle_replay_cart(
    bridge: &crate::testing::TestBridge,
    token: &str,
    cart_id: CartId,
    attempt: Option<&str>,
) -> Result<CompleteSaleResult, BridgeError> {
    complete_sale_scoped(
        &bridge.ctx(),
        token,
        CompleteSaleScopedArgs {
            cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(5000),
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
        },
    )
    .await
}

/// The tender-currency triple reaches `complete_sale_scoped` straight from the
/// caller (the UI's conversion), and until `d779e6f18` the bridge door wrote it
/// into the sale unchecked. This leg pins the gate at the DOOR the shells use,
/// not only at `create_sale`: an inconsistent base total is refused, and a
/// coherent one at a 1:1 rate — an EUR base of 3.50 against a USD 3.50 sale —
/// still settles.
#[tokio::test]
async fn a_foreign_tender_base_total_must_match_its_rate_at_the_bridge_door() {
    let bridge = replay_guard_bridge();
    let cart_id = bridge_cart_350(&bridge).await;

    let refused = bridge_settle_350(&bridge, cart_id, 1).await;
    let message = format!(
        "{}",
        refused.expect_err("an inconsistent base total must be refused at the door")
    );
    assert!(
        message.contains("base_total_minor"),
        "the refusal must name the field: got {message}"
    );

    let cart_id = bridge_cart_350(&bridge).await;
    let coherent = bridge_settle_350(&bridge, cart_id, 350).await;
    assert!(
        coherent.is_ok(),
        "a coherent 1:1 conversion must still settle: got {coherent:?}"
    );
}

/// One 3.50 item in a fresh cart, settled by [`bridge_settle_350`].
async fn bridge_cart_350(bridge: &crate::testing::TestBridge) -> CartId {
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    started.cart_id
}

async fn bridge_settle_350(
    bridge: &crate::testing::TestBridge,
    cart_id: CartId,
    base_total: i64,
) -> Result<CompleteSaleResult, BridgeError> {
    complete_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        CompleteSaleScopedArgs {
            cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(350),
            customer_id: None,
            payment_splits: None,
            customer_name: None,
            serial_numbers: None,
            base_currency: Some("EUR".into()),
            base_total_minor: Some(base_total),
            tender_rate_millionths: Some(1_000_000),
            tip_minor: None,
            service_charge_minor: None,
            promotion_ids: None,
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
}

/// The tender ledger, pinned: one payments row per tender, and the row carries
/// the TRADE allocated to it — never the cash tendered. A 3.50 cash sale handed
/// a 50.00 note must record 3.50, or the shift report (which sums
/// `payments.amount_minor`, `crates/kasirmu-core/src/db/shifts.rs:239-262`) adds
/// the customer's change to the drawer expectation and flags the cashier short
/// by exactly that change.
#[tokio::test]
async fn a_single_cash_tender_records_its_trade_not_the_note_handed_over() {
    let bridge = replay_guard_bridge();
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let sale = settle_replay_cart(&bridge, "replay-tok", started.cart_id, None)
        .await
        .unwrap();

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let rows: Vec<(String, i64)> = db
        .prepare("SELECT method, amount_minor FROM payments WHERE sale_id = ?1")
        .unwrap()
        .query_map(rusqlite::params![sale.sale_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        vec![("cash".to_string(), 350)],
        "one tender, the trade, not the 5000 note"
    );
}

/// A split sale with two tenders writes two rows and their sum IS the sale
/// total — the property `validate_payment_splits_cover_total` checks below the
/// total (over-tender is legal and is change), and the one the reprint path will
/// one day read back.
#[tokio::test]
async fn a_split_tender_records_one_payment_row_per_method() {
    let bridge = replay_guard_bridge();
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let sale = complete_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        CompleteSaleScopedArgs {
            cart_id: started.cart_id,
            payment_method: "cash".into(),
            tendered_minor: None,
            customer_id: None,
            payment_splits: Some(vec![
                kasirmu_core::PaymentSplitArg {
                    method: "cash".into(),
                    amount_minor: 200,
                    gateway_reference: None,
                    gateway_status: None,
                    gateway_response: None,
                    idempotency_key: None,
                },
                kasirmu_core::PaymentSplitArg {
                    method: "card".into(),
                    amount_minor: 150,
                    gateway_reference: None,
                    gateway_status: None,
                    gateway_response: None,
                    idempotency_key: None,
                },
            ]),
            customer_name: None,
            serial_numbers: None,
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            promotion_ids: None,
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
    .unwrap();

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let mut rows: Vec<(String, i64)> = db
        .prepare(
            "SELECT method, amount_minor FROM payments WHERE sale_id = ?1 ORDER BY amount_minor",
        )
        .unwrap()
        .query_map(rusqlite::params![sale.sale_id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    rows.sort();
    assert_eq!(
        rows,
        vec![("card".to_string(), 150), ("cash".to_string(), 200)],
        "every tender keeps its own row and its own amount"
    );
    // ADR-73 D1/D4: the header column carries the MARKER for a split sale, not the
    // raw `payment_method` arg — the bridge stamps `PaymentKind::Split`'s canonical
    // word, and the breakdown groups on it (a `cash`/`card` header would file the
    // sale under one rail it only partially used).
    let stored_header: String = db
        .query_row(
            "SELECT COALESCE(payment_method, '') FROM sales WHERE id = ?1",
            rusqlite::params![sale.sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored_header, "split",
        "a split sale's header is the marker, not the first tender's rail"
    );
    // ADR-73 D2/D4: the payment-mix breakdown decomposes the marker per rail
    // — the same rows the tablet parity test asserts for its split sale.
    Store::new(&db).finalize_sale(&sale.sale_id).unwrap();
    let rows = Store::new(&db)
        .payment_method_breakdown("2000-01-01", "2099-12-31")
        .unwrap();
    assert!(
        rows.iter().all(|r| r.payment_method != "split"),
        "the breakdown has no split segment: {rows:?}"
    );
    let by = |m: &str| rows.iter().find(|r| r.payment_method == m).unwrap();
    assert_eq!(by("cash").total_minor, 200);
    assert_eq!(by("card").total_minor, 150);
}

/// ADR-73 D1 on the bridge's shortfall-retry door: it stamped the raw
/// `payment_method` arg even with splits present, so a split sale settled
/// after a stock resolution filed under one rail — the tablet defect, on
/// the desktop.
#[tokio::test]
async fn a_bridge_shortfall_split_sale_stamps_the_split_marker() {
    let bridge = replay_guard_bridge();
    let settled = complete_sale_with_resolved_shortfalls_scoped(
        &bridge.ctx(),
        "replay-tok",
        CompleteSaleWithResolvedShortfallsArgs {
            cart_id: CartId::new(),
            payment_method: "cash".into(),
            tendered_minor: Some(700),
            customer_id: None,
            payment_splits: Some(vec![
                kasirmu_core::PaymentSplitArg {
                    method: "cash".into(),
                    amount_minor: 400,
                    gateway_reference: None,
                    gateway_status: None,
                    gateway_response: None,
                    idempotency_key: None,
                },
                kasirmu_core::PaymentSplitArg {
                    method: "card".into(),
                    amount_minor: 300,
                    gateway_reference: None,
                    gateway_status: None,
                    gateway_response: None,
                    idempotency_key: None,
                },
            ]),
            customer_name: None,
            serial_numbers: None,
            lines: vec![CartLineData {
                sku: "REPLAY-COFFEE".into(),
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
            promotion_ids: None,
            resolutions: vec![],
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            attempt_id: Some("att-bridge-sf-split".into()),
        },
    )
    .await
    .unwrap();
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let header: String = db
        .query_row(
            "SELECT COALESCE(payment_method, '') FROM sales WHERE id = ?1",
            rusqlite::params![settled.sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(header, "split", "the retry door stamps the marker too");
}

#[tokio::test]
async fn stale_attempt_id_on_a_different_cart_settles_a_new_sale() {
    // settle with att-x, void it, settle a DIFFERENT cart with att-x.
    // void_pending_sale never touches payments, so `{att-x}:0` keeps
    // resolving to the voided sale forever. Key equality alone is not proof
    // of the same basket: the second cart still exists, so the matched sale
    // cannot be this basket. The guard must refuse the replay and settle a
    // NEW sale instead of handing back the old receipt.
    let store_id = "store-replay-guard";
    let global = crate::testing::temp_conn();
    {
        let identity_store = Store::new(&global);
        identity_store.seed_default_roles().unwrap();
        global
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                 VALUES ('replay-user', 'replay-user', 'hash', 'Replay User', 'role-owner', 1, '2026-08-09T00:00:00Z', '2026-08-09T00:00:00Z')",
                [],
            )
            .unwrap();
    }
    let bridge = crate::testing::TestBridge::new().with_conn(global);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            // `replay-instance` MUST exist: the session installed below names it,
            // and the settle door resolves it to decide WHERE to deduct from.
            // Nothing seeded it before because the door used to FALL BACK to the
            // canonical default location on the resulting `NotFound`; it now
            // PROPAGATES that error, as the four bridge callers have always done,
            // so the fixture must provision the instance its own session claims.
            // `location_id` must name a row that EXISTS in this store DB's
            // `locations`: the baseline seeder creates the literal `'default'`
            // (`crates/kasirmu-core/src/migrations.rs:680`), not the canonical inventory UUID. And
            // `bound_location_id` is left NULL deliberately — it FKs to
            // `inventory_locations` (`20260813_init.sql:996`), which this store DB
            // does not seed, so naming one here fails the insert. NULL is also the
            // honest shape for this fixture: with no single binding the resolver
            // takes its documented multi-binding / tier-4 path, which is what the
            // test is exercising (`resolve_primary_location` filters on
            // `.filter(|b| !b.is_empty())`, so NULL and empty behave alike).
            // Three rows, in FK order, mirroring the working fixture above
            // (`:496-503`): a store DB carries no `locations` row of its own, so
            // the fixture must create the location it binds to. `bound_location_id`
            // FKs to `inventory_locations` (`20260813_init.sql:996`) and
            // `location_id` FKs to `locations` — different tables, hence two rows.
            // The stock below must sit at the SAME location the instance binds to,
            // or the door sees an empty primary and reports a shortfall that the
            // fixture never intended (measured: `primaryQtyAvailable: 0` while the
            // rows sat at the canonical UUID). Before this change the door fell back
            // to the canonical default location on the missing instance, which is
            // why the mismatch was invisible.
            "INSERT OR IGNORE INTO locations (id, name, is_primary)
                 VALUES ('replay-store', 'Replay Store', 0);
             INSERT OR IGNORE INTO inventory_locations (id, name, type)
                 VALUES ('replay-location', 'Replay Location', 'store');
             INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                 VALUES ('replay-instance', 'restaurant-pos', 'replay-store', 'Replay POS',
                         'replay-location');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                 VALUES ('replay-product', 'REPLAY-COFFEE', 'Replay Coffee', 350, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty)
                 VALUES ('replay-product', 'replay-location', 100);",
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "replay-tok".into(),
        SessionContext::new(
            "replay-user".into(),
            "role-owner".into(),
            "replay-terminal".into(),
            store_id.into(),
            "replay-instance".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );

    // ── Attempt 1: basket 1 settles under att-x ───────────────────
    let started1 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started1.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the sale below is written in both and
    // the replay-guard story is asserted in both. This arm is reached only when
    // the row exists but does not verify - then there is no sale row, no
    // idempotency key and no replay to talk about.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, first, "free").await;
        return;
    }
    let first = first.unwrap();

    // Void it: the sale row flips to void, but the payment row keeps
    // `{att-x}:0` — a replayed key stays valid forever by design.
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        Store::new(&db).void_pending_sale(&first.sale_id).unwrap();
    }

    // ── Attempt 2: a DIFFERENT basket, same stale att-x ───────────
    let started2 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started2.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let second = settle_replay_cart(&bridge, "replay-tok", started2.cart_id, Some("att-x"))
        .await
        .unwrap();

    assert_ne!(
        second.sale_id, first.sale_id,
        "a replayed key must never hand basket 1's receipt to basket 2 — the guard must refuse it and settle a NEW sale"
    );

    // The re-key happened: the stale prefix still owns exactly one payment
    // row (the voided sale's). Had the guard stamped att-x again, the UNIQUE
    // index would have rejected the second settlement outright.
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        let stale_keyed: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM payments WHERE idempotency_key LIKE 'att-x%'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // Two rows now share the attempt prefix: the voided sale's own
        // `{att-x}:0`, plus the deterministic re-key the guard stamped for
        // the new basket (`{att-x}:rekey:{cart}:0`) so a retry of this
        // submission finds ITS OWN receipt instead of the voided one.
        assert_eq!(
            stale_keyed, 2,
            "the voided sale keeps its key and the deterministic re-key adds one under the same prefix"
        );
        let second_keyed: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM payments WHERE sale_id = ?1 AND idempotency_key IS NOT NULL",
                rusqlite::params![second.sale_id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            second_keyed, 1,
            "the new sale must carry its own fresh idempotency key"
        );
    }
}

/// Bridge + store seeded for the replay-guard end-to-end tests: one sellable
/// product with ample stock and an owner session on token `replay-tok`.
fn replay_guard_bridge() -> crate::testing::TestBridge {
    let store_id = "store-replay-guard";
    let global = crate::testing::temp_conn();
    {
        let identity_store = Store::new(&global);
        identity_store.seed_default_roles().unwrap();
        global
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                 VALUES ('replay-user', 'replay-user', 'hash', 'Replay User', 'role-owner', 1, '2026-08-09T00:00:00Z', '2026-08-09T00:00:00Z')",
                [],
            )
            .unwrap();
    }
    let bridge = crate::testing::TestBridge::new().with_conn(global);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            // `replay-instance` MUST exist: the session installed below names it,
            // and the settle door resolves it to decide WHERE to deduct from.
            // Nothing seeded it before because the door used to FALL BACK to the
            // canonical default location on the resulting `NotFound`; it now
            // PROPAGATES that error, as the four bridge callers have always done,
            // so the fixture must provision the instance its own session claims.
            // `location_id` must name a row that EXISTS in this store DB's
            // `locations`: the baseline seeder creates the literal `'default'`
            // (`crates/kasirmu-core/src/migrations.rs:680`), not the canonical inventory UUID. And
            // `bound_location_id` is left NULL deliberately — it FKs to
            // `inventory_locations` (`20260813_init.sql:996`), which this store DB
            // does not seed, so naming one here fails the insert. NULL is also the
            // honest shape for this fixture: with no single binding the resolver
            // takes its documented multi-binding / tier-4 path, which is what the
            // test is exercising (`resolve_primary_location` filters on
            // `.filter(|b| !b.is_empty())`, so NULL and empty behave alike).
            // Three rows, in FK order, mirroring the working fixture above
            // (`:496-503`): a store DB carries no `locations` row of its own, so
            // the fixture must create the location it binds to. `bound_location_id`
            // FKs to `inventory_locations` (`20260813_init.sql:996`) and
            // `location_id` FKs to `locations` — different tables, hence two rows.
            // The stock below must sit at the SAME location the instance binds to,
            // or the door sees an empty primary and reports a shortfall that the
            // fixture never intended (measured: `primaryQtyAvailable: 0` while the
            // rows sat at the canonical UUID). Before this change the door fell back
            // to the canonical default location on the missing instance, which is
            // why the mismatch was invisible.
            "INSERT OR IGNORE INTO locations (id, name, is_primary)
                 VALUES ('replay-store', 'Replay Store', 0);
             INSERT OR IGNORE INTO inventory_locations (id, name, type)
                 VALUES ('replay-location', 'Replay Location', 'store');
             INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                 VALUES ('replay-instance', 'restaurant-pos', 'replay-store', 'Replay POS',
                         'replay-location');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                 VALUES ('replay-product', 'REPLAY-COFFEE', 'Replay Coffee', 350, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty)
                 VALUES ('replay-product', 'replay-location', 100);",
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "replay-tok".into(),
        SessionContext::new(
            "replay-user".into(),
            "role-owner".into(),
            "replay-terminal".into(),
            store_id.into(),
            "replay-instance".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    bridge
}

/// Void `sale_id` the way the finalize-failure path does, leaving its
/// payment rows (and their attempt keys) untouched.
fn void_replay_sale(bridge: &crate::testing::TestBridge, sale_id: &str) {
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    Store::new(&db).void_pending_sale(sale_id).unwrap();
}

#[tokio::test]
async fn replayed_attempt_answers_the_rekeyed_baskets_own_receipt() {
    // Foreign-receipt regression: attempt att-x is stale on basket 1, the
    // guard re-keys deterministically and basket 2's sale S2 commits, the
    // response is lost, the client retries att-x with basket 2's cart. The
    // retry must be answered with S2 — the receipt for the basket whose
    // payment is being retried — never with basket 1's older S1, whose base
    // key `{att-x}:0` still resolves.
    let bridge = replay_guard_bridge();
    let started1 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started1.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the sale below is written in both and
    // the replay-guard story is asserted in both. This arm is reached only when
    // the row exists but does not verify - then there is no sale row, no
    // idempotency key and no replay to talk about.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, first, "free").await;
        return;
    }
    let first = first.unwrap();
    void_replay_sale(&bridge, &first.sale_id);

    let started2 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started2.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let second = settle_replay_cart(&bridge, "replay-tok", started2.cart_id, Some("att-x"))
        .await
        .unwrap();
    assert_ne!(
        second.sale_id, first.sale_id,
        "fixture premise: basket 2 settled its own sale under the re-key"
    );

    // Response lost — the client retries the SAME attempt id and cart.
    let retried = settle_replay_cart(&bridge, "replay-tok", started2.cart_id, Some("att-x"))
        .await
        .unwrap();
    assert_eq!(
        retried.sale_id, second.sale_id,
        "the retry must be answered with the re-keyed basket's own receipt"
    );
    assert_ne!(
        retried.sale_id, first.sale_id,
        "basket 1's older sale must never be handed to basket 2's payment"
    );
}

#[tokio::test]
async fn voided_sale_does_not_satisfy_a_replay() {
    // Voided-receipt regression: settle S1 keyed att-x, void it, then replay
    // att-x against the same (now consumed) cart. The voided S1 took no
    // money and returned its stock, so it must never come back as a replayed
    // receipt — the guard refuses the replay and the submission falls
    // through to the cart lookup, which rejects the consumed cart.
    let bridge = replay_guard_bridge();
    let started1 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started1.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the sale below is written in both and
    // the replay-guard story is asserted in both. This arm is reached only when
    // the row exists but does not verify - then there is no sale row, no
    // idempotency key and no replay to talk about.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, first, "free").await;
        return;
    }
    let first = first.unwrap();
    void_replay_sale(&bridge, &first.sale_id);

    let replayed = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    assert!(
        replayed.is_err(),
        "a voided sale must never be handed back as a replayed receipt"
    );
}

/// Submit one shortfall resolution for a synthetic cart id — the shape the
/// StockShortfallDialog retry sends, cart id regenerated per submit.
async fn settle_shortfall_resolution(
    bridge: &crate::testing::TestBridge,
    token: &str,
    synthetic_cart_id: CartId,
    attempt: Option<&str>,
) -> CompleteSaleResult {
    complete_sale_with_resolved_shortfalls_scoped(
        &bridge.ctx(),
        token,
        CompleteSaleWithResolvedShortfallsArgs {
            cart_id: synthetic_cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(5000),
            customer_id: None,
            payment_splits: None,
            customer_name: None,
            serial_numbers: None,
            lines: vec![CartLineData {
                sku: "REPLAY-COFFEE".into(),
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
            promotion_ids: None,
            resolutions: vec![],
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            attempt_id: attempt.map(str::to_owned),
        },
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn shortfall_retries_with_a_stable_attempt_settle_one_sale() {
    // DOUBLE-COUNT reproduce: basket 1 settles under att-x and is voided
    // (the base key `{att-x}:0` stays live forever). The shortfall
    // resolution is then submitted TWICE one tick apart — same attempt id,
    // same basket contents, but the synthetic resolved-<timestamp> cart id
    // is regenerated per submit. Both submits must produce ONE sale: the
    // contents hash, not the per-submit cart id, anchors the re-key.
    let bridge = replay_guard_bridge();
    let started1 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started1.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the sale below is written in both and
    // the replay-guard story is asserted in both. This arm is reached only when
    // the row exists but does not verify - then there is no sale row, no
    // idempotency key and no replay to talk about.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, first, "free").await;
        return;
    }
    let first = first.unwrap();
    void_replay_sale(&bridge, &first.sale_id);

    let s1 = settle_shortfall_resolution(&bridge, "replay-tok", CartId::new(), Some("att-x")).await;
    let s2 = settle_shortfall_resolution(&bridge, "replay-tok", CartId::new(), Some("att-x")).await;
    assert_eq!(
        s2.sale_id, s1.sale_id,
        "the second shortfall submit must replay the first resolution's receipt — two sales here is the same basket's money counted twice"
    );
}

#[test]
fn unique_collision_that_resolves_to_nothing_propagates_unchanged() {
    // Absorption contract (ported with the helper from the tablet fork):
    // ONLY a Db UNIQUE violation on the stamped idempotency key whose
    // re-lookup resolves to a completed sale is converted.
    let conn = crate::testing::temp_conn();

    // a) Not a Core/Db error at all — passthrough, byte-identical.
    let out = replay_on_unique_collision(
        &conn,
        Some("att-z"),
        None,
        None,
        BridgeError::Invalid("boom".into()),
    );
    assert!(
        matches!(out, Err(BridgeError::Invalid(ref m)) if m == "boom"),
        "a non-Db error must not be absorbed"
    );

    // b) A UNIQUE violation on some other column — not the replay key.
    let err = BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::Db,
        message: "sqlite: UNIQUE constraint failed: payments.id".into(),
    };
    assert!(
        replay_on_unique_collision(&conn, Some("att-z"), None, None, err).is_err(),
        "a UNIQUE violation outside idempotency_key must not be absorbed"
    );

    // c) The replay-key UNIQUE whose re-lookup comes back Fresh: the
    // collided key belongs to something this attempt cannot name, so the
    // original error propagates rather than a stranger's receipt.
    let err = BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::Db,
        message: "sqlite: UNIQUE constraint failed: payments.idempotency_key".into(),
    };
    match replay_on_unique_collision(&conn, Some("no-such-attempt"), None, None, err) {
        Err(BridgeError::Core { message, .. }) => assert!(
            message.contains("idempotency_key"),
            "the ORIGINAL error must propagate unchanged, got: {message}"
        ),
        other => panic!("a Fresh re-lookup must propagate the original error, got {other:?}"),
    }
}

#[tokio::test]
async fn unique_collision_resolving_to_the_winner_returns_its_receipt() {
    // The cross-process loser, modelled at the conversion point: the
    // winner settled under att-collide, the loser's write hit the UNIQUE
    // index, and the conversion must hand back the winner's sale id.
    let bridge = replay_guard_bridge();
    let winner =
        settle_shortfall_resolution(&bridge, "replay-tok", CartId::new(), Some("att-collide"))
            .await;
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let err = BridgeError::Core {
        sub_kind: kasirmu_core::CoreErrorKind::Db,
        message: "sqlite: UNIQUE constraint failed: payments.idempotency_key".into(),
    };
    let receipt = replay_on_unique_collision(&db, Some("att-collide"), None, None, err)
        .expect("a lost idempotency race must return the winner's receipt");
    assert_eq!(
        receipt.sale_id, winner.sale_id,
        "the loser must return the FIRST sale id"
    );
}

#[tokio::test]
async fn attempt_id_reuse_across_carts_settles_each_basket_under_its_own_key() {
    // PINS the reuse-across-carts answer: a live base-key sale plus a fresh
    // cart SETTLES the new basket under its own basket-derived key — a hard
    // refusal here would make a legitimate sale impossible after a lost
    // response. Each basket's retry then finds its OWN receipt.
    let bridge = replay_guard_bridge();
    let started1 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started1.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the sale below is written in both and
    // the replay-guard story is asserted in both. This arm is reached only when
    // the row exists but does not verify - then there is no sale row, no
    // idempotency key and no replay to talk about.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, first, "free").await;
        return;
    }
    let first = first.unwrap();

    // Same attempt id, DIFFERENT cart: settles, never refuses.
    let started2 = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started2.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let second = settle_replay_cart(&bridge, "replay-tok", started2.cart_id, Some("att-x"))
        .await
        .unwrap();
    assert_ne!(
        second.sale_id, first.sale_id,
        "basket 2 must settle as its own sale, not replay basket 1's receipt"
    );

    // Basket 2's lost-response retry finds basket 2's receipt...
    let retried = settle_replay_cart(&bridge, "replay-tok", started2.cart_id, Some("att-x"))
        .await
        .unwrap();
    assert_eq!(
        retried.sale_id, second.sale_id,
        "the retry must be answered with basket 2's own receipt"
    );
    // ...and basket 1's genuine replay still answers with basket 1's sale.
    let replayed_first = settle_replay_cart(&bridge, "replay-tok", started1.cart_id, Some("att-x"))
        .await
        .unwrap();
    assert_eq!(
        replayed_first.sale_id, first.sale_id,
        "a genuine replay of basket 1 must keep answering with basket 1's sale"
    );
}

#[test]
fn attempt_ids_with_colons_are_rejected_and_rekey_stems_stay_disjoint() {
    // The ':' separator is reused inside client-supplied attempt ids, so a
    // crafted "a:rekey:b" would stamp a base key identical to another
    // attempt's re-key LOOKUP key and hand one basket the wrong receipt.
    // The door rejects them outright; the stem keeps the literal ":rekey:"
    // segment so the re-key namespace never overlaps the base-key namespace.
    assert_eq!(
        validated_attempt_id(Some("att-x")).unwrap().as_deref(),
        Some("att-x")
    );
    assert_eq!(
        validated_attempt_id(Some("  att-x  ")).unwrap().as_deref(),
        Some("att-x")
    );
    assert!(validated_attempt_id(None).unwrap().is_none());
    assert!(validated_attempt_id(Some("   ")).unwrap().is_none());
    assert!(
        validated_attempt_id(Some("a:rekey:b")).is_err(),
        "a colon lets a crafted attempt forge another attempt's re-key lookup key"
    );
    assert_ne!(
        rekey_stem("att-x", "cart:u1", 0),
        rekey_stem("att-x", "cart:u2", 0),
        "distinct baskets under one attempt must hash to distinct stems"
    );
    assert!(
        rekey_stem("att-x", "cart:u1", 3).contains(":rekey:"),
        "every re-key stem carries the re-key segment base keys can never have"
    );
}

#[tokio::test]
async fn whitespace_only_attempt_id_is_unguarded_like_the_tablet() {
    // Trim-parity pin: the tablet's normalized_attempt_id collapses
    // absent/empty/whitespace-only to UNGUARDED (NULL keys) — never a
    // guarded stem. The bridge validator must agree, or the two shells
    // disagree about what an empty attempt means.
    let bridge = replay_guard_bridge();
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "replay-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("REPLAY-COFFEE"),
            qty: 2,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let sale = settle_replay_cart(&bridge, "replay-tok", started.cart_id, Some("   ")).await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the settlement below reaches the
    // normalizer in both. This arm is reached only when the row exists but does
    // not verify - then it is refused before the normalizer is ever asked
    // whether a whitespace-only attempt id stamps NULL, a question that needs a
    // written payment row to be answerable.
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, sale, "free").await;
        return;
    }
    let sale = sale.unwrap();
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let keyed: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM payments WHERE sale_id = ?1 AND idempotency_key IS NOT NULL",
            rusqlite::params![sale.sale_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        keyed, 0,
        "a whitespace-only attempt id must stamp NULL keys, exactly like the tablet normalizer"
    );
}
// ── Tax scope at the command layer (tax-separation P1) ─────────────

fn single_line_cart() -> kasirmu_core::Cart {
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("COFFEE"),
        2,
        price(350),
    ))
    .unwrap();
    cart
}

#[test]
fn tax_scope_now_carries_the_location_and_a_date_the_resolver_accepts() {
    // The command layer owns the business date, so it owns getting the shape
    // right. A scope the core resolver rejects fails EVERY sale at this
    // location — loudly, which is the intended failure mode, but loudly at
    // checkout is still a broken checkout.
    let db = crate::testing::temp_conn();
    let store = Store::new(&db);
    let scope = tax_scope_now(&store, "loc-42");
    assert_eq!(
        scope.location_id, "loc-42",
        "the session's store id must pass through unchanged"
    );
    chrono::NaiveDate::parse_from_str(&scope.as_of, "%Y-%m-%d").unwrap_or_else(|e| {
        panic!(
            "as_of must be a bare business date the resolver parses, got {:?}: {e}",
            scope.as_of
        )
    });
}

#[test]
fn a_store_scoped_rate_wins_over_the_tenant_default_through_the_command_door() {
    // Core proves the resolver. This pins the exact call shape pos.rs uses —
    // tax_scope_now + compute_sale_tax_for_location + the settings rounding
    // mode — so a location with its own rate stops inheriting the tenant
    // default at the command layer, and does not leak it next door.
    let db = crate::testing::temp_conn();
    let store = Store::new(&db);
    db.execute(
        "INSERT INTO legal_entities (id, tenant_id, name) VALUES ('ent-1', 'default', 'Ent')",
        [],
    )
    .unwrap();
    for (id, name) in [("loc-here", "Here"), ("loc-there", "There")] {
        db.execute(
            "INSERT INTO locations (id, name, legal_entity_id) VALUES (?1, ?2, 'ent-1')",
            rusqlite::params![id, name],
        )
        .unwrap();
    }
    store
        .create_tax_rate("National VAT", 1000, true, false)
        .unwrap();
    db.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, is_active, location_id)
         VALUES ('r-here', 'Here VAT', 1100, 0, 0, 1, 'loc-here')",
        [],
    )
    .unwrap();
    let mode = kasirmu_core::Settings::get_tax_rounding_mode(&db).unwrap();

    let mut here = kasirmu_core::Sale::from_cart(&single_line_cart()).unwrap();
    store
        .compute_sale_tax_for_location(
            &mut here,
            &[],
            mode,
            Some(&tax_scope_now(&store, "loc-here")),
        )
        .unwrap();
    assert_eq!(here.lines[0].tax_rate_id.as_deref(), Some("r-here"));
    assert_eq!(here.tax_total.minor_units, 77, "11% of 700");

    let mut there = kasirmu_core::Sale::from_cart(&single_line_cart()).unwrap();
    store
        .compute_sale_tax_for_location(
            &mut there,
            &[],
            mode,
            Some(&tax_scope_now(&store, "loc-there")),
        )
        .unwrap();
    assert_eq!(
        there.tax_total.minor_units, 70,
        "the neighbouring branch keeps the tenant default"
    );

    // The regression this exists to catch: if a future edit drops the scope
    // argument, loc-here silently gets THIS number.
    let mut forgot = kasirmu_core::Sale::from_cart(&single_line_cart()).unwrap();
    store.compute_sale_tax(&mut forgot, &[], mode).unwrap();
    assert_eq!(forgot.tax_total.minor_units, 70);
}

#[test]
fn complete_sale_scoped_args_reject_unknown_keys_loudly() {
    // The hardening ported from the tablet shell (Phase 3.3 T4): the
    // shipped UI once sent `attemptId` and the DTO silently dropped it,
    // which made checkout look guarded while it was not. With
    // `deny_unknown_fields`, an unknown key fails deserialization instead
    // of vanishing — on every shell, since the DTO is shared.
    let json = r#"{"cartId":"00000000-0000-0000-0000-000000000001","paymentMethod":"cash","tenderedMinor":100,"typoField":1}"#;
    let err = serde_json::from_str::<CompleteSaleScopedArgs>(json).unwrap_err();
    assert!(
        err.to_string().contains("unknown field"),
        "expected unknown-field rejection, got: {err}"
    );
}

#[test]
fn complete_sale_scoped_args_accept_the_ui_wire() {
    // Positive pin: the exact key set PaymentModal sends (camelCase,
    // 15 fields) deserializes cleanly.
    let json = r#"{"cartId":"00000000-0000-0000-0000-000000000001","paymentMethod":"cash","tenderedMinor":100,
        "customerId":null,"paymentSplits":null,"customerName":null,
        "serialNumbers":null,"baseCurrency":null,"baseTotalMinor":null,
        "tenderRateMillionths":null,"tipMinor":null,"serviceChargeMinor":null,
        "promotionIds":null,"attemptId":"att-1","taxEstimated":false}"#;
    let args: CompleteSaleScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(
        args.cart_id.to_string(),
        "00000000-0000-0000-0000-000000000001"
    );
    assert_eq!(args.payment_method, "cash");
    assert_eq!(args.attempt_id.as_deref(), Some("att-1"));
    assert_eq!(args.tax_estimated, Some(false));
}

// ── Restaurant coursing: set_line_course_scoped ────────────────

#[tokio::test]
async fn set_line_course_assigns_and_clears_with_normalization() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let added = add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("STEAK"),
            qty: 1,
            unit_price_minor: 1500,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();

    set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: started.cart_id,
            line_id: added.line_id,
            course: Some("main".into()),
            coursing_status: None,
        },
    )
    .await
    .unwrap();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db_manager.open_store("s1").unwrap();
        let db = conn.lock().unwrap();
        let cart = Store::new(&db)
            .load_active_cart(&started.cart_id)
            .unwrap()
            .unwrap();
        assert_eq!(cart.lines()[0].course.as_deref(), Some("main"));
        assert_eq!(cart.lines()[0].coursing_status.as_deref(), Some("hold"));
    }

    // Explicit coursing status update (e.g. firing the course pre-checkout, ADR-68).
    set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: started.cart_id,
            line_id: added.line_id,
            course: Some("main".into()),
            coursing_status: Some("fired".into()),
        },
    )
    .await
    .unwrap();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db_manager.open_store("s1").unwrap();
        let db = conn.lock().unwrap();
        let cart = Store::new(&db)
            .load_active_cart(&started.cart_id)
            .unwrap()
            .unwrap();
        assert_eq!(cart.lines()[0].course.as_deref(), Some("main"));
        assert_eq!(cart.lines()[0].coursing_status.as_deref(), Some("fired"));
    }

    // Legacy "drinks" normalizes to "beverage" on the same path.
    set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: started.cart_id,
            line_id: added.line_id,
            course: Some("drinks".into()),
            coursing_status: None,
        },
    )
    .await
    .unwrap();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db_manager.open_store("s1").unwrap();
        let db = conn.lock().unwrap();
        let cart = Store::new(&db)
            .load_active_cart(&started.cart_id)
            .unwrap()
            .unwrap();
        assert_eq!(cart.lines()[0].course.as_deref(), Some("beverage"));
    }

    // Empty clears the assignment and drops coursing status.
    set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: started.cart_id,
            line_id: added.line_id,
            course: Some("".into()),
            coursing_status: None,
        },
    )
    .await
    .unwrap();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db_manager.open_store("s1").unwrap();
        let db = conn.lock().unwrap();
        let cart = Store::new(&db)
            .load_active_cart(&started.cart_id)
            .unwrap()
            .unwrap();
        assert_eq!(cart.lines()[0].course, None);
        assert_eq!(cart.lines()[0].coursing_status, None);
    }
}

#[tokio::test]
async fn set_line_course_rejects_unknown_cart_and_line() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let added = add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("STEAK"),
            qty: 1,
            unit_price_minor: 1500,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();

    let missing_cart = set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: CartId::new(),
            line_id: added.line_id,
            course: Some("main".into()),
            coursing_status: None,
        },
    )
    .await;
    assert!(matches!(missing_cart, Err(BridgeError::Invalid(_))));

    let missing_line = set_line_course_scoped(
        &bridge.ctx(),
        "tok",
        SetLineCourseArgs {
            cart_id: started.cart_id,
            line_id: LineId::new(),
            course: Some("main".into()),
            coursing_status: None,
        },
    )
    .await;
    assert!(matches!(missing_line, Err(BridgeError::Invalid(_))));
}

#[tokio::test]
async fn set_line_course_and_publish_course_fired_reject_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let set = set_line_course_scoped(
        &bridge.ctx(),
        "bad-token",
        SetLineCourseArgs {
            cart_id: CartId::new(),
            line_id: LineId::new(),
            course: Some("main".into()),
            coursing_status: None,
        },
    )
    .await;
    assert!(matches!(set, Err(BridgeError::InvalidSession)));

    let publish = publish_course_fired_scoped(
        &bridge.ctx(),
        "bad-token",
        PublishCourseFiredArgs {
            sale_id: "sale-1".into(),
            course_id: "main".into(),
            display_number: None,
            items: vec![],
        },
    )
    .await;
    assert!(matches!(publish, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn publish_course_fired_rejects_unknown_sale_and_empty_course() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let missing = publish_course_fired_scoped(
        &bridge.ctx(),
        "tok",
        PublishCourseFiredArgs {
            sale_id: "no-such-sale".into(),
            course_id: "main".into(),
            display_number: None,
            items: vec![],
        },
    )
    .await;
    assert!(matches!(missing, Err(BridgeError::Invalid(_))));

    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let sale_id = complete_sale_scoped(
        &bridge.ctx(),
        "tok",
        CompleteSaleScopedArgs {
            cart_id: started.cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(500),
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
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
    .map(|r| r.sale_id);
    // The settlement may still be refused (a missing or unverifiable signature
    // row) — the empty-course rejection below does not depend on which it was.
    let empty_args = PublishCourseFiredArgs {
        sale_id: sale_id.unwrap_or_else(|_| "no-such-sale".into()),
        course_id: "  ".into(),
        display_number: None,
        items: vec![],
    };
    let empty = publish_course_fired_scoped(&bridge.ctx(), "tok", empty_args).await;
    assert!(matches!(empty, Err(BridgeError::Invalid(_))));
}

// ── C13: a plugin discount clears the same gate as the manual path ──

/// G8.1: signing is required for non-bundled plugins; these unsigned
/// fixtures load only under the explicit dev-mode policy.
fn dev_plugin_manager(path: &std::path::Path) -> kasirmu_plugin::PluginManager {
    kasirmu_plugin::PluginManager::new_with_signing_policy(
        path,
        kasirmu_plugin::SigningPolicy::AllowUnsignedDevMode,
    )
    .unwrap()
}

/// Write a one-plugin directory whose script is `lua` and whose manifest
/// declares exactly `permissions`. Mirrors kasirmu-plugin's own fixture.
///
/// A discount a test wants the checkout to honour must be queued from inside a
/// sale-scope event (`oz.register_hook("sale.before_complete", "fn")`), NOT at load time:
/// since 59d9415e0 the manager opens a fresh queue scope when it evaluates the
/// legacy hook, so a load-time `oz.apply_discount` is deliberately discarded as
/// stale (kasirmu-plugin manager_tests::queued_discount_does_not_leak_across_sales).
/// A discount *hook* must also be granted `cart:write` — `apply_discount` only
/// consults plugins holding it (e14989ae7), which a `cart:read`-only fixture
/// never reaches.
fn plugin_dir(name: &str, lua: &str, permissions: &[&str]) -> tempfile::TempDir {
    // A `tempfile::TempDir` is the harness's contract here (`plugin_dir`
    // returns it and the three callers keep it alive across the plugin
    // manager), so `tempdir_with_prefix` is the drop-in: same type, same
    // auto-delete, but rooted under the writable `target/test-scratch`
    // instead of `C:\WINDOWS\TEMP` on this project's Windows machines.
    let dir = kasirmu_test_support::tempdir_with_prefix("kasirmu-bridge-plugin-");
    let plugin_dir = dir.path().join(name);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let perms = permissions
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        format!(
            "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [{perms}]\n"
        ),
    )
    .unwrap();
    std::fs::write(plugin_dir.join("script.lua"), lua).unwrap();
    // Approve exactly what the manifest declares: the operator grant gate (C2)
    // refuses a plugin whose permissions were never approved, and these tests
    // are about the checkout money boundary, not about the gate itself.
    std::fs::write(
        dir.path().join("plugin-grants.json"),
        format!("{{\"schema_version\":1,\"grants\":{{\"{name}\":[{perms}]}}}}"),
    )
    .unwrap();
    dir
}

/// Seed a role granting exactly `permissions` plus the user that holds it.
///
/// A bespoke role rather than a preset: the presets grant SALES_DISCOUNT to
/// every checkout role (Owner wildcard, Manager, Staff, Admin), so only a role
/// authored here can prove the plugin path is gated rather than merely
/// permissioned in practice.
fn seed_role_with_permissions(
    conn: &rusqlite::Connection,
    role_id: &str,
    user_id: &str,
    permissions: &[&str],
) {
    Store::new(conn).seed_default_roles().unwrap();
    let perms = permissions
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    conn.execute(
        "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES (?1, ?1, 'plugin-gate fixture', ?2, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![role_id, format!("[{perms}]")],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id],
    )
    .unwrap();
}

/// `bridge.ctx()` with a plugin manager installed — `TestBridge` has no
/// plugin setter (its headless default is `None`), and every `BridgeCtx`
/// field is public, so the context is rebuilt over the same borrows.
fn ctx_with_plugins<'a>(
    bridge: &'a crate::testing::TestBridge,
    plugins: &'a tokio::sync::Mutex<Option<kasirmu_plugin::PluginManager>>,
) -> BridgeCtx<'a> {
    BridgeCtx {
        plugins,
        ..bridge.ctx()
    }
}

/// Bridge + store for the plugin-discount gate: one sellable product and a
/// session on token `plugin-tok` holding `role_id`.
fn plugin_gate_bridge(
    role_id: &str,
    user_id: &str,
    permissions: &[&str],
) -> crate::testing::TestBridge {
    let store_id = "store-plugin-gate";
    let global = crate::testing::temp_conn();
    seed_role_with_permissions(&global, role_id, user_id, permissions);
    let bridge = crate::testing::TestBridge::new().with_conn(global);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            // The session below names `plugin-instance`, which the cart-start door
            // resolves to choose the deduction location (`pos/cart.rs:122,158`).
            // Nothing seeded it, so these tests passed only while that door swallowed
            // the `NotFound` and substituted the canonical default. It now PROPAGATES.
            // The binding targets the SAME location the stock row below uses, so the
            // deduction lands where the fixture put the inventory.
            "INSERT OR IGNORE INTO inventory_locations (id, name, type)
                 VALUES ('01926b3a-0000-7000-8000-000000000001', 'Default', 'store');
             INSERT OR IGNORE INTO locations (id, name, is_primary)
                 VALUES ('plugin-store', 'Plugin Store', 0);
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                 VALUES ('plugin-instance', 'restaurant-pos', 'plugin-store', 'Plugin POS',
                         '01926b3a-0000-7000-8000-000000000001');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                 VALUES ('plugin-product', 'PLUGIN-COFFEE', 'Plugin Coffee', 1000, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty)
                 VALUES ('plugin-product', '01926b3a-0000-7000-8000-000000000001', 100);",
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "plugin-tok".into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "plugin-terminal".into(),
            store_id.into(),
            "plugin-instance".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    bridge
}

/// Ring up one cart of PLUGIN-COFFEE and settle it through `complete_sale_scoped`.
async fn settle_plugin_gate_cart(ctx: &BridgeCtx<'_>) -> Result<CompleteSaleResult, BridgeError> {
    let started = start_sale_scoped(
        ctx,
        "plugin-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        ctx,
        "plugin-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("PLUGIN-COFFEE"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    complete_sale_scoped(
        ctx,
        "plugin-tok",
        CompleteSaleScopedArgs {
            cart_id: started.cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(5000),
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
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
}

#[tokio::test]
async fn plugin_discount_without_sales_discount_is_refused() {
    // The defect this closes: the plugin manifest's required_permissions is
    // self-declared and never compared with the caller's role, so before this
    // gate a plugin (or anyone able to drop a .lua file in the plugin
    // directory) discounted an order with no permission and no audit.
    let dir = plugin_dir(
        "discounter",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-nodiscount",
        "user-plugin-nodiscount",
        &["sales:process"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    match settled {
        Err(BridgeError::PermissionDenied(message)) => assert!(
            message.contains("sales:discount"),
            "the refusal must be the SALES_DISCOUNT gate, got: {message}"
        ),
        Err(err) => panic!(
            "a plugin discount without SALES_DISCOUNT must be refused by the permission gate, got: {err:?}"
        ),
        Ok(result) => panic!(
            "a plugin discount without SALES_DISCOUNT settled sale {} — the money-boundary defect",
            result.sale_id
        ),
    }
}

#[tokio::test]
async fn plugin_discount_with_sales_discount_succeeds() {
    let dir = plugin_dir(
        "discounter",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-discount",
        "user-plugin-discount",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    let result = match settled {
        Ok(result) => result,
        Err(err) => panic!(
            "a plugin discount WITH SALES_DISCOUNT must settle exactly as before, got: {err:?}"
        ),
    };

    // The gate must not have swallowed the discount on the way through: the
    // persisted sale carries the plugin's 20% and the payable total reflects it.
    let store_conn = bridge.db_manager().open_store("store-plugin-gate").unwrap();
    let db = store_conn.lock().unwrap();
    let stored = Store::new(&db)
        .get_sale(&result.sale_id)
        .unwrap()
        .expect("the settled sale must be readable");
    assert_eq!(
        stored.discount_percent, 20,
        "the plugin's discount must survive the permission gate"
    );
    assert_eq!(
        stored.total.minor_units, 800,
        "1000 minor less the plugin's 20% is the payable"
    );
}

#[tokio::test]
async fn a_queued_plugin_discount_labels_the_sale_with_a_description_not_the_target_token() {
    // PLG-DLABEL-01: the checkout drained a plugin-queued discount and handed
    // `pd.target` straight to `cart.set_discount` as the LABEL. That field is
    // the sale's user-visible discount description (Sale::from_cart copies
    // cart.discount_label, and the receipt/POS print it), so a plugin calling
    // `oz.apply_discount("cart", 20)` wrote the machine token `"cart"` onto
    // every receipt it discounted -- and a `"line:<SKU>"` target wrote the
    // internal target spelling instead. The legacy hook path already defaults
    // to "Lua Rule"; this door must do the same.
    let dir = plugin_dir(
        "labeller",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-label",
        "user-plugin-label",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    let result = match settled {
        Ok(result) => result,
        Err(err) => panic!(
            "a plugin discount WITH SALES_DISCOUNT must settle exactly as before, got: {err:?}"
        ),
    };

    let store_conn = bridge.db_manager().open_store("store-plugin-gate").unwrap();
    let db = store_conn.lock().unwrap();
    let stored = Store::new(&db)
        .get_sale(&result.sale_id)
        .unwrap()
        .expect("the settled sale must be readable");
    assert_eq!(
        stored.discount_percent, 20,
        "the plugin's discount must survive the permission gate"
    );
    assert_eq!(
        stored.discount_label.as_deref(),
        Some("Lua Rule"),
        "a plugin-queued discount must label the sale with the same human description the \
         legacy hook path uses, never the machine target token \"cart\" or \"line:<SKU>\" -- got {:?}",
        stored.discount_label
    );
}

// ── PLG-QUEUEMONEY-01: the queue is an instruction list, not a lottery ───

/// Assert the checkout refused and that the refusal named `marker`.
///
/// The message is the contract here: every silent path this round closed must
/// name itself, so a plugin author reading the error knows which of the four
/// they hit. The BridgeError variant is deliberately not pinned — a refusal
/// is a refusal, and pinning the variant would make the next classification
/// change look like a defect.
fn assert_plugin_refusal(settled: Result<CompleteSaleResult, BridgeError>, marker: &str) {
    match settled {
        Ok(result) => panic!(
            "the checkout settled sale {} instead of refusing; a plugin instruction was silently applied",
            result.sale_id
        ),
        Err(err) => {
            let text = format!("{err:?}");
            assert!(
                text.contains(marker),
                "the refusal must name {marker:?}, got: {text}"
            );
        }
    }
}

#[tokio::test]
async fn a_second_queued_plugin_discount_is_refused_not_silently_dropped() {
    // The checkout used to drain the queue and take `.next()` — the FIRST
    // entry. A plugin that queued two discounts (a standing 10% plus a
    // conditional 20%, say) had the second one deleted with no error and no
    // log, and the customer was charged the first percent. The sale carries
    // exactly one discount (cart.discount_percent + discount_label,
    // foundation/src/cart.rs:227), so "first wins" was never a decision —
    // it was a silent loss.
    let dir = plugin_dir(
        "two-queued",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 10)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-two",
        "user-plugin-two",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    assert_plugin_refusal(settled, "queue holds 2 discounts");
}

#[tokio::test]
async fn a_queued_discount_and_a_legacy_hook_discount_are_refused_not_silently_overwritten() {
    // Both doors are documented and both ran in the same checkout: the
    // legacy `apply_discount` hook (plugin-guide.md "Legacy top-level hooks")
    // collected 30%, then the drain OVERWROTE it with the queued 20% and no
    // note that both had produced a discount. One instruction was silently
    // discarded — the same injury as the case above, through a different door.
    let dir = plugin_dir(
        "two-doors",
        "function apply_discount(lines)\n    return { percent = 30, label = \"Legacy\" }\nend\nfunction on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-doors",
        "user-plugin-doors",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    assert_plugin_refusal(settled, "produced a discount twice");
}

#[tokio::test]
async fn a_line_targeted_plugin_discount_is_refused_because_the_checkout_cannot_honour_it() {
    // PLG-LINETARGET-01, the silent half. The guide advertises
    // `oz.apply_discount("line:<SKU>", percent)` (plugin-guide.md:236), but
    // the sale model has no per-line discount field anywhere — sales carries
    // one discount_percent/discount_label pair (foundation/src/sales.rs:226-227)
    // — so the checkout applied the drained percent to the WHOLE basket. A
    // customer who queued 20% off one coffee had their entire order discounted,
    // with the same label on the receipt as a real cart discount.
    // Implementing the spelling is owner design; applying the wrong thing
    // silently is not an acceptable stand-in.
    let dir = plugin_dir(
        "line-target",
        "function on_sale_before(sale)\n    oz.apply_discount(\"line:PLUGIN-COFFEE\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    let bridge = plugin_gate_bridge(
        "role-plugin-line",
        "user-plugin-line",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await;

    assert_plugin_refusal(settled, "line:PLUGIN-COFFEE");
}
// ── C2: the shortfall door passes the plugin tax overrides ──────────

#[tokio::test]
async fn shortfall_door_applies_the_same_plugin_tax_overrides_as_the_main_door() {
    // The asymmetry this closes: the main checkout door passes the plugin's
    // calc_line_tax overrides into the tax computation, this door passed an
    // EMPTY list — so the same basket was taxed at the DB rate when it went
    // through shortfall resolution and at the plugin's rate otherwise.
    let dir = plugin_dir(
        "taxer",
        "function calc_line_tax(sku, qty, unit_price_minor, currency)\n    if sku == \"REPLAY-COFFEE\" then\n        return { rate_bps = 500, is_inclusive = false }\n    end\n    return nil\nend\n",
        &["tax:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));

    // replay_guard_bridge seeds REPLAY-COFFEE at 350 with NO tax rate rows, so
    // an override that never arrived would leave the line's tax at 0.
    let bridge = replay_guard_bridge();
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = complete_sale_with_resolved_shortfalls_scoped(
        &ctx,
        "replay-tok",
        CompleteSaleWithResolvedShortfallsArgs {
            cart_id: CartId::new(),
            payment_method: "cash".into(),
            tendered_minor: Some(5000),
            customer_id: None,
            payment_splits: None,
            customer_name: None,
            serial_numbers: None,
            lines: vec![CartLineData {
                sku: "REPLAY-COFFEE".into(),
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
            promotion_ids: None,
            resolutions: vec![],
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            attempt_id: None,
        },
    )
    .await
    .unwrap();

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let stored = Store::new(&db)
        .get_sale(&settled.sale_id)
        .unwrap()
        .expect("the settled sale must be readable");
    // 2 x 350 = 700 minor at the plugin's 500 bps exclusive = 35 minor.
    assert_eq!(
        stored.lines[0].tax_amount.minor_units, 35,
        "the shortfall door must tax at the plugin's rate, not fall back to the DB rate"
    );
    assert!(
        stored.lines[0].tax_rate_id.is_none(),
        "the override's provenance is a null rate id"
    );
}

/// F08 (round 109): the preview door is fed caller lines, so a non-positive qty
/// must be REFUSED. Before this guard it reached `CartLine::new`, whose
/// `assert!(qty > 0)` panicked inside the command — the same defect measured on
/// the cloud door (`POST /api/v1/sales`, qty 0 → panic at the same assertion, now foundation/src/cart.rs:115).
#[test]
fn build_preview_cart_refuses_a_non_positive_qty_instead_of_panicking() {
    for qty in [0_i64, -2] {
        let line = PreviewLineArgs {
            sku: "SKU-1".into(),
            qty,
            unit_price_minor: 10_000,
            unit_price_currency: "USD".into(),
        };
        match build_preview_cart(std::slice::from_ref(&line), 0) {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("qty must be positive"),
                "the refusal must name the rule, got {message}"
            ),
            other => panic!("qty {qty} must be Invalid, got {other:?}"),
        }
    }
}

/// M-6 / MOBILE-CART-CURRENCY-DEFAULT-01 at the shared door: an empty
/// requested currency means the store's default, not USD — a non-USD store
/// that sent "" got IDR-priced products recorded as USD on the shell that
/// hardcoded the fallback. Moved here from the tablet fork's
/// `cart_currency` tests when that fork was deleted; the door is the unit
/// now, so the cart it creates carries the assertion.
#[tokio::test]
async fn an_empty_requested_currency_uses_the_store_default() {
    let bridge = replay_guard_bridge();
    {
        let store_conn = bridge
            .db_manager()
            .open_store("store-replay-guard")
            .unwrap();
        let db = store_conn.lock().unwrap();
        kasirmu_core::Settings::set_default_currency(&db, "IDR").expect("store default");
    }
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: String::default(),
        },
    )
    .await
    .unwrap();
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    {
        let db = store_conn.lock().unwrap();
        let cart = Store::new(&db)
            .load_active_cart(&started.cart_id)
            .unwrap()
            .expect("the started cart is persisted");
        assert_eq!(
            cart.currency().to_string(),
            "IDR",
            "an empty request must read the store default, not hardcode USD"
        );
    }

    // A code that names no currency is refused, not defaulted.
    let refused = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "NOT-A-CODE".into(),
        },
    )
    .await;
    assert!(
        matches!(refused, Err(BridgeError::Invalid(_))),
        "an invalid currency code must be refused, got {refused:?}"
    );
}

/// F08 on the add-line door itself: `qty` arrives from the renderer, and
/// `CartLine::new` asserts `qty > 0`. The tablet fork guarded this before
/// constructing the line; the bridge door did not, so a bad qty panicked
/// inside the command on desktop (and would have on tablet once it
/// delegated). The refusal must be the same Invalid the preview door gives.
#[tokio::test]
async fn add_line_refuses_a_non_positive_qty_instead_of_panicking() {
    let bridge = replay_guard_bridge();
    let started = start_sale_scoped(
        &bridge.ctx(),
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    for qty in [0_i64, -2] {
        let result = add_line_scoped(
            &bridge.ctx(),
            "replay-tok",
            AddLineArgs {
                cart_id: started.cart_id,
                sku: Sku::new("REPLAY-COFFEE"),
                qty,
                unit_price_minor: 350,
                unit_price_currency: None,
                course: None,
                modifiers_json: None,
                note: None,
            },
        )
        .await;
        match result {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("qty must be positive"),
                "the refusal must name the rule, got {message}"
            ),
            other => panic!("qty {qty} must be Invalid, got {other:?}"),
        }
    }
}

/// POS-CART-ADD-BYPASSES-PRICE-OVERRIDE-01 + G1#9C-A: `add_line` demands
/// `SALES_OVERRIDE_PRICE` for any price that differs from the catalog
/// (0630cd906) — but bundle expansion prices each component below its
/// catalog price, so without the privilege an ordinary cashier could not
/// sell a bundle at all. Phase 0 ruling 9C (2026-12-25), step A: the Staff
/// preset holds `SALES_OVERRIDE_PRICE` by default until the dedicated
/// bundle command (9C-B, post-freeze) prices bundles server-side, at which
/// point the grant is revoked and this test flips back to a Staff denial.
/// The guard itself stays pinned below via a role that lacks the privilege.
#[tokio::test]
async fn staff_can_add_a_bundle_component_below_the_catalog_price() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff-belt', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite-belt', 'Lite', 'Sales only, no price override', '[\"sales:process\",\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite-belt', 'lite', 'hash', 'Lite', 'role-lite-belt', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = scoped_bridge(conn, "tok-belt", "user-staff-belt", "role-staff", "s-belt");
    bridge.sessions().write().unwrap().insert(
        "tok-lite-belt".into(),
        SessionContext::new(
            "user-lite-belt".into(),
            "role-lite-belt".into(),
            "terminal-1".into(),
            "s-belt".into(),
            "instance-1".into(),
            DEFAULT_TEST_TYPE_KEY.into(),
            None,
            0,
        ),
    );
    {
        let store_conn = bridge.db_manager().open_store("s-belt").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('loc-belt', 'Belt', 1);
             INSERT INTO inventory_locations (id, name, type) VALUES ('inv-belt', 'Belt', 'store');
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
                VALUES ('inst-belt', 'retail-pos', 'loc-belt', 'Belt POS', 'inv-belt');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                VALUES ('p-belt', 'BELT-1', 'Belt', 1000, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty)
                VALUES ('p-belt', 'inv-belt', 10);",
        )
        .unwrap();
    }

    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok-belt",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();

    // At the catalog price the add is ordinary work for a cashier.
    add_line_scoped(
        &bridge.ctx(),
        "tok-belt",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("BELT-1"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .expect("a catalog-price add needs no override privilege");

    // A bundle component: the bundle price is spread across its items, so
    // this line lands below the 1000 catalog price. Under 9C-A the Staff
    // preset holds SALES_OVERRIDE_PRICE, so the cashier can sell it.
    add_line_scoped(
        &bridge.ctx(),
        "tok-belt",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("BELT-1"),
            qty: 1,
            unit_price_minor: 750,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .expect("Staff must sell a below-catalog bundle component under G1#9C-A");

    // The 0630cd906 guard itself is unchanged: a role WITHOUT
    // SALES_OVERRIDE_PRICE is still refused a below-catalog add, so the
    // grant above — not a weakened guard — is what lets Staff through.
    let lite_started = start_sale_scoped(
        &bridge.ctx(),
        "tok-lite-belt",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let err = add_line_scoped(
        &bridge.ctx(),
        "tok-lite-belt",
        AddLineArgs {
            cart_id: lite_started.cart_id,
            sku: Sku::new("BELT-1"),
            qty: 1,
            unit_price_minor: 1,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .expect_err("a below-catalog add must need SALES_OVERRIDE_PRICE");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal must be a permission error, got {err:?}"
    );
}

/// PREVIEW-OMITS-TIP-AND-SERVICE-01: the previewed payable is what the operator
/// reads out to the customer and what the splits are entered against, and it omitted
/// the charges checkout adds — short by exactly the tip and the service.
#[tokio::test]
async fn preview_payable_includes_the_tip_and_the_service_charge() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-prev', 'prev', 'hash', 'Prev', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let bridge = scoped_bridge(conn, "tok-prev", "user-prev", "role-owner", "s-prev");
    {
        let store_conn = bridge.db_manager().open_store("s-prev").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('loc-prev', 'Prev', 1);
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                VALUES ('p-prev', 'PREV-1', 'Prev', 1000, 'USD', 'retail');",
        )
        .unwrap();
    }

    let line = || PreviewLineArgs {
        sku: "PREV-1".into(),
        qty: 1,
        unit_price_minor: 1000,
        unit_price_currency: "USD".into(),
    };

    let without = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok-prev",
        PreviewPromotedTotalFromLinesArgs {
            lines: vec![line()],
            discount_percent: 0,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(without.total_minor, 1000, "goods only, no charges");

    let with_charges = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok-prev",
        PreviewPromotedTotalFromLinesArgs {
            lines: vec![line()],
            discount_percent: 0,
            promotion_ids: vec![],
            tip_minor: Some(500),
            service_charge_minor: Some(50),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        with_charges.total_minor, 1550,
        "the previewed payable must carry the tip and the service charge checkout charges"
    );
}

#[tokio::test]
async fn preview_charges_the_plugin_discount_the_checkout_will_apply() {
    // PREVIEW-SKIPS-PLUGIN-DISCOUNT-01: `complete_sale_scoped` resolves the
    // plugin's cart discount (legacy `apply_discount` hook, then the
    // `oz.apply_discount` queue) and applies it to the cart BEFORE pricing the
    // sale; `preview_promoted_total_scoped` never called the plugin at all. The
    // preview therefore showed the pre-discount payable, and the checkout then
    // charged 20% less than the number the operator confirmed.
    let dir = plugin_dir(
        "preview-discounter",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-preview",
        "user-plugin-preview",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);

    let started = start_sale_scoped(
        &ctx,
        "plugin-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &ctx,
        "plugin-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("PLUGIN-COFFEE"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();

    let preview = preview_promoted_total_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalArgs {
            cart_id: started.cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(
        preview.base_total_minor, 800,
        "the plugin cart discount lands on the cart BEFORE tax, so the \
         pre-promotion total is already 800 — the same sequence the checkout runs"
    );
    assert_eq!(
        preview.total_minor, 800,
        "the plugin's 20% cart discount is what the checkout will charge"
    );
}

#[tokio::test]
async fn preview_does_not_consume_the_plugin_discount() {
    // The companion guard to PREVIEW-SKIPS-PLUGIN-DISCOUNT-01: a preview that
    // DRAINED the queue would make the checkout apply no discount at all, so the
    // customer would silently lose the money the operator just saw taken off.
    // Preview first, then complete, and the sale must still carry the 20%.
    let dir = plugin_dir(
        "preview-queue-keeper",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-preview-twice",
        "user-plugin-preview-twice",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);

    let started = start_sale_scoped(
        &ctx,
        "plugin-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &ctx,
        "plugin-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("PLUGIN-COFFEE"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();

    let preview = preview_promoted_total_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalArgs {
            cart_id: started.cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        preview.total_minor, 800,
        "preview charges the discounted total"
    );

    let settled = complete_sale_scoped(
        &ctx,
        "plugin-tok",
        CompleteSaleScopedArgs {
            cart_id: started.cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(800),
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
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
    .expect("the checkout must still settle after a preview");
    assert_eq!(
        settled.total.map(|t| t.minor_units),
        Some(800),
        "the preview must not have drained the discount the checkout applies"
    );
}

#[tokio::test]
async fn preview_refuses_an_order_the_plugin_validation_rejects() {
    // PREVIEW-SKIPS-ORDER-VALIDATION-01: `complete_sale_scoped` runs the plugin's
    // `validate_order` hook and refuses the sale when it returns errors; the
    // preview ran no plugin hook at all, so an order the checkout will reject
    // previewed with a confident payable — and the operator only met the refusal
    // after taking payment details.
    let dir = plugin_dir(
        "preview-validator",
        "function validate_order(lines, total_minor, currency)\n    return {\"no alcohol before 10:00\"}\nend\n",
        &["cart:read"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-preview-validate",
        "user-plugin-preview-validate",
        &["sales:process"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);

    let started = start_sale_scoped(
        &ctx,
        "plugin-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &ctx,
        "plugin-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("PLUGIN-COFFEE"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();

    let err = preview_promoted_total_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalArgs {
            cart_id: started.cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("the checkout refuses this order, so the preview must too");
    assert!(
        err.to_string().contains("no alcohol before 10:00"),
        "the preview must repeat the plugin's own refusal, got: {err}"
    );
}

#[tokio::test]
async fn lines_preview_charges_the_plugin_discount_and_honours_validation() {
    // PREVIEW-SKIPS-PLUGIN-DISCOUNT-01 / PREVIEW-SKIPS-ORDER-VALIDATION-01, the
    // from-lines twin: `preview_promoted_total_from_lines_scoped` is what the
    // sales screen calls (ui/src/api/sales.ts:179-183) before the cart exists, and it
    // built its in-memory cart without consulting the plugin at all — so it
    // showed the undiscounted payable, and previewed orders the checkout refuses.
    let dir = plugin_dir(
        "lines-preview-plugin",
        "function validate_order(lines, total_minor, currency)\n    if total_minor > 900 then\n        return {\"basket over the house limit\"}\n    end\n    return {}\nend\n\nfunction apply_discount(lines, total_minor, currency)\n    return { percent = 10, label = \"House rule\" }\nend\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-lines-preview",
        "user-plugin-lines-preview",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);

    let line = |unit_price_minor: i64| PreviewLineArgs {
        sku: "PLUGIN-COFFEE".into(),
        qty: 1,
        unit_price_minor,
        unit_price_currency: "USD".into(),
    };

    // 800 is under the plugin's 900 limit: the preview must price it with the 10%.
    let preview = preview_promoted_total_from_lines_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalFromLinesArgs {
            lines: vec![line(800)],
            discount_percent: 0,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect("800 is under the plugin's limit");
    assert_eq!(
        preview.total_minor, 720,
        "the plugin's 10% cart discount is what the checkout will charge"
    );

    // 1000 trips the plugin's own limit: the checkout refuses it, so must the preview.
    let err = preview_promoted_total_from_lines_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalFromLinesArgs {
            lines: vec![line(1000)],
            discount_percent: 0,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("the checkout refuses a 1000 basket, so the preview must too");
    assert!(
        err.to_string().contains("basket over the house limit"),
        "the preview must repeat the plugin's refusal, got: {err}"
    );
}

#[tokio::test]
async fn shortfall_retry_door_charges_the_plugin_discount_and_honours_validation() {
    // CHECKOUT-SHORTFALL-DOOR-SKIPS-PLUGINS-01: the register has TWO checkout
    // doors. `complete_sale_scoped` runs the plugin's `validate_order`, offers
    // it `sale.before_complete`, and applies the `apply_discount` /
    // `oz.apply_discount` percent; `complete_sale_with_resolved_shortfalls_scoped`
    // — the retry the UI takes after the cashier resolves a shortfall — ran none
    // of them. Same basket, two prices, and a plugin's refusal (age gate, house
    // rule) silently bypassed by choosing the other door.
    let dir = plugin_dir(
        "shortfall-doorkeeper",
        "function validate_order(lines, total_minor, currency)\n    if total_minor > 900 then\n        return {\"basket over the house limit\"}\n    end\n    return {}\nend\n\nfunction apply_discount(lines, total_minor, currency)\n    return { percent = 20, label = \"House rule\" }\nend\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    // sales:override_price: the 800 line below is under PLUGIN-COFFEE's
    // 1000 catalog price (chosen to sit under the plugin's 900 limit), and
    // the shortfall door now demands the override privilege for an
    // off-catalog price, exactly as add_line does. This test is about the
    // plugin gates, so the fixture holds the privilege.
    let bridge = plugin_gate_bridge(
        "role-plugin-shortfall",
        "user-plugin-shortfall",
        &["sales:process", "sales:discount", "sales:override_price"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);

    let line = |unit_price_minor: i64| CartLineData {
        sku: "PLUGIN-COFFEE".into(),
        qty: 1,
        unit_price_minor,
        unit_price_currency: Some("USD".into()),
        course: None,
        modifiers_json: None,
        note: None,
    };
    let args = |unit_price_minor: i64| CompleteSaleWithResolvedShortfallsArgs {
        cart_id: CartId::new(),
        payment_method: "cash".into(),
        tendered_minor: Some(5000),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines: vec![line(unit_price_minor)],
        total_minor: unit_price_minor,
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
        attempt_id: None,
    };

    // 800 is under the plugin's limit: the retry must charge the same 640 the
    // main door charges.
    let settled = complete_sale_with_resolved_shortfalls_scoped(&ctx, "plugin-tok", args(800))
        .await
        .expect("800 is under the plugin's limit");
    assert_eq!(
        settled.total.map(|t| t.minor_units),
        Some(640),
        "the shortfall retry must charge the plugin's 20%, like the main door"
    );

    // 1000 trips the plugin's own limit: the main door refuses it, so must the retry.
    let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "plugin-tok", args(1000))
        .await
        .expect_err("the main door refuses a 1000 basket, so the retry must too");
    assert!(
        err.to_string().contains("basket over the house limit"),
        "the retry must repeat the plugin's refusal, got: {err}"
    );
}

// ── Plugin hooks must not be handed a zeroed total ───────────────────

/// `PLUGIN-HOOK-ZEROED-UNPRICEABLE-CART-01`: the plugin-hook calls in both POS
/// doors read `cart.total().map(|m| m.minor_units).unwrap_or(0)`. `Cart::total()`
/// is `Option` because a cart can be unpriceable — a persisted line with
/// `qty <= 0`, a `unit_price * qty` overflow, or lines that disagree on currency —
/// and `unwrap_or(0)` turned every one of those into a sale of 0.00. A plugin's
/// `validate_order` (age gates, house rules keyed on the amount) and
/// `before_complete` then saw a zero-total order and passed it.
#[test]
fn an_unpriceable_cart_is_refused_instead_of_handed_a_zero_total() {
    // A persisted cart is the reachable shape: `qty <= 0` cannot be built through
    // `CartLine::new` (it asserts), but `Deserialize` does not run the constructor.
    let persisted = r#"{
        "id": "018f7c1e-0000-7000-8000-000000000000",
        "currency": "USD",
        "lines": [{
            "id": "018f7c1e-0000-7000-8000-000000000001",
            "sku": "SKU-1",
            "qty": 0,
            "unit_price": { "minor_units": 1000, "currency": "USD" }
        }]
    }"#;
    let cart: kasirmu_core::Cart = serde_json::from_str(persisted).expect("fixture parses");
    assert!(
        cart.total().is_none(),
        "precondition: a qty-0 line makes the cart unpriceable"
    );

    let err = crate::pos::checkout::cart_total_minor_for_plugins(&cart)
        .expect_err("the door must refuse, not hand the hooks a zero total");
    let text = err.to_string();
    assert!(
        text.contains("cannot be priced"),
        "the refusal must name the reason: {text}"
    );

    // And a priceable cart still answers its real total, so the guard is not a
    // blanket refusal.
    let mut ok = kasirmu_core::Cart::new("USD".parse().unwrap());
    let line = kasirmu_core::CartLine::new(
        "SKU-1".into(),
        2,
        Money::from_major(5, "USD".parse().unwrap()).unwrap(),
    );
    ok.add_line(line).expect("line adds");
    assert_eq!(
        crate::pos::checkout::cart_total_minor_for_plugins(&ok).unwrap(),
        1000
    );
}

// ── Shortfall retry must not trust caller prices/discount ───────────

/// Args for one shortfall-retry submission against the plugin-gate fixture
/// (PLUGIN-COFFEE, catalog price 1000 minor, ample stock).
fn shortfall_gate_args(
    unit_price_minor: i64,
    discount_percent: i64,
) -> CompleteSaleWithResolvedShortfallsArgs {
    CompleteSaleWithResolvedShortfallsArgs {
        cart_id: CartId::new(),
        payment_method: "cash".into(),
        tendered_minor: Some(5000),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines: vec![CartLineData {
            sku: "PLUGIN-COFFEE".into(),
            qty: 1,
            unit_price_minor,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        }],
        total_minor: unit_price_minor,
        currency: "USD".into(),
        discount_percent,
        discount_label: None,
        resolutions: vec![],
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: None,
        service_charge_minor: None,
        promotion_ids: None,
        attempt_id: None,
    }
}

#[tokio::test]
async fn shortfall_retry_below_catalog_price_needs_override_permission() {
    // The retry door rebuilds its cart from caller-supplied lines under
    // SALES_PROCESS alone, while add_line demands SALES_OVERRIDE_PRICE for
    // any price that differs from the catalog. Without the same gate here a
    // process-only cashier settles a 1000-minor item for 1 minor by taking
    // the shortfall door instead of the cart door.
    let bridge = plugin_gate_bridge(
        "role-shortfall-price",
        "user-shortfall-price",
        &["sales:process"],
    );
    let err = complete_sale_with_resolved_shortfalls_scoped(
        &bridge.ctx(),
        "plugin-tok",
        shortfall_gate_args(1, 0),
    )
    .await
    .expect_err("a below-catalog shortfall line must need SALES_OVERRIDE_PRICE");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:override_price"),
            "the refusal must be the SALES_OVERRIDE_PRICE gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[tokio::test]
async fn shortfall_retry_discount_needs_discount_permission() {
    // Same door, second caller-supplied money field: discount_percent was
    // applied with no SALES_DISCOUNT check, while set_cart_discount and the
    // plugin-discount path in this very function both demand it.
    let bridge = plugin_gate_bridge(
        "role-shortfall-discount",
        "user-shortfall-discount",
        &["sales:process"],
    );
    let err = complete_sale_with_resolved_shortfalls_scoped(
        &bridge.ctx(),
        "plugin-tok",
        shortfall_gate_args(1000, 50),
    )
    .await
    .expect_err("a nonzero shortfall discount must need SALES_DISCOUNT");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:discount"),
            "the refusal must be the SALES_DISCOUNT gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[tokio::test]
async fn shortfall_retry_at_catalog_price_without_discount_settles() {
    // The legitimate retry — catalog price, no discount, shortfall
    // resolution — is ordinary SALES_PROCESS work and must not be refused
    // by the gates above.
    let bridge = plugin_gate_bridge(
        "role-shortfall-legit",
        "user-shortfall-legit",
        &["sales:process"],
    );
    let settled = complete_sale_with_resolved_shortfalls_scoped(
        &bridge.ctx(),
        "plugin-tok",
        shortfall_gate_args(1000, 0),
    )
    .await
    .expect("a catalog-price, undiscounted shortfall retry settles");
    assert_eq!(
        settled.total.map(|t| t.minor_units),
        Some(1000),
        "the settled total is the catalog price"
    );
}

// ── Remaining POS doors: discount / override / tax / deduction / preview / hold ──
//
// These doors had no direct caller in this file at all (`set_cart_discount_scoped`,
// `override_line_price_scoped`, `compute_cart_tax_scoped` and both
// deduction-location commands), or only happy-path / plugin callers (the two
// preview doors, get/delete held cart). A gate swapped for a weaker one, or a
// ghost id answered with a success, would have passed the whole file. Each
// test below pins the refusal AND that the refused call left state untouched,
// so a mutation that merely changes the error kind still fails.

fn owner_bridge(store_id: &str) -> crate::testing::TestBridge {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    scoped_bridge(conn, "tok", "user-owner", "role-owner", store_id)
}

fn bridge_with_permissions(
    role_id: &str,
    user_id: &str,
    permissions: &[&str],
    store_id: &str,
) -> crate::testing::TestBridge {
    let conn = crate::testing::temp_conn();
    seed_role_with_permissions(&conn, role_id, user_id, permissions);
    scoped_bridge(conn, "tok", user_id, role_id, store_id)
}

async fn started_cart_with_line(bridge: &crate::testing::TestBridge) -> (CartId, LineId) {
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let added = add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("POS15-ITEM"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    (started.cart_id, added.line_id)
}

fn load_cart(
    bridge: &crate::testing::TestBridge,
    store_id: &str,
    cart_id: &CartId,
) -> kasirmu_core::Cart {
    let conn = bridge.ctx().db_manager.open_store(store_id).unwrap();
    let db = conn.lock().unwrap();
    Store::new(&db)
        .load_active_cart(cart_id)
        .unwrap()
        .expect("the started cart is persisted")
}

#[tokio::test]
async fn set_cart_discount_refuses_out_of_range_ghost_and_bad_token() {
    let bridge = owner_bridge("s-discount-refusals");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;

    for percent in [-1_i64, 101] {
        let err = set_cart_discount_scoped(
            &bridge.ctx(),
            "tok",
            SetCartDiscountScopedArgs {
                cart_id,
                percent,
                label: None,
            },
        )
        .await
        .expect_err("an out-of-range percent must be refused, not clamped or wrapped");
        match err {
            BridgeError::Invalid(message) => assert!(
                message.contains("between 0 and 100"),
                "the refusal must name the range, got {message}"
            ),
            other => panic!("percent {percent} must be Invalid, got {other:?}"),
        }
    }

    let ghost = set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id: CartId::new(),
            percent: 10,
            label: None,
        },
    )
    .await;
    assert!(
        matches!(ghost, Err(BridgeError::Invalid(_))),
        "a ghost cart must be refused, got {ghost:?}"
    );

    let bad_token = set_cart_discount_scoped(
        &bridge.ctx(),
        "bad-token",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 10,
            label: None,
        },
    )
    .await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );
    assert_eq!(
        load_cart(&bridge, "s-discount-refusals", &cart_id).discount_percent(),
        0,
        "no refused call may leave a discount behind"
    );

    // The legitimate door still works, including clearing with 0.
    set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 10,
            label: Some("Senior".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s-discount-refusals", &cart_id).discount_percent(),
        10
    );
    set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 0,
            label: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s-discount-refusals", &cart_id).discount_percent(),
        0
    );
}

#[tokio::test]
async fn set_cart_discount_needs_sales_discount_not_just_sales_process() {
    // A process-only cashier can ring the cart up; discounting it is the
    // separate SALES_DISCOUNT privilege. Swapping this door's gate to
    // SALES_PROCESS must fail here.
    let bridge = bridge_with_permissions(
        "role-discount-process-only",
        "user-discount-process-only",
        &["sales:process"],
        "s-discount-gate",
    );
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;

    let err = set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 25,
            label: None,
        },
    )
    .await
    .expect_err("a cart discount must need SALES_DISCOUNT");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:discount"),
            "the refusal must be the SALES_DISCOUNT gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
    assert_eq!(
        load_cart(&bridge, "s-discount-gate", &cart_id).discount_percent(),
        0,
        "a refused discount must not be persisted"
    );
}

#[tokio::test]
async fn override_line_price_needs_override_permission_and_refuses_ghost_ids() {
    let process_only = bridge_with_permissions(
        "role-override-process-only",
        "user-override-process-only",
        &["sales:process"],
        "s-override-gate",
    );
    let (cart_id, line_id) = started_cart_with_line(&process_only).await;
    let err = override_line_price_scoped(
        &process_only.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: 1,
        },
    )
    .await
    .expect_err("a price override must need SALES_OVERRIDE_PRICE");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:override_price"),
            "the refusal must be the SALES_OVERRIDE_PRICE gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
    assert_eq!(
        load_cart(&process_only, "s-override-gate", &cart_id).lines()[0].overridden_price,
        None,
        "a refused override must not be persisted"
    );

    let bridge = owner_bridge("s-override-ghosts");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;
    for (cart, line, what) in [
        (CartId::new(), line_id, "ghost cart"),
        (cart_id, LineId::new(), "ghost line"),
    ] {
        let result = override_line_price_scoped(
            &bridge.ctx(),
            "tok",
            OverrideLinePriceScopedArgs {
                cart_id: cart,
                line_id: line,
                new_price_minor: 750,
            },
        )
        .await;
        assert!(
            matches!(result, Err(BridgeError::Invalid(_))),
            "a {what} must be refused, got {result:?}"
        );
    }
    let bad_token = override_line_price_scoped(
        &bridge.ctx(),
        "bad-token",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: 750,
        },
    )
    .await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );

    override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: 750,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s-override-ghosts", &cart_id).lines()[0]
            .overridden_price
            .map(|price| price.minor_units),
        Some(750)
    );
}

#[tokio::test]
async fn override_line_price_refuses_a_negative_price() {
    // `add_line_scoped` refuses a negative unit price and the tax door
    // refuses one because "the cart model never allows negative qty/price"
    // (core sales_tax MONEY-02) — but this door wrote the caller's price
    // straight onto the line, so a privileged override could still mint a
    // negative-priced line the other doors cannot create.
    let bridge = owner_bridge("s-override-negative");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;

    let err = override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: -1,
        },
    )
    .await
    .expect_err("a negative override price must be refused");
    match err {
        BridgeError::Invalid(message) => assert!(
            message.contains(">= 0"),
            "the refusal must name the rule, got {message}"
        ),
        other => panic!("expected Invalid, got {other:?}"),
    }
    assert_eq!(
        load_cart(&bridge, "s-override-negative", &cart_id).lines()[0].overridden_price,
        None,
        "a refused override must not be persisted"
    );

    // Zero stays legitimate: a comped line, exactly as add_line allows >= 0.
    override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: 0,
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s-override-negative", &cart_id).lines()[0]
            .overridden_price
            .map(|price| price.minor_units),
        Some(0)
    );
}

#[tokio::test]
async fn compute_cart_tax_refuses_bad_currency_bad_token_and_bad_lines() {
    let bridge = owner_bridge("s-tax-refusals");
    let line = |qty: i64, unit_price_minor: i64| kasirmu_core::db::CartLineTaxInput {
        sku: "POS15-ITEM".into(),
        qty,
        unit_price_minor,
    };

    let bad_currency = compute_cart_tax_scoped(
        &bridge.ctx(),
        "tok",
        vec![line(1, 1000)],
        "NOT-A-CODE".into(),
    )
    .await;
    assert!(
        matches!(bad_currency, Err(BridgeError::Invalid(_))),
        "an invalid currency must be refused, got {bad_currency:?}"
    );

    let bad_token = compute_cart_tax_scoped(
        &bridge.ctx(),
        "bad-token",
        vec![line(1, 1000)],
        "USD".into(),
    )
    .await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );

    for (bad_line, needle) in [(line(0, 1000), "qty"), (line(1, -1), "price")] {
        let err = compute_cart_tax_scoped(&bridge.ctx(), "tok", vec![bad_line], "USD".into())
            .await
            .expect_err("a non-positive qty / negative price line must be refused");
        match err {
            BridgeError::Core { message, .. } => assert!(
                message.contains(needle),
                "the refusal must name the offending field ({needle}), got {message}"
            ),
            other => panic!("expected a Core validation error, got {other:?}"),
        }
    }

    // Empty input is a legitimate zero, not an error or a phantom tax.
    let empty = compute_cart_tax_scoped(&bridge.ctx(), "tok", vec![], "USD".into())
        .await
        .unwrap();
    assert_eq!(empty.tax_minor, 0);
    assert!(!empty.has_exclusive);

    // The tax preview is SALES_PROCESS work, not a public read.
    let view_only = bridge_with_permissions(
        "role-tax-view-only",
        "user-tax-view-only",
        &["sales:view"],
        "s-tax-gate",
    );
    let err = compute_cart_tax_scoped(&view_only.ctx(), "tok", vec![line(1, 1000)], "USD".into())
        .await
        .expect_err("computing cart tax must need SALES_PROCESS");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:process"),
            "the refusal must be the SALES_PROCESS gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
}

#[tokio::test]
async fn deduction_location_read_and_override_gates() {
    let process_only = bridge_with_permissions(
        "role-deduction-process-only",
        "user-deduction-process-only",
        &["sales:process"],
        "s-deduction-gate",
    );
    let started = start_sale_scoped(
        &process_only.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();

    let info = get_cart_deduction_location_scoped(&process_only.ctx(), started.cart_id, "tok")
        .await
        .unwrap()
        .expect("a started cart carries its deduction-location lock");
    assert_eq!(Some(info.location_id), started.deduction_location_id);
    assert_eq!(
        info.overridden_at, None,
        "no override has been recorded yet"
    );

    let ghost = get_cart_deduction_location_scoped(&process_only.ctx(), CartId::new(), "tok")
        .await
        .unwrap();
    assert!(ghost.is_none(), "a ghost cart has no deduction location");

    // The cart carries no owner, so "the caller's own cart" cannot be
    // checked: reading any named cart's deduction location is
    // SALES_PROCESS work. A sales:view-only session in the SAME store
    // must be refused, not handed the location.
    let view_token = process_only
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    process_only.sessions().write().unwrap().insert(
        view_token.clone(),
        SessionContext::new(
            "user-pin-sales:view".into(),
            "role-pin-sales:view".into(),
            "terminal-1".into(),
            "s-deduction-gate".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let err = get_cart_deduction_location_scoped(&process_only.ctx(), started.cart_id, &view_token)
        .await
        .expect_err("reading a cart deduction location must need SALES_PROCESS");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:process"),
            "the refusal must be the SALES_PROCESS gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }

    let bad_token =
        get_cart_deduction_location_scoped(&process_only.ctx(), started.cart_id, "bad-token").await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );

    // Recording a manager override is SALES_OVERRIDE_PRICE work. Swapping
    // this door's gate to SALES_PROCESS must fail here.
    let err = override_cart_deduction_location_scoped(&process_only.ctx(), "tok", started.cart_id)
        .await
        .expect_err("a deduction-location override must need SALES_OVERRIDE_PRICE");
    match err {
        BridgeError::PermissionDenied(message) => assert!(
            message.contains("sales:override_price"),
            "the refusal must be the SALES_OVERRIDE_PRICE gate, got: {message}"
        ),
        other => panic!("expected PermissionDenied, got {other:?}"),
    }
    let after = get_cart_deduction_location_scoped(&process_only.ctx(), started.cart_id, "tok")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        after.overridden_at, None,
        "a refused override must not stamp the audit timestamp"
    );

    let bridge = owner_bridge("s-deduction-owner");
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    override_cart_deduction_location_scoped(&bridge.ctx(), "tok", started.cart_id)
        .await
        .unwrap();
    let info = get_cart_deduction_location_scoped(&bridge.ctx(), started.cart_id, "tok")
        .await
        .unwrap()
        .unwrap();
    assert!(
        info.overridden_at.is_some(),
        "an authorised override stamps the audit timestamp"
    );

    let ghost = override_cart_deduction_location_scoped(&bridge.ctx(), "tok", CartId::new()).await;
    assert!(
        matches!(ghost, Err(BridgeError::Internal(_))),
        "overriding a ghost cart must fail, not silently succeed, got {ghost:?}"
    );
}

#[tokio::test]
async fn preview_doors_refuse_bad_token_ghost_cart_and_empty_or_bad_lines() {
    let bridge = owner_bridge("s-preview-refusals");
    let preview_line = |qty: i64, currency: &str| PreviewLineArgs {
        sku: "POS15-ITEM".into(),
        qty,
        unit_price_minor: 1000,
        unit_price_currency: currency.into(),
    };
    let from_lines = |lines: Vec<PreviewLineArgs>, promotion_ids: Vec<String>| {
        PreviewPromotedTotalFromLinesArgs {
            lines,
            discount_percent: 0,
            promotion_ids,
            tip_minor: None,
            service_charge_minor: None,
        }
    };

    let ghost_cart = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id: CartId::new(),
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await;
    assert!(
        matches!(ghost_cart, Err(BridgeError::Invalid(_))),
        "previewing a ghost cart must be refused, got {ghost_cart:?}"
    );

    let bad_token = preview_promoted_total_scoped(
        &bridge.ctx(),
        "bad-token",
        PreviewPromotedTotalArgs {
            cart_id: CartId::new(),
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );
    let bad_token_lines = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "bad-token",
        from_lines(vec![preview_line(1, "USD")], vec![]),
    )
    .await;
    assert!(
        matches!(bad_token_lines, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused at the lines door too, got {bad_token_lines:?}"
    );

    for (args, needle) in [
        (from_lines(vec![], vec![]), "empty cart"),
        (
            from_lines(vec![preview_line(1, "NOT-A-CODE")], vec![]),
            "invalid currency",
        ),
        (from_lines(vec![preview_line(0, "USD")], vec![]), "qty"),
    ] {
        let err = preview_promoted_total_from_lines_scoped(&bridge.ctx(), "tok", args)
            .await
            .expect_err("an empty / bad-currency / non-positive-qty preview must be refused");
        match err {
            BridgeError::Invalid(message) => assert!(
                message.contains(needle),
                "the refusal must name the rule ({needle}), got {message}"
            ),
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    // A promotion id that names nothing must fail the preview, not be
    // silently dropped from the payable the operator confirms.
    let ghost_promo = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        from_lines(
            vec![preview_line(1, "USD")],
            vec!["no-such-promotion".into()],
        ),
    )
    .await
    .expect_err("a ghost promotion must be refused");
    match ghost_promo {
        BridgeError::Core { message, .. } => assert!(
            message.contains("no-such-promotion"),
            "the refusal must name the ghost promotion, got {message}"
        ),
        other => panic!("expected a Core not-found error, got {other:?}"),
    }

    // Both preview doors are SALES_PROCESS work; the gate runs before the
    // cart is even loaded, so a ghost cart still answers PermissionDenied.
    let view_only = bridge_with_permissions(
        "role-preview-view-only",
        "user-preview-view-only",
        &["sales:view"],
        "s-preview-gate",
    );
    let err = preview_promoted_total_scoped(
        &view_only.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id: CartId::new(),
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("previewing must need SALES_PROCESS");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal must be a permission error, got {err:?}"
    );
    let err = preview_promoted_total_from_lines_scoped(
        &view_only.ctx(),
        "tok",
        from_lines(vec![preview_line(1, "USD")], vec![]),
    )
    .await
    .expect_err("previewing from lines must need SALES_PROCESS");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal must be a permission error, got {err:?}"
    );
}

#[tokio::test]
async fn held_cart_by_id_doors_treat_ghost_and_blank_ids_as_missing() {
    let bridge = owner_bridge("s-held-ghosts");

    // Missing is not a breach (see refuse_cross_vertical_open_bill): get
    // answers None for a ghost or blank id, while delete refuses with the
    // core NotFound contract (`delete_held_cart_not_found`) rather than
    // reporting a deletion that never happened.
    for id in ["", "   ", "no-such-held-cart"] {
        let got = get_held_cart_scoped(&bridge.ctx(), "tok", id.into())
            .await
            .unwrap();
        assert!(got.is_none(), "id {id:?} must read as missing");
        let deleted = delete_held_cart_scoped(&bridge.ctx(), "tok", id.into()).await;
        assert!(
            matches!(
                deleted,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "deleting id {id:?} must refuse NotFound, got {deleted:?}"
        );
    }

    // But the session gate still runs first on every by-id / list door.
    let got = get_held_cart_scoped(&bridge.ctx(), "bad-token", "no-such-held-cart".into()).await;
    assert!(
        matches!(got, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {got:?}"
    );
    let deleted =
        delete_held_cart_scoped(&bridge.ctx(), "bad-token", "no-such-held-cart".into()).await;
    assert!(
        matches!(deleted, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {deleted:?}"
    );
    let listed = list_open_bills_scoped(&bridge.ctx(), "bad-token").await;
    assert!(
        matches!(listed, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {listed:?}"
    );

    // A plain hold round-trips through the by-id doors and is gone after
    // the delete — the happy path beside the ghost answers above.
    let held = hold_cart_scoped(
        &bridge.ctx(),
        "tok",
        HoldCartArgs {
            label: "Table 9".into(),
            cart_data: r#"{"lines":[]}"#.into(),
            item_count: 1,
            total_minor: 1000,
            currency: "USD".into(),
            bill_type: "hold".into(),
            customer_name: None,
            deduction_location_id: None,
        },
    )
    .await
    .unwrap();
    let got = get_held_cart_scoped(&bridge.ctx(), "tok", held.id.clone())
        .await
        .unwrap()
        .expect("the held cart reads back by id");
    assert_eq!(got.label, "Table 9");
    assert_eq!(got.bill_type, "hold");
    delete_held_cart_scoped(&bridge.ctx(), "tok", held.id.clone())
        .await
        .unwrap();
    let gone = get_held_cart_scoped(&bridge.ctx(), "tok", held.id)
        .await
        .unwrap();
    assert!(gone.is_none(), "a deleted held cart reads as missing");
}

#[tokio::test]
async fn add_line_refuses_ghost_cart_negative_price_and_currency_mismatch() {
    let bridge = owner_bridge("s-add-line-refusals");
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let add = |cart_id: CartId, unit_price_minor: i64, currency: Option<&str>| AddLineArgs {
        cart_id,
        sku: Sku::new("POS15-ITEM"),
        qty: 1,
        unit_price_minor,
        unit_price_currency: currency.map(str::to_owned),
        course: None,
        modifiers_json: None,
        note: None,
    };

    let ghost = add_line_scoped(&bridge.ctx(), "tok", add(CartId::new(), 1000, None)).await;
    assert!(
        matches!(ghost, Err(BridgeError::Invalid(_))),
        "adding to a ghost cart must be refused, got {ghost:?}"
    );

    let negative = add_line_scoped(&bridge.ctx(), "tok", add(started.cart_id, -1, None))
        .await
        .expect_err("a negative unit price must be refused");
    match negative {
        BridgeError::Invalid(message) => assert!(
            message.contains(">= 0"),
            "the refusal must name the rule, got {message}"
        ),
        other => panic!("expected Invalid, got {other:?}"),
    }

    // The line's own currency crosses the wire so this mismatch is refused
    // by the cart instead of being silently re-stamped to USD.
    let mismatch = add_line_scoped(
        &bridge.ctx(),
        "tok",
        add(started.cart_id, 1000, Some("EUR")),
    )
    .await;
    assert!(
        matches!(mismatch, Err(BridgeError::Invalid(_))),
        "a cross-currency line must be refused, got {mismatch:?}"
    );

    let bad_token =
        add_line_scoped(&bridge.ctx(), "bad-token", add(started.cart_id, 1000, None)).await;
    assert!(
        matches!(bad_token, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token:?}"
    );
    let bad_token_start = start_sale_scoped(
        &bridge.ctx(),
        "bad-token",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await;
    assert!(
        matches!(bad_token_start, Err(BridgeError::InvalidSession)),
        "an unknown token must be refused, got {bad_token_start:?}"
    );

    assert!(
        load_cart(&bridge, "s-add-line-refusals", &started.cart_id)
            .lines()
            .is_empty(),
        "no refused add may leave a line behind"
    );
}

// ── Slice 19c: checkout doors (serial/invoice, plugin errors, refusals) ──

#[test]
fn slice19c_resolve_plugin_discount_refuses_out_of_range_percents() {
    use super::checkout::resolve_plugin_discount;

    let hook = |percent: i64, label: Option<&str>| {
        Some(kasirmu_lua::DiscountResult {
            percent,
            label: label.map(str::to_owned),
        })
    };
    let queued = |percent: i64, target: &str| {
        vec![kasirmu_plugin::manager::PendingDiscount {
            plugin_id: "slice19c".into(),
            target: target.into(),
            percent,
        }]
    };

    // Both doors validate 0..=100 before the u8 narrowing: 150 must
    // refuse, never truncate to a valid-looking percent, and a negative
    // must refuse rather than wrap.
    for percent in [101, 150, -1] {
        let err = resolve_plugin_discount(hook(percent, None), vec![]).unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(ref m)
                if m.contains(&format!("Lua returned invalid discount percent: {percent}"))),
            "hook percent {percent} must refuse, got {err:?}"
        );
        let err = resolve_plugin_discount(None, queued(percent, "cart")).unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(ref m)
                if m.contains(&format!("Plugin returned invalid discount percent: {percent}"))),
            "queued percent {percent} must refuse, got {err:?}"
        );
    }
    // The percent check precedes the target check: an out-of-range
    // line-targeted discount reports the percent, the first defect.
    let err = resolve_plugin_discount(None, queued(150, "line:SKU-1")).unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.contains("invalid discount percent")),
        "got {err:?}"
    );

    // Boundaries and labels: 0 and 100 are honoured, an unlabelled hook
    // discount and a queued discount both take the human label, and a
    // hook label is kept verbatim.
    assert_eq!(
        resolve_plugin_discount(hook(0, None), vec![]).unwrap(),
        Some((0, "Lua Rule".into()))
    );
    assert_eq!(
        resolve_plugin_discount(hook(100, Some("House")), vec![]).unwrap(),
        Some((100, "House".into()))
    );
    assert_eq!(
        resolve_plugin_discount(None, queued(25, "cart")).unwrap(),
        Some((25, "Lua Rule".into()))
    );
    assert_eq!(resolve_plugin_discount(None, vec![]).unwrap(), None);
}

#[test]
fn slice19c_stamp_tender_states_defaults_and_preserves_explicit() {
    use super::checkout::stamp_tender_states;

    let mut splits = vec![
        tender_split("cash", 100),
        tender_split("CASH", 100),
        tender_split("card", 100),
        tender_split("credit", 100),
        tender_split("open_bill", 100),
        tender_split("pay_later", 100),
    ];
    // A card leg the gateway already corroborated, and one whose state
    // the caller stated explicitly: the stamp must not overwrite either.
    let mut corroborated = tender_split("card", 100);
    corroborated.gateway_reference = Some("gw-19c".into());
    splits.push(corroborated);
    let mut explicit = tender_split("card", 100);
    explicit.gateway_status = Some("settled".into());
    splits.push(explicit);

    stamp_tender_states(&mut splits);
    let states: Vec<Option<&str>> = splits.iter().map(|s| s.gateway_status.as_deref()).collect();
    assert_eq!(
        states,
        vec![
            Some("settled"),     // cash is settled at record time
            Some("settled"),     // method casing does not change that
            Some("unconfirmed"), // uncorroborated electronic tender
            Some("pending"),     // deferred methods
            Some("pending"),
            Some("pending"),
            Some("confirmed"), // gateway reference corroborates
            Some("settled"),   // explicit state preserved
        ]
    );
}

#[tokio::test]
async fn slice19c_complete_sale_serial_numbers_and_invoice_document_kind() {
    let bridge = replay_guard_bridge();

    let settle = |cart_id: CartId, document_kind: Option<&str>| {
        let ctx = bridge.ctx();
        let document_kind = document_kind.map(str::to_owned);
        async move {
            complete_sale_scoped(
                &ctx,
                "replay-tok",
                CompleteSaleScopedArgs {
                    cart_id,
                    payment_method: "CASH".into(),
                    tendered_minor: Some(5000),
                    customer_id: None,
                    payment_splits: None,
                    customer_name: Some("Walk-in".into()),
                    serial_numbers: Some(vec![
                        SerialNumberArg {
                            sku: "REPLAY-COFFEE".into(),
                            serial: "SN-19C-1".into(),
                        },
                        SerialNumberArg {
                            sku: "NO-SUCH-SKU".into(),
                            serial: "SN-19C-GHOST".into(),
                        },
                    ]),
                    base_currency: None,
                    base_total_minor: None,
                    tender_rate_millionths: None,
                    tip_minor: None,
                    service_charge_minor: None,
                    promotion_ids: None,
                    attempt_id: None,
                    tax_estimated: None,
                    document_kind,
                },
            )
            .await
        }
    };

    // No legal entity / invoice sequence is configured yet: asking for
    // an invoice must not fail the sale (the number is best-effort at
    // this door), and it must not mint one either.
    let first = settle(bridge_cart_350(&bridge).await, Some("invoice"))
        .await
        .unwrap();
    assert!(
        first
            .statutory_number
            .as_deref()
            .is_none_or(|n| !n.starts_with("TAX-INV/")),
        "no invoice sequence configured, no invoice number: {:?}",
        first.statutory_number
    );
    {
        let store_conn = bridge
            .db_manager()
            .open_store("store-replay-guard")
            .unwrap();
        let db = store_conn.lock().unwrap();
        let serial: Option<String> = db
            .query_row(
                "SELECT serial_number FROM sale_lines WHERE sale_id = ?1",
                rusqlite::params![first.sale_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            serial.as_deref(),
            Some("SN-19C-1"),
            "the matching line carries its captured serial; the ghost SKU is ignored"
        );
        let payment: (String, Option<String>, Option<String>) = db
            .query_row(
                "SELECT method, gateway_reference, gateway_status FROM payments WHERE sale_id = ?1",
                rusqlite::params![first.sale_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(payment.0, "cash", "the header method is stored lowercased");
        assert_eq!(payment.1.as_deref(), Some("Walk-in"));
        assert_eq!(payment.2.as_deref(), Some("settled"));
    }

    // Configure the entity + invoice sequence at the resolved primary
    // location. No receipt sequence exists, so the deduction claims no
    // statutory number and the invoice claim is the one that lands.
    {
        let store_conn = bridge
            .db_manager()
            .open_store("store-replay-guard")
            .unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO legal_entities (id, tenant_id, name, legal_name,
                    registration_number, tax_id, status, country_code, locale,
                    timezone, currency, created_at, updated_at)
             VALUES ('ent-19c', 'default', 'Ent 19c', '', '', '', 'active', 'ID', '', '', '',
                     '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z');
             INSERT INTO locations (id, name, address, tax_id, currency, timezone, locale,
                                    is_primary, legal_entity_id, created_at, updated_at)
             VALUES ('replay-location', 'Replay Location', '', '', 'USD', 'UTC', '', 0,
                     'ent-19c', '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z');",
        )
        .unwrap();
        Store::new(&db)
            .upsert_document_number_sequence(
                "ent-19c",
                "invoice",
                "TAX-INV/",
                kasirmu_core::db::fiscal::ResetPeriod::Never,
                5,
                "2026-09-01T00:00:00.000Z",
            )
            .unwrap();
    }

    let invoiced = settle(bridge_cart_350(&bridge).await, Some("invoice"))
        .await
        .unwrap();
    assert_eq!(
        invoiced.statutory_number.as_deref(),
        Some("TAX-INV/00001"),
        "document_kind invoice claims the invoice sequence"
    );

    // A receipt-kind sale does not consume the invoice counter.
    let receipt = settle(bridge_cart_350(&bridge).await, Some("receipt"))
        .await
        .unwrap();
    assert!(
        receipt
            .statutory_number
            .as_deref()
            .is_none_or(|n| !n.starts_with("TAX-INV/")),
        "receipt kind must not claim an invoice number: {:?}",
        receipt.statutory_number
    );
    let invoiced2 = settle(bridge_cart_350(&bridge).await, Some("invoice"))
        .await
        .unwrap();
    assert_eq!(
        invoiced2.statutory_number.as_deref(),
        Some("TAX-INV/00002"),
        "the invoice counter advanced only for invoice-kind sales"
    );
}

fn slice19c_shortfall_args(
    lines: Vec<CartLineData>,
    currency: &str,
) -> CompleteSaleWithResolvedShortfallsArgs {
    CompleteSaleWithResolvedShortfallsArgs {
        cart_id: CartId::new(),
        payment_method: "cash".into(),
        tendered_minor: Some(5000),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines,
        total_minor: 350,
        currency: currency.into(),
        discount_percent: 0,
        discount_label: None,
        promotion_ids: None,
        resolutions: vec![],
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: None,
        service_charge_minor: None,
        attempt_id: None,
    }
}

fn slice19c_line(qty: i64, unit_price_currency: Option<&str>) -> CartLineData {
    CartLineData {
        sku: "REPLAY-COFFEE".into(),
        qty,
        unit_price_minor: 350,
        unit_price_currency: unit_price_currency.map(str::to_owned),
        course: None,
        modifiers_json: None,
        note: None,
    }
}

#[tokio::test]
async fn slice19c_shortfall_door_refuses_unpriceable_reconstructions() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // The reconstructed basket is caller-supplied: every way it can be
    // unpriceable refuses as Invalid before a sale row exists — never
    // a panic, never a silently re-stamped currency.
    let cases: Vec<(CompleteSaleWithResolvedShortfallsArgs, &str)> = vec![
        (
            slice19c_shortfall_args(vec![slice19c_line(1, None)], "US"),
            "invalid currency code",
        ),
        (
            slice19c_shortfall_args(vec![slice19c_line(0, None)], "USD"),
            "qty must be positive",
        ),
        (
            slice19c_shortfall_args(vec![slice19c_line(-2, None)], "USD"),
            "qty must be positive",
        ),
        (
            slice19c_shortfall_args(vec![slice19c_line(1, Some("XX"))], "USD"),
            "invalid unit price currency",
        ),
        (
            slice19c_shortfall_args(vec![slice19c_line(1, Some("EUR"))], "USD"),
            "currency",
        ),
    ];
    for (args, needle) in cases {
        let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(ref m) if m.to_lowercase().contains(needle)),
            "expected Invalid containing {needle:?}, got {err:?}"
        );
    }
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let sales: i64 = db
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(sales, 0, "no refused reconstruction may write a sale");
}

#[tokio::test]
async fn slice19c_shortfall_door_carries_line_and_tender_fields() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // The retry door rebuilds the basket from the request body, so the
    // fields the first submission carried — course (normalized),
    // modifiers, discount label, tip, service charge — must survive
    // the reconstruction onto the persisted sale. (The line note is
    // accepted by the reconstruction; it is a kitchen note and is not
    // persisted on the sale line.)
    let mut args = slice19c_shortfall_args(
        vec![CartLineData {
            sku: "REPLAY-COFFEE".into(),
            qty: 1,
            unit_price_minor: 350,
            unit_price_currency: None,
            course: Some(" drinks ".into()),
            modifiers_json: Some("[\"extra shot\"]".into()),
            note: Some("no onion".into()),
        }],
        "USD",
    );
    args.discount_percent = 10;
    args.discount_label = Some("Senior".into());
    args.tip_minor = Some(25);
    args.service_charge_minor = Some(15);
    args.customer_name = Some("Walk-in".into());
    let settled = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap();

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let line: (Option<String>, Option<String>) = db
        .query_row(
            "SELECT course, modifiers_json FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![settled.sale_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(line.0.as_deref(), Some("beverage"), "course is normalized");
    assert_eq!(line.1.as_deref(), Some("[\"extra shot\"]"));
    let sale: (i64, Option<String>, i64, i64) = db
        .query_row(
            "SELECT discount_percent, discount_label, tip_minor, service_charge_minor \
             FROM sales WHERE id = ?1",
            rusqlite::params![settled.sale_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(sale, (10, Some("Senior".into()), 25, 15));
}

#[tokio::test]
async fn slice19c_unknown_promotion_refuses_both_checkout_doors_without_a_sale() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // A promotion id the engine cannot resolve refuses at BOTH doors;
    // neither may settle at the undiscounted total as if the caller
    // had not asked for the promotion.
    let cart_id = bridge_cart_350(&bridge).await;
    let err = complete_sale_scoped(
        &ctx,
        "replay-tok",
        CompleteSaleScopedArgs {
            cart_id,
            payment_method: "cash".into(),
            tendered_minor: Some(5000),
            customer_id: None,
            payment_splits: None,
            customer_name: None,
            serial_numbers: None,
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            promotion_ids: Some(vec!["ghost-promo".into()]),
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
    .unwrap_err();
    assert!(
        format!("{err}").contains("ghost-promo"),
        "the main door names the unresolvable promotion, got {err:?}"
    );

    let mut args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    args.promotion_ids = Some(vec!["ghost-promo".into()]);
    let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap_err();
    assert!(
        format!("{err}").contains("ghost-promo"),
        "the shortfall door names the unresolvable promotion, got {err:?}"
    );

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let sales: i64 = db
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        sales, 0,
        "a refused promotion writes no sale at either door"
    );
}

#[tokio::test]
async fn slice19c_complete_sale_ghost_cart_and_missing_permission_refuse() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    let err = settle_replay_cart(&bridge, "replay-tok", CartId::new(), None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.contains("cart not found")),
        "a ghost cart refuses as Invalid, got {err:?}"
    );

    // audit:view is not sales:process — both checkout doors deny
    // before touching a cart or a basket.
    let auditor = bridge
        .token_granting(kasirmu_core::permissions::AUDIT_VIEW)
        .await;
    let err = settle_replay_cart(&bridge, &auditor, CartId::new(), None)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the main door denies without sales:process, got {err:?}"
    );
    let err = complete_sale_with_resolved_shortfalls_scoped(
        &ctx,
        &auditor,
        slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD"),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the shortfall door denies without sales:process, got {err:?}"
    );
}

#[tokio::test]
async fn slice19c_plugin_hook_errors_refuse_checkout() {
    // A validate_order hook that ERRORS (rather than returning a
    // refusal list) is an Internal refusal, not a pass.
    let dir = plugin_dir(
        "validator-boom",
        "function validate_order(lines, total_minor, currency)\n    error(\"boom-validate\")\nend\n",
        &["cart:read"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-validate-boom",
        "user-plugin-validate-boom",
        &["sales:process"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let err = settle_plugin_gate_cart(&ctx).await.unwrap_err();
    assert!(
        format!("{err}").contains("boom-validate"),
        "the hook error surfaces, got {err:?}"
    );

    // A legacy apply_discount hook returning an out-of-range percent
    // is dropped fail-safe at the Lua parse site (LUA-2): the sale
    // settles UNDISCOUNTED, never at a truncated percent. The
    // resolve_plugin_discount range check behind it is defence in
    // depth, pinned directly above.
    let dir = plugin_dir(
        "discounter-150",
        "function apply_discount(lines)\n    return { percent = 150 }\nend\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-discount-150",
        "user-plugin-discount-150",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let settled = settle_plugin_gate_cart(&ctx).await.unwrap();
    assert_eq!(
        settled.total.map(|m| m.minor_units),
        Some(1000),
        "an out-of-range hook percent discounts nothing"
    );

    // The queued door validates at the oz.apply_discount binding: an
    // out-of-range percent errors inside the hook and refuses the sale.
    let dir = plugin_dir(
        "queuer-150",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 150)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-queue-150",
        "user-plugin-queue-150",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let err = settle_plugin_gate_cart(&ctx).await.unwrap_err();
    assert!(
        format!("{err}").contains("percent must be between 0 and 100"),
        "got {err:?}"
    );

    // A calc_line_tax hook that errors refuses the sale rather than
    // silently taxing at the DB rate.
    let dir = plugin_dir(
        "taxer-boom",
        "function calc_line_tax(sku, qty, unit_price_minor, currency)\n    error(\"boom-tax\")\nend\n",
        &["tax:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-tax-boom",
        "user-plugin-tax-boom",
        &["sales:process"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let err = settle_plugin_gate_cart(&ctx).await.unwrap_err();
    assert!(
        format!("{err}").contains("boom-tax"),
        "the tax hook error surfaces, got {err:?}"
    );
}

// ── Slice 20d: cart doors (catalog variants, lock, course, publish) ──

#[tokio::test]
async fn s20d_catalog_variant_prices_gate_add_line() {
    // A variant with no price of its own sells at the PARENT price
    // (`product_variants.price_minor` NULL means "use parent price"), and a
    // priced variant sells at its own price. Either way a process-only
    // cashier adding below that catalog price needs SALES_OVERRIDE_PRICE;
    // at the catalog price the add is ordinary work.
    let bridge = bridge_with_permissions(
        "role-s20d-variant",
        "user-s20d-variant",
        &["sales:process"],
        "s20d-variant",
    );
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    {
        let conn = bridge.ctx().db_manager.open_store("s20d-variant").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                 VALUES ('s20d-parent', 'S20D-PARENT', 'Parent', 1000, 'USD', 'retail');
             INSERT INTO product_variants (id, parent_sku, name, sku, price_minor, currency)
                 VALUES ('s20d-var-free', 'S20D-PARENT', 'Plain', 'S20D-PLAIN', NULL, NULL),
                        ('s20d-var-priced', 'S20D-PARENT', 'Large', 'S20D-LARGE', 1500, 'USD');",
        )
        .unwrap();
        let store = Store::new(&db);
        assert_eq!(
            catalog_unit_price(&store, "S20D-PLAIN")
                .unwrap()
                .map(|m| m.minor_units),
            Some(1000),
            "an unpriced variant inherits the parent catalog price"
        );
        assert_eq!(
            catalog_unit_price(&store, "S20D-LARGE")
                .unwrap()
                .map(|m| m.minor_units),
            Some(1500),
            "a priced variant uses its own catalog price"
        );
        assert_eq!(
            catalog_unit_price(&store, "S20D-GHOST").unwrap(),
            None,
            "an unknown SKU has no catalog price"
        );
    }
    let add = |sku: &str, unit_price_minor: i64| AddLineArgs {
        cart_id: started.cart_id,
        sku: Sku::new(sku),
        qty: 1,
        unit_price_minor,
        unit_price_currency: None,
        course: None,
        modifiers_json: None,
        note: None,
    };
    for (sku, price) in [("S20D-PLAIN", 1), ("S20D-LARGE", 1000)] {
        let err = add_line_scoped(&bridge.ctx(), "tok", add(sku, price))
            .await
            .expect_err("below-catalog variant add must need override permission");
        assert!(
            matches!(err, BridgeError::PermissionDenied(ref m) if m.contains("sales:override_price")),
            "{sku} at {price} must be PermissionDenied, got {err:?}"
        );
    }
    assert!(
        load_cart(&bridge, "s20d-variant", &started.cart_id)
            .lines()
            .is_empty(),
        "refused variant adds leave no lines behind"
    );
    add_line_scoped(&bridge.ctx(), "tok", add("S20D-PLAIN", 1000))
        .await
        .unwrap();
    add_line_scoped(&bridge.ctx(), "tok", add("S20D-LARGE", 1500))
        .await
        .unwrap();
    assert_eq!(
        load_cart(&bridge, "s20d-variant", &started.cart_id).line_count(),
        2
    );
}

#[tokio::test]
async fn s20d_add_line_without_deduction_lock_refused() {
    // A cart persisted without the ADR-19 deduction-location lock (never
    // created via start_sale_scoped) must refuse add_line, not silently
    // deduct from an unchosen location.
    let bridge = owner_bridge("s20d-no-lock");
    let cart = kasirmu_core::Cart::new("USD".parse::<Currency>().unwrap());
    let cart_id = cart.id();
    {
        let conn = bridge.ctx().db_manager.open_store("s20d-no-lock").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db).save_active_cart(&cart, None).unwrap();
    }
    let err = add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id,
            sku: Sku::new("S20D-ITEM"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .expect_err("a cart with no deduction lock must refuse add_line");
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.contains("deduction location lock")),
        "got {err:?}"
    );
    assert_eq!(load_cart(&bridge, "s20d-no-lock", &cart_id).lines(), []);
}

#[tokio::test]
async fn s20d_start_sale_invalid_stored_default_currency_refused() {
    // The empty-currency arm reads the store default; a corrupt stored
    // default must refuse as Invalid, not fall back to USD or panic, and
    // must not persist a cart.
    let bridge = owner_bridge("s20d-bad-default");
    {
        let conn = bridge
            .ctx()
            .db_manager
            .open_store("s20d-bad-default")
            .unwrap();
        let db = conn.lock().unwrap();
        // Seed the corrupt row directly: the typed setter now refuses
        // malformed codes, so only a legacy/hand-edited row can hold one.
        db.execute(
            "INSERT INTO settings (key, value) VALUES ('currency.default', 'NOT-A-CODE') \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [],
        )
        .unwrap();
    }
    let err = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: String::default(),
        },
    )
    .await
    .expect_err("a corrupt stored default currency must be refused");
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.contains("invalid default currency")),
        "got {err:?}"
    );
    let conn = bridge
        .ctx()
        .db_manager
        .open_store("s20d-bad-default")
        .unwrap();
    let db = conn.lock().unwrap();
    let carts: i64 = db
        .query_row("SELECT COUNT(*) FROM active_carts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(carts, 0, "a refused start persists no cart");
}

#[tokio::test]
async fn s20d_start_sale_needs_sales_process_and_creates_nothing() {
    let bridge = bridge_with_permissions(
        "role-s20d-view",
        "user-s20d-view",
        &["sales:view"],
        "s20d-view",
    );
    let err = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .expect_err("starting a sale must need SALES_PROCESS");
    assert!(
        matches!(err, BridgeError::PermissionDenied(ref m) if m.contains("sales:process")),
        "got {err:?}"
    );
    let conn = bridge.ctx().db_manager.open_store("s20d-view").unwrap();
    let db = conn.lock().unwrap();
    let carts: i64 = db
        .query_row("SELECT COUNT(*) FROM active_carts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(carts, 0);
}

#[tokio::test]
async fn s20d_publish_course_fired_success_and_permission_gate() {
    let bridge = owner_bridge("s20d-publish");
    {
        let conn = bridge.ctx().db_manager.open_store("s20d-publish").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
             VALUES ('s20d-sale', 'completed', 2000, 'USD', 2,
                     '2026-12-26T00:00:00.000Z', '2026-12-26T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    // Legacy course name normalizes; items ride along; display number kept.
    publish_course_fired_scoped(
        &bridge.ctx(),
        "tok",
        PublishCourseFiredArgs {
            sale_id: "s20d-sale".into(),
            course_id: "drinks".into(),
            display_number: Some(7),
            items: vec![PublishCourseFiredItem {
                sku: "S20D-TEA".into(),
                qty: 2,
                name: "Tea".into(),
            }],
        },
    )
    .await
    .unwrap();
    // An empty item list for a real sale is a no-op publish, not an error.
    publish_course_fired_scoped(
        &bridge.ctx(),
        "tok",
        PublishCourseFiredArgs {
            sale_id: "s20d-sale".into(),
            course_id: "main".into(),
            display_number: None,
            items: vec![],
        },
    )
    .await
    .unwrap();

    let view_only = bridge_with_permissions(
        "role-s20d-publish-view",
        "user-s20d-publish-view",
        &["sales:view"],
        "s20d-publish-view",
    );
    let err = publish_course_fired_scoped(
        &view_only.ctx(),
        "tok",
        PublishCourseFiredArgs {
            sale_id: "s20d-sale".into(),
            course_id: "main".into(),
            display_number: None,
            items: vec![],
        },
    )
    .await
    .expect_err("publishing a fired course must need SALES_PROCESS");
    assert!(
        matches!(err, BridgeError::PermissionDenied(ref m) if m.contains("sales:process")),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s20d_add_line_persists_course_modifiers_note_and_integer_total() {
    let bridge = owner_bridge("s20d-line-fields");
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    let added = add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("S20D-TEA"),
            qty: 3,
            unit_price_minor: 333,
            unit_price_currency: None,
            course: Some("drinks".into()),
            modifiers_json: Some(r#"[{"name":"less sugar"}]"#.into()),
            note: Some("less ice".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        added.line_total.map(|m| m.minor_units),
        Some(999),
        "3 x 333 minor units, integer arithmetic"
    );
    // Blank course/modifiers/note normalize to absent, never empty strings.
    add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("S20D-CAKE"),
            qty: 1,
            unit_price_minor: 500,
            unit_price_currency: None,
            course: Some("  ".into()),
            modifiers_json: Some("  ".into()),
            note: Some("".into()),
        },
    )
    .await
    .unwrap();
    let cart = load_cart(&bridge, "s20d-line-fields", &started.cart_id);
    assert_eq!(cart.lines()[0].course.as_deref(), Some("beverage"));
    assert_eq!(
        cart.lines()[0].modifiers_json.as_deref(),
        Some(r#"[{"name":"less sugar"}]"#)
    );
    assert_eq!(cart.lines()[0].note.as_deref(), Some("less ice"));
    assert_eq!(cart.lines()[1].course, None);
    assert_eq!(cart.lines()[1].modifiers_json, None);
    assert_eq!(cart.lines()[1].note, None);
    assert_eq!(cart.total().map(|m| m.minor_units), Some(1499));
}

#[tokio::test]
async fn s20d_set_line_course_status_normalization_and_clear() {
    let bridge = owner_bridge("s20d-course-status");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;
    let set = |course: Option<&str>, status: Option<&str>| SetLineCourseArgs {
        cart_id,
        line_id,
        course: course.map(str::to_owned),
        coursing_status: status.map(str::to_owned),
    };
    // Explicit status is trimmed/lowercased.
    set_line_course_scoped(&bridge.ctx(), "tok", set(Some("main"), Some(" FIRED ")))
        .await
        .unwrap();
    let cart = load_cart(&bridge, "s20d-course-status", &cart_id);
    assert_eq!(cart.lines()[0].coursing_status.as_deref(), Some("fired"));
    // A blank explicit status clears the status but keeps the course.
    set_line_course_scoped(&bridge.ctx(), "tok", set(Some("main"), Some("  ")))
        .await
        .unwrap();
    let cart = load_cart(&bridge, "s20d-course-status", &cart_id);
    assert_eq!(cart.lines()[0].course.as_deref(), Some("main"));
    assert_eq!(cart.lines()[0].coursing_status, None);
    // Clearing the course clears the status even when a status is sent
    // alongside (the args contract: "When course is cleared, coursing
    // status is cleared") — a fired status must not outlive its course.
    set_line_course_scoped(&bridge.ctx(), "tok", set(Some("main"), Some("fired")))
        .await
        .unwrap();
    set_line_course_scoped(&bridge.ctx(), "tok", set(Some(""), Some("fired")))
        .await
        .unwrap();
    let cart = load_cart(&bridge, "s20d-course-status", &cart_id);
    assert_eq!(cart.lines()[0].course, None);
    assert_eq!(
        cart.lines()[0].coursing_status,
        None,
        "a cleared course must not keep a coursing status"
    );
}

#[tokio::test]
async fn s20d_discount_hundred_percent_label_and_clear() {
    let bridge = owner_bridge("s20d-discount-100");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 100,
            label: Some("Staff meal".into()),
        },
    )
    .await
    .unwrap();
    let cart = load_cart(&bridge, "s20d-discount-100", &cart_id);
    assert_eq!(cart.discount_percent(), 100);
    assert_eq!(cart.discount_label(), Some("Staff meal"));
    assert_eq!(
        cart.total().map(|m| m.minor_units),
        Some(0),
        "100% discount zeroes the payable, never negative"
    );
    // Clearing with 0 also drops the label, even if one is sent.
    set_cart_discount_scoped(
        &bridge.ctx(),
        "tok",
        SetCartDiscountScopedArgs {
            cart_id,
            percent: 0,
            label: Some("Staff meal".into()),
        },
    )
    .await
    .unwrap();
    let cart = load_cart(&bridge, "s20d-discount-100", &cart_id);
    assert_eq!(cart.discount_percent(), 0);
    assert_eq!(cart.discount_label(), None);
    assert_eq!(cart.total().map(|m| m.minor_units), Some(1000));
}

#[tokio::test]
async fn s20d_compute_cart_tax_nonzero_exclusive_integer() {
    let bridge = owner_bridge("s20d-tax");
    {
        let conn = bridge.ctx().db_manager.open_store("s20d-tax").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db)
            .create_tax_rate("VAT 11%", 1100, true, false)
            .unwrap();
    }
    let tax = compute_cart_tax_scoped(
        &bridge.ctx(),
        "tok",
        vec![kasirmu_core::db::CartLineTaxInput {
            sku: "S20D-ITEM".into(),
            qty: 2,
            unit_price_minor: 1000,
        }],
        "USD".into(),
    )
    .await
    .unwrap();
    assert_eq!(tax.tax_minor, 220, "11% of 2000 minor units");
    assert!(tax.has_exclusive, "the seeded rate is exclusive");
}

#[tokio::test]
async fn s20d_override_price_extreme_minor_units() {
    // The money ceiling (MONEY-BOUNDS) bounds the override door: one
    // minor unit above it refuses and leaves the line untouched,
    // while the ceiling itself is a legitimate extreme price that
    // persists verbatim.
    let cap = foundation::money::MAX_MINOR_UNITS;
    let bridge = owner_bridge("s20d-override-extreme");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;
    let err = override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: cap + 1,
        },
    )
    .await
    .expect_err("an over-ceiling override price must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("exceeds the maximum")),
        "expected the ceiling Invalid, got {err:?}"
    );
    let cart = load_cart(&bridge, "s20d-override-extreme", &cart_id);
    assert_eq!(
        cart.lines()[0].overridden_price.map(|m| m.minor_units),
        None,
        "the refused override leaves the line unoverridden"
    );

    override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: cap,
        },
    )
    .await
    .unwrap();
    let cart = load_cart(&bridge, "s20d-override-extreme", &cart_id);
    assert_eq!(
        cart.lines()[0].overridden_price.map(|m| m.minor_units),
        Some(cap),
        "the ceiling price persists verbatim in minor units"
    );
    assert_eq!(
        cart.lines()[0].total().map(|m| m.minor_units),
        Some(cap),
        "qty 1 x the ceiling is representable"
    );
}

// ── Slice 22c: checkout doors (shortfall reconstruction guards) ─────

fn slice22c_sales_count(bridge: &crate::testing::TestBridge) -> i64 {
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    db.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap()
}

#[tokio::test]
async fn slice22c_shortfall_door_persists_serial_numbers() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // The retry door accepts the same serial capture as the main
    // door, so a serial-tracked item settled after a stock resolution
    // must carry its serial onto the sale line — not silently drop
    // the capture the cashier made.
    let mut args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    args.serial_numbers = Some(vec![
        SerialNumberArg {
            sku: "REPLAY-COFFEE".into(),
            serial: "SN-22C-1".into(),
        },
        SerialNumberArg {
            sku: "NO-SUCH-SKU".into(),
            serial: "SN-22C-GHOST".into(),
        },
    ]);
    let settled = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap();

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let serial: Option<String> = db
        .query_row(
            "SELECT serial_number FROM sale_lines WHERE sale_id = ?1",
            rusqlite::params![settled.sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        serial.as_deref(),
        Some("SN-22C-1"),
        "the matching line carries its captured serial; the ghost SKU is ignored"
    );
}

#[tokio::test]
async fn slice22c_shortfall_door_refuses_negative_price_blank_sku_and_empty_lines() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // A negative-priced ghost line beside a catalog line is a discount
    // no gate approved: add_line refuses a negative unit price at
    // creation, so the reconstruction door must refuse one too —
    // otherwise 350 of coffee settles for 50.
    let negative = slice19c_shortfall_args(
        vec![
            slice19c_line(1, None),
            CartLineData {
                sku: "GHOST-CREDIT".into(),
                qty: 1,
                unit_price_minor: -300,
                unit_price_currency: None,
                course: None,
                modifiers_json: None,
                note: None,
            },
        ],
        "USD",
    );
    // A blank SKU reaches `Sku::new`, which panics on empty input:
    // an IPC caller's bad line must be an error, never a panic
    // (the F08 shape the qty guard already covers).
    let blank_sku = slice19c_shortfall_args(
        vec![CartLineData {
            sku: "   ".into(),
            qty: 1,
            unit_price_minor: 100,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        }],
        "USD",
    );
    // No lines at all is not a sale: the preview door refuses an
    // empty cart, and this door must not mint a zero sale instead.
    let empty = slice19c_shortfall_args(vec![], "USD");

    for (args, needle) in [
        (negative, "unit price"),
        (blank_sku, "sku"),
        (empty, "empty"),
    ] {
        let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(ref m) if m.to_lowercase().contains(needle)),
            "expected Invalid containing {needle:?}, got {err:?}"
        );
    }
    assert_eq!(
        slice22c_sales_count(&bridge),
        0,
        "no refused reconstruction may write a sale"
    );
}

#[tokio::test]
async fn slice22c_complete_sale_empty_cart_refuses_and_keeps_the_cart() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    let started = start_sale_scoped(
        &ctx,
        "replay-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();

    // Settling a cart with no lines refuses as Invalid, and the cart
    // survives the refusal so the cashier can keep ringing into it —
    // a second settle answers the same refusal, not "cart not found".
    for _ in 0..2 {
        let err = settle_replay_cart(&bridge, "replay-tok", started.cart_id, None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::Invalid(ref m) if m.to_lowercase().contains("empty")),
            "empty cart must refuse as empty, got {err:?}"
        );
    }
    assert_eq!(slice22c_sales_count(&bridge), 0);
}

#[tokio::test]
async fn slice22c_shortfall_negative_discount_percent_clamps_to_no_discount() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // A negative discount percent is clamped to zero at this door
    // (the shared checkout clamp), never turned into a surcharge on
    // top of the catalog total.
    let mut args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    args.discount_percent = -50;
    let settled = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap();
    assert_eq!(
        settled.total.map(|m| m.minor_units),
        Some(350),
        "negative discount settles at the undiscounted total"
    );

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let stored: i64 = db
        .query_row(
            "SELECT discount_percent FROM sales WHERE id = ?1",
            rusqlite::params![settled.sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, 0, "no discount is stamped for a negative percent");
}

#[tokio::test]
async fn slice22c_complete_sale_tax_estimated_claim_stamps_the_note() {
    let bridge = replay_guard_bridge();

    // F2-6: the client's tax-estimated claim crosses this door into
    // the persisted stamp (claim + core's computed tax); without the
    // claim no stamp is written.
    let settle = |cart_id: CartId, tax_estimated: Option<bool>| {
        let ctx = bridge.ctx();
        async move {
            complete_sale_scoped(
                &ctx,
                "replay-tok",
                CompleteSaleScopedArgs {
                    cart_id,
                    payment_method: "cash".into(),
                    tendered_minor: Some(5000),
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
                    attempt_id: None,
                    tax_estimated,
                    document_kind: None,
                },
            )
            .await
            .unwrap()
        }
    };

    let claimed = settle(bridge_cart_350(&bridge).await, Some(true)).await;
    let plain = settle(bridge_cart_350(&bridge).await, None).await;

    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    let note = |sale_id: &str| -> Option<String> {
        db.query_row(
            "SELECT tax_estimate_note FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |r| r.get(0),
        )
        .unwrap()
    };
    let claimed_note = note(&claimed.sale_id).expect("claimed estimate is stamped");
    assert!(
        claimed_note.contains("\"estimated\":true"),
        "stamp carries the claim: {claimed_note}"
    );
    assert!(
        claimed_note.contains("\"computed_tax\":"),
        "stamp carries core's computed tax: {claimed_note}"
    );
    assert_eq!(note(&plain.sale_id), None, "no claim, no stamp");
}

// ── Slice 23c: checkout doors (guard scan, empty splits, route, collision) ──

#[tokio::test]
async fn slice23c_shortfall_blank_sku_after_off_catalog_line_refuses_not_panics() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // The override scan used to `break` on the first off-catalog line,
    // so every later line skipped the blank-SKU guard and reached
    // `Sku::new`, which panics on empty input. A caller's bad line must
    // be an Invalid refusal wherever it sits in the basket.
    let mut off_catalog = slice19c_line(1, None);
    off_catalog.unit_price_minor = 300;
    let args = slice19c_shortfall_args(
        vec![
            off_catalog,
            CartLineData {
                sku: "   ".into(),
                qty: 1,
                unit_price_minor: 100,
                unit_price_currency: None,
                course: None,
                modifiers_json: None,
                note: None,
            },
        ],
        "USD",
    );
    let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.to_lowercase().contains("sku")),
        "blank SKU after an off-catalog line must refuse as Invalid, got {err:?}"
    );
    assert_eq!(slice22c_sales_count(&bridge), 0);
}

#[tokio::test]
async fn slice23c_shortfall_negative_price_after_off_catalog_line_refuses() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // Same scan, money side: a negative-priced ghost line after an
    // off-catalog line skipped the unit-price guard and reached core
    // as a -300 line total, instead of refusing as Invalid at the
    // door like the same line in first position.
    let mut off_catalog = slice19c_line(1, None);
    off_catalog.unit_price_minor = 300;
    let args = slice19c_shortfall_args(
        vec![
            off_catalog,
            CartLineData {
                sku: "GHOST-CREDIT".into(),
                qty: 1,
                unit_price_minor: -300,
                unit_price_currency: None,
                course: None,
                modifiers_json: None,
                note: None,
            },
        ],
        "USD",
    );
    let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", args)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(ref m) if m.to_lowercase().contains("unit price")),
        "negative price after an off-catalog line must refuse as Invalid, got {err:?}"
    );
    assert_eq!(slice22c_sales_count(&bridge), 0);
}

#[tokio::test]
async fn slice23c_empty_payment_splits_settle_as_single_tender_at_both_doors() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // `PaymentKind::stamped_method` documents `None`/empty splits as a
    // single tender whose leg the caller synthesizes from the header,
    // but both doors only synthesized on `None`: an explicit empty
    // list reached core as zero tenders and refused a sale the header
    // had already stamped as a single cash tender.
    let main = complete_sale_scoped(
        &ctx,
        "replay-tok",
        CompleteSaleScopedArgs {
            cart_id: bridge_cart_350(&bridge).await,
            payment_method: "CASH".into(),
            tendered_minor: Some(5000),
            customer_id: None,
            payment_splits: Some(vec![]),
            customer_name: Some("Walk-in".into()),
            serial_numbers: None,
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: None,
            service_charge_minor: None,
            promotion_ids: None,
            attempt_id: None,
            tax_estimated: None,
            document_kind: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(main.total.map(|m| m.minor_units), Some(350));

    let mut shortfall_args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    shortfall_args.payment_splits = Some(vec![]);
    shortfall_args.customer_name = Some("Walk-in".into());
    let shortfall =
        complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", shortfall_args)
            .await
            .unwrap();
    assert_eq!(shortfall.total.map(|m| m.minor_units), Some(350));

    // Each sale carries exactly the synthesized header leg, stamped as
    // a single tender — never the split marker, never zero payments.
    let store_conn = bridge
        .db_manager()
        .open_store("store-replay-guard")
        .unwrap();
    let db = store_conn.lock().unwrap();
    for sale_id in [&main.sale_id, &shortfall.sale_id] {
        let header: Option<String> = db
            .query_row(
                "SELECT payment_method FROM sales WHERE id = ?1",
                rusqlite::params![sale_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(header.as_deref(), Some("cash"), "single-tender stamp");
        let payments: Vec<(String, i64, Option<String>)> = db
            .prepare(
                "SELECT method, amount_minor, gateway_reference FROM payments \
                 WHERE sale_id = ?1",
            )
            .unwrap()
            .query_map(rusqlite::params![sale_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(
            payments,
            vec![("cash".to_string(), 350, Some("Walk-in".to_string()))],
            "the synthesized leg carries the header method, total and customer name"
        );
    }
}

#[tokio::test]
async fn slice23c_shortfall_retry_allocates_across_the_topology_route() {
    // The main door's route deduction is pinned by
    // `scoped_sale_deducts_from_topology_warehouse_not_pos_location`;
    // the shortfall door resolves the same route into stock locations,
    // but no test ever gave it a plan, so its allocation loop never
    // ran. Route head holds 1 of 3, the second warehouse the rest,
    // and a third instance bound to the head's location must not
    // double-count it.
    let store_id = "store-s23c-route";
    let global = crate::testing::temp_conn();
    let runtime_key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}");
    let route = |target: &str| {
        serde_json::json!({
            "source_instance_id": "pos-s23c",
            "target_instance_id": target,
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing"
        })
    };
    let runtime_plan = serde_json::json!({
        "routes": [route("wh-s23c-a"), route("wh-s23c-b"), route("wh-s23c-a2")]
    });
    kasirmu_core::Settings::set(&global, &runtime_key, &runtime_plan.to_string()).unwrap();
    {
        let identity_store = Store::new(&global);
        identity_store.seed_default_roles().unwrap();
        global
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                 VALUES ('s23c-user', 's23c-user', 'hash', 'S23c User', 'role-owner', 1, '2026-08-09T00:00:00Z', '2026-08-09T00:00:00Z')",
                [],
            )
            .unwrap();
    }
    let bridge = crate::testing::TestBridge::new().with_conn(global);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES ('store-s23c-route', 'S23c Route', 0);
             INSERT INTO inventory_locations (id, name, type) VALUES
                ('loc-s23c-pos', 'S23c POS', 'store'),
                ('loc-s23c-a', 'S23c Warehouse A', 'warehouse'),
                ('loc-s23c-b', 'S23c Warehouse B', 'warehouse');
             INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id) VALUES
                ('pos-s23c', 'restaurant-pos', 'store-s23c-route', 'S23c POS', 'loc-s23c-pos'),
                ('wh-s23c-a', 'warehouse', 'store-s23c-route', 'S23c WH A', 'loc-s23c-a'),
                ('wh-s23c-b', 'warehouse', 'store-s23c-route', 'S23c WH B', 'loc-s23c-b'),
                ('wh-s23c-a2', 'warehouse', 'store-s23c-route', 'S23c WH A2', 'loc-s23c-a');
             INSERT INTO products (id, sku, name, price_minor, currency, product_type)
                VALUES ('s23c-product', 'S23C-COFFEE', 'S23c Coffee', 1000, 'USD', 'retail');
             INSERT INTO stock_summary (item_id, location_id, qty) VALUES
                ('s23c-product', 'loc-s23c-pos', 20),
                ('s23c-product', 'loc-s23c-a', 1),
                ('s23c-product', 'loc-s23c-b', 20);",
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "s23c-tok".into(),
        SessionContext::new(
            "s23c-user".into(),
            "role-owner".into(),
            "s23c-terminal".into(),
            store_id.into(),
            "pos-s23c".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );

    let mut args = slice19c_shortfall_args(
        vec![CartLineData {
            sku: "S23C-COFFEE".into(),
            qty: 3,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        }],
        "USD",
    );
    args.total_minor = 3000;
    let settled =
        complete_sale_with_resolved_shortfalls_scoped(&bridge.ctx(), "s23c-tok", args).await;
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, settled, "free").await;
        return;
    }
    let settled = settled.unwrap();
    assert_eq!(settled.total.map(|m| m.minor_units), Some(3000));

    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    let qty_at = |location: &str| -> i64 {
        db.query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 's23c-product' AND location_id = ?1",
            rusqlite::params![location],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(qty_at("loc-s23c-pos"), 20, "POS stock is off-route");
    assert_eq!(qty_at("loc-s23c-a"), 0, "route head funds 1 of 3");
    assert_eq!(qty_at("loc-s23c-b"), 18, "second warehouse funds the rest");
}

#[tokio::test]
async fn slice23c_shortfall_caller_split_key_collision_refuses_without_a_second_sale() {
    let bridge = replay_guard_bridge();
    let ctx = bridge.ctx();

    // With no attempt id the door stamps nothing, so a caller-supplied
    // split key that already settled must collide on the UNIQUE index
    // and refuse through the collision arm — never settle a second
    // sale under a key another sale owns, and never hand back the
    // first sale's receipt for an attempt this submission cannot name.
    let mut first_args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    first_args.attempt_id = Some("att-23c-collision".into());
    complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", first_args)
        .await
        .unwrap();

    let mut split = tender_split("cash", 350);
    split.idempotency_key = Some("att-23c-collision:0".into());
    let mut second_args = slice19c_shortfall_args(vec![slice19c_line(1, None)], "USD");
    second_args.payment_splits = Some(vec![split]);
    let err = complete_sale_with_resolved_shortfalls_scoped(&ctx, "replay-tok", second_args)
        .await
        .unwrap_err();
    assert!(
        format!("{err:?}").contains("idempotency_key"),
        "the collision must surface as the key conflict, got {err:?}"
    );
    assert_eq!(
        slice22c_sales_count(&bridge),
        1,
        "the collided retry writes no second sale"
    );
}

// ── Slice 25d: cart + checkout fault doors ───────────────────────────
//
// The slice-24 measurement left pos/cart.rs and pos/checkout.rs with 23
// uncovered lines each, dominated by the fault arms every door carries
// twice over: `opening store db` (a session store id that would escape
// the data directory) and `store db lock` (a poisoned connection). A
// fault swallowed as a ghost cart, an empty tax, or a settled sale —
// or misreported as a permission/session denial — must fail here, on
// every cart-authoring and checkout door, with the same observable the
// reports sweep (slice 24c) pinned for its doors.

fn s25d_complete_args(cart_id: CartId) -> CompleteSaleScopedArgs {
    CompleteSaleScopedArgs {
        cart_id,
        payment_method: "cash".into(),
        tendered_minor: Some(1000),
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
        attempt_id: None,
        tax_estimated: None,
        document_kind: None,
    }
}

fn s25d_shortfall_args() -> CompleteSaleWithResolvedShortfallsArgs {
    CompleteSaleWithResolvedShortfallsArgs {
        cart_id: CartId::new(),
        payment_method: "cash".into(),
        tendered_minor: Some(1000),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines: vec![CartLineData {
            sku: "S25D-ITEM".into(),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        }],
        total_minor: 1000,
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
        attempt_id: None,
    }
}

/// Every cart + checkout door, normalised to `Result<(), BridgeError>`
/// so one fault posture can be asserted across all of them. The cart
/// and line ids are real where the caller started a cart; under a fault
/// that precedes the cart load they are never reached.
async fn s25d_all_cart_checkout_doors(
    bridge: &crate::testing::TestBridge,
    cart_id: CartId,
    line_id: LineId,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "set_cart_discount",
            set_cart_discount_scoped(
                &ctx,
                "tok",
                SetCartDiscountScopedArgs {
                    cart_id,
                    percent: 10,
                    label: None,
                },
            )
            .await,
        ),
        (
            "start_sale",
            start_sale_scoped(
                &ctx,
                "tok",
                StartSaleArgs {
                    currency: "USD".into(),
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "add_line",
            add_line_scoped(
                &ctx,
                "tok",
                AddLineArgs {
                    cart_id,
                    sku: Sku::new("S25D-ITEM"),
                    qty: 1,
                    unit_price_minor: 1000,
                    unit_price_currency: None,
                    course: None,
                    modifiers_json: None,
                    note: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "override_line_price",
            override_line_price_scoped(
                &ctx,
                "tok",
                OverrideLinePriceScopedArgs {
                    cart_id,
                    line_id,
                    new_price_minor: 750,
                },
            )
            .await,
        ),
        (
            "set_line_course",
            set_line_course_scoped(
                &ctx,
                "tok",
                SetLineCourseArgs {
                    cart_id,
                    line_id,
                    course: Some("main".into()),
                    coursing_status: None,
                },
            )
            .await,
        ),
        (
            "publish_course_fired",
            publish_course_fired_scoped(
                &ctx,
                "tok",
                PublishCourseFiredArgs {
                    sale_id: "sale-s25d".into(),
                    course_id: "main".into(),
                    display_number: None,
                    items: vec![PublishCourseFiredItem {
                        sku: "S25D-ITEM".into(),
                        qty: 1,
                        name: "Item".into(),
                    }],
                },
            )
            .await,
        ),
        (
            "override_deduction_location",
            override_cart_deduction_location_scoped(&ctx, "tok", cart_id).await,
        ),
        (
            "compute_cart_tax",
            compute_cart_tax_scoped(
                &ctx,
                "tok",
                vec![kasirmu_core::db::CartLineTaxInput {
                    sku: "S25D-ITEM".into(),
                    qty: 1,
                    unit_price_minor: 1000,
                }],
                "USD".into(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "get_deduction_location",
            get_cart_deduction_location_scoped(&ctx, cart_id, "tok")
                .await
                .map(|_| ()),
        ),
        (
            "complete_sale",
            complete_sale_scoped(&ctx, "tok", s25d_complete_args(cart_id))
                .await
                .map(|_| ()),
        ),
        (
            "complete_sale_shortfall",
            complete_sale_with_resolved_shortfalls_scoped(&ctx, "tok", s25d_shortfall_args())
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s25d_unsafe_store_id_is_internal_for_every_cart_and_checkout_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at the store open — never a file created outside it,
    // never a ghost-cart Invalid, never a denial — on every door,
    // including the two checkout doors whose entitlement check runs
    // against the global DB first.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = crate::testing::TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "../s25d-escape".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let doors = s25d_all_cart_checkout_doors(&bridge, CartId::new(), LineId::new()).await;
    assert_eq!(doors.len(), 11, "every cart + checkout door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25d_poisoned_store_lock_is_internal_for_every_cart_and_checkout_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission/session refusal and never a success
    // that silently dropped the discount, the line, or the sale.
    let bridge = owner_bridge("s25d-poison");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;
    // Control: the same setup answers before the poison.
    assert!(
        get_cart_deduction_location_scoped(&bridge.ctx(), cart_id, "tok")
            .await
            .unwrap()
            .is_some()
    );
    let store_conn = bridge.db_manager().open_store("s25d-poison").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let doors = s25d_all_cart_checkout_doors(&bridge, cart_id, line_id).await;
    assert_eq!(doors.len(), 11, "every cart + checkout door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[test]
fn s25d_resolve_plugin_discount_refuses_ambiguous_discounts() {
    // The sale model carries ONE discount. Every shape it cannot
    // express refuses rather than silently resolving: two queued
    // discounts (the first used to apply, the rest vanish), a
    // line-targeted queue entry (used to discount the whole basket),
    // and a hook discount beside a queued one (the queued one used to
    // overwrite it). Slice 19c pinned the percent ranges; these are
    // the ambiguity refusals.
    use super::checkout::resolve_plugin_discount;

    let hook = Some(kasirmu_lua::DiscountResult {
        percent: 10,
        label: None,
    });
    let queued = |target: &str, percent: i64| kasirmu_plugin::manager::PendingDiscount {
        plugin_id: "s25d".into(),
        target: target.into(),
        percent,
    };

    let err =
        resolve_plugin_discount(None, vec![queued("cart", 10), queued("cart", 25)]).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.contains("holds 2 discounts") && m.contains("10%") && m.contains("25%")),
        "two queued discounts must refuse naming both: {err:?}"
    );

    let err = resolve_plugin_discount(None, vec![queued("line:S25D-ITEM", 10)]).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.contains("line:S25D-ITEM") && m.contains("whole-basket")),
        "a line-targeted discount must refuse, not discount the basket: {err:?}"
    );

    let err = resolve_plugin_discount(hook, vec![queued("cart", 25)]).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("twice")),
        "a hook discount beside a queued one must refuse: {err:?}"
    );
}

fn s25d_bridge_with_instance(store_id: &str, instance_id: &str) -> crate::testing::TestBridge {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = crate::testing::TestBridge::new().with_conn(conn);
    {
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES (?1, 'S25D Store', 0)",
            rusqlite::params![format!("{store_id}-loc")],
        )
        .unwrap();
        db.execute(
            "INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name)
             VALUES (?1, 'store-pos', ?2, 'S25D Instance')",
            rusqlite::params![instance_id, format!("{store_id}-loc")],
        )
        .unwrap();
    }
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            store_id.into(),
            instance_id.into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

async fn s25d_set_topology_route(
    bridge: &crate::testing::TestBridge,
    store_id: &str,
    source_instance_id: &str,
    target_instance_id: &str,
) {
    let plan = serde_json::json!({
        "routes": [{
            "source_instance_id": source_instance_id,
            "target_instance_id": target_instance_id,
            "from_port_id": "stock-out",
            "to_port_id": "stock-in",
            "relationship_type": "stock-routing"
        }]
    });
    let ctx = bridge.ctx();
    let global = ctx.lock_global().await;
    kasirmu_core::Settings::set(
        &global,
        &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}"),
        &plan.to_string(),
    )
    .unwrap();
}

fn s25d_store_exec(bridge: &crate::testing::TestBridge, store_id: &str, sql: &str) {
    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    db.execute_batch(sql).unwrap();
}

fn s25d_sales_count(bridge: &crate::testing::TestBridge, store_id: &str) -> i64 {
    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    db.query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap()
}

fn s25d_manual_cart(bridge: &crate::testing::TestBridge, store_id: &str) -> CartId {
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("S25D-ITEM"),
        1,
        price(1000),
    ))
    .unwrap();
    let cart_id = cart.id();
    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    Store::new(&db).save_active_cart(&cart, None).unwrap();
    cart_id
}

#[tokio::test]
async fn s25d_start_sale_resolver_fault_refuses_both_arms_and_saves_no_cart() {
    // The deduction location is LOCKED on the cart row at start, so a
    // resolver read failure must refuse rather than persist a guessed
    // location for the cart's whole lifetime — on the plain arm and on
    // the topology-routed arm alike. Unique instance ids keep the
    // resolver's 30s cache from answering for a dropped table.
    for (store_id, instance_id, target) in [
        ("s25d-start-plain", "s25d-inst-plain", None),
        (
            "s25d-start-routed",
            "s25d-inst-routed",
            Some("s25d-warehouse-routed"),
        ),
    ] {
        let bridge = s25d_bridge_with_instance(store_id, instance_id);
        if let Some(target) = target {
            s25d_set_topology_route(&bridge, store_id, instance_id, target).await;
        }
        s25d_store_exec(&bridge, store_id, "DROP TABLE workspace_instances;");
        let err = start_sale_scoped(
            &bridge.ctx(),
            "tok",
            StartSaleArgs {
                currency: "USD".into(),
            },
        )
        .await
        .expect_err("a resolver fault must refuse start_sale, not guess a location");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{store_id}: expected a Core resolver fault, got {err:?}"
        );
        let store_conn = bridge.db_manager().open_store(store_id).unwrap();
        let db = store_conn.lock().unwrap();
        let carts: i64 = db
            .query_row("SELECT COUNT(*) FROM active_carts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(carts, 0, "{store_id}: no cart may be saved by the refusal");
    }
}

#[tokio::test]
async fn s25d_checkout_replay_guard_fault_refuses_both_doors() {
    // With an attempt id supplied the replay guard reads payments
    // before any write. A broken payments table must fault the
    // submission — answering Fresh would settle a second sale for an
    // attempt that may already have taken the money.
    let bridge = owner_bridge("s25d-replay-fault");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    s25d_store_exec(&bridge, "s25d-replay-fault", "DROP TABLE payments;");

    let mut args = s25d_complete_args(cart_id);
    args.attempt_id = Some("s25d-attempt-1".into());
    let err = complete_sale_scoped(&bridge.ctx(), "tok", args)
        .await
        .expect_err("a replay-guard fault must refuse the checkout");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("counting re-keyed settlements")),
        "the refusal must be the replay guard itself, not a later settlement fault: {err:?}"
    );
    // The guard runs before Lock 1, so the cart survives for a retry.
    assert_eq!(
        load_cart(&bridge, "s25d-replay-fault", &cart_id).line_count(),
        1,
        "the refused checkout must not consume the cart"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-replay-fault"), 0);

    let mut shortfall = s25d_shortfall_args();
    shortfall.attempt_id = Some("s25d-attempt-2".into());
    let err = complete_sale_with_resolved_shortfalls_scoped(&bridge.ctx(), "tok", shortfall)
        .await
        .expect_err("a replay-guard fault must refuse the shortfall retry");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("counting re-keyed settlements")),
        "the refusal must be the replay guard itself, not a later settlement fault: {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-replay-fault"), 0);
}

#[tokio::test]
async fn s25d_checkout_tax_fault_refuses_both_doors_and_writes_no_sale() {
    // The tax computation reads the location/entity tax scope inside
    // the settlement lock. A fault there must refuse the sale outright —
    // settling at a guessed rounding mode, or with no tax at all,
    // writes money the ledger cannot explain.
    let bridge = owner_bridge("s25d-tax-fault");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    s25d_store_exec(
        &bridge,
        "s25d-tax-fault",
        "ALTER TABLE locations RENAME TO s25d_locations_gone;",
    );
    let err = complete_sale_scoped(&bridge.ctx(), "tok", s25d_complete_args(cart_id))
        .await
        .expect_err("a tax-step fault must refuse the checkout");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core tax fault, got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-tax-fault"), 0);

    let bridge = owner_bridge("s25d-tax-fault-shortfall");
    s25d_store_exec(
        &bridge,
        "s25d-tax-fault-shortfall",
        "ALTER TABLE locations RENAME TO s25d_locations_gone;",
    );
    let err =
        complete_sale_with_resolved_shortfalls_scoped(&bridge.ctx(), "tok", s25d_shortfall_args())
            .await
            .expect_err("a tax-step fault must refuse the shortfall retry");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core tax fault, got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-tax-fault-shortfall"), 0);
}

#[tokio::test]
async fn s25d_checkout_location_resolver_faults_refuse_and_write_no_sale() {
    // Three resolver reads guard where stock comes from: the routed
    // pre-check, the shortfall settlement loop, and the unrouted
    // primary resolution inside the settlement lock. Each fault must
    // refuse rather than deduct from a guessed location.
    // Routed complete_sale: the pre-check resolves every target
    // before the cart is touched.
    let bridge = s25d_bridge_with_instance("s25d-loc-routed", "s25d-inst-loc-routed");
    let cart_id = s25d_manual_cart(&bridge, "s25d-loc-routed");
    s25d_set_topology_route(
        &bridge,
        "s25d-loc-routed",
        "s25d-inst-loc-routed",
        "s25d-warehouse-loc",
    )
    .await;
    s25d_store_exec(
        &bridge,
        "s25d-loc-routed",
        "DROP TABLE workspace_instances;",
    );
    let err = complete_sale_scoped(&bridge.ctx(), "tok", s25d_complete_args(cart_id))
        .await
        .expect_err("a routed resolver fault must refuse the checkout");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core resolver fault, got {err:?}"
    );
    assert_eq!(
        load_cart(&bridge, "s25d-loc-routed", &cart_id).line_count(),
        1,
        "the pre-check refusal must not consume the cart"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-loc-routed"), 0);

    // Routed shortfall retry: targets resolve inside the settlement
    // lock, after the replay guard and line scan have passed.
    let bridge = s25d_bridge_with_instance("s25d-loc-shortfall", "s25d-inst-loc-shortfall");
    s25d_set_topology_route(
        &bridge,
        "s25d-loc-shortfall",
        "s25d-inst-loc-shortfall",
        "s25d-warehouse-shortfall",
    )
    .await;
    s25d_store_exec(
        &bridge,
        "s25d-loc-shortfall",
        "DROP TABLE workspace_instances;",
    );
    let err =
        complete_sale_with_resolved_shortfalls_scoped(&bridge.ctx(), "tok", s25d_shortfall_args())
            .await
            .expect_err("a routed resolver fault must refuse the shortfall retry");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core resolver fault, got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-loc-shortfall"), 0);

    // Unrouted complete_sale: the primary location resolves inside
    // the settlement lock. The instance id is unique and was never
    // resolved, so the resolver cache cannot answer for the dropped
    // table.
    let bridge = s25d_bridge_with_instance("s25d-loc-primary", "s25d-inst-loc-primary");
    let cart_id = s25d_manual_cart(&bridge, "s25d-loc-primary");
    s25d_store_exec(
        &bridge,
        "s25d-loc-primary",
        "DROP TABLE workspace_instances;",
    );
    let err = complete_sale_scoped(&bridge.ctx(), "tok", s25d_complete_args(cart_id))
        .await
        .expect_err("a primary resolver fault must refuse the checkout");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core resolver fault, got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s25d-loc-primary"), 0);
}

#[tokio::test]
async fn s25d_poisoned_lock_refuses_the_routed_checkout_precheck() {
    // With a topology route set, complete_sale takes the store lock
    // for the target pre-check before the replay guard. That first
    // lock faults Internal exactly like every other door's, and the
    // cart is not consumed by the refusal. (The cart row itself is
    // unreadable under the poison, so the sale count is the state
    // assertion that remains available — it too is behind the lock,
    // so the error kind is the pin here.)
    let bridge = s25d_bridge_with_instance("s25d-poison-routed", "s25d-inst-poison-routed");
    let cart_id = s25d_manual_cart(&bridge, "s25d-poison-routed");
    s25d_set_topology_route(
        &bridge,
        "s25d-poison-routed",
        "s25d-inst-poison-routed",
        "s25d-warehouse-poison",
    )
    .await;
    let store_conn = bridge
        .db_manager()
        .open_store("s25d-poison-routed")
        .unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let err = complete_sale_scoped(&bridge.ctx(), "tok", s25d_complete_args(cart_id))
        .await
        .expect_err("a poisoned pre-check lock must refuse the checkout");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("store db lock")),
        "expected the poisoned-lock Internal, got {err:?}"
    );
}

// ── Slice 26c: pos/preview uncovered doors ──────────────────────────
//
// The slice-25 measurement left pos/preview.rs with 21 uncovered lines:
// the real-promotion discount mapping on BOTH doors (no test ever
// previewed an actual promotion), the plugin fault arms, the
// unsafe-store / poisoned-lock arms, and the tax / overflow refusals.
// Writing those pins also exposed two caller-input holes in
// `build_preview_cart`: a blank SKU reached `Sku::new` and panicked
// (the shortfall door guards exactly this), and a negative unit price
// previewed a negative payable the checkout refuses.

fn s26c_preview_line(
    sku: &str,
    qty: i64,
    unit_price_minor: i64,
    currency: &str,
) -> PreviewLineArgs {
    PreviewLineArgs {
        sku: sku.into(),
        qty,
        unit_price_minor,
        unit_price_currency: currency.into(),
    }
}

fn s26c_from_lines(
    lines: Vec<PreviewLineArgs>,
    promotion_ids: Vec<String>,
) -> PreviewPromotedTotalFromLinesArgs {
    PreviewPromotedTotalFromLinesArgs {
        lines,
        discount_percent: 0,
        promotion_ids,
        tip_minor: None,
        service_charge_minor: None,
    }
}

fn s26c_store_exec(bridge: &crate::testing::TestBridge, store_id: &str, sql: &str) {
    let conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(sql).unwrap();
}

async fn s26c_plugin_cart(ctx: &BridgeCtx<'_>) -> CartId {
    let started = start_sale_scoped(
        ctx,
        "plugin-tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        ctx,
        "plugin-tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("PLUGIN-COFFEE"),
            qty: 1,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    started.cart_id
}

#[tokio::test]
async fn s26c_build_preview_cart_refuses_blank_sku_and_negative_price() {
    // The from-lines preview is fed caller lines exactly like the
    // shortfall checkout reconstruction, which refuses a blank SKU
    // (Sku::new panics on it) and a negative unit price. The preview
    // guarded only qty, so a blank SKU panicked inside the command
    // and a negative price previewed money back to the customer.
    for sku in ["", "   "] {
        let line = s26c_preview_line(sku, 1, 1000, "USD");
        match build_preview_cart(std::slice::from_ref(&line), 0) {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("sku must not be empty"),
                "the refusal must name the rule, got {message}"
            ),
            other => panic!("blank sku {sku:?} must be Invalid, got {other:?}"),
        }
    }
    for price in [-1_i64, -1000] {
        let line = s26c_preview_line("S26C-ITEM", 1, price, "USD");
        match build_preview_cart(std::slice::from_ref(&line), 0) {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("unit price must be >= 0"),
                "the refusal must name the rule, got {message}"
            ),
            other => panic!("negative price {price} must be Invalid, got {other:?}"),
        }
    }
    // A bad SECOND line refuses too: the guard is per line, not a
    // first-line-only check the rest of the basket slips past.
    let good = || s26c_preview_line("S26C-ITEM", 1, 1000, "USD");
    for bad in [
        s26c_preview_line("", 1, 1000, "USD"),
        s26c_preview_line("S26C-OTHER", 1, -5, "USD"),
    ] {
        assert!(
            matches!(
                build_preview_cart(&[good(), bad], 0),
                Err(BridgeError::Invalid(_))
            ),
            "a bad second preview line must refuse the whole preview"
        );
    }

    // And through the scoped door itself: Invalid, never a panic.
    let bridge = owner_bridge("s26c-preview-blank-sku");
    let err = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(vec![s26c_preview_line("  ", 1, 1000, "USD")], vec![]),
    )
    .await
    .expect_err("a blank-SKU preview must be refused at the door");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("sku must not be empty")),
        "expected the blank-SKU Invalid, got {err:?}"
    );
}

#[test]
fn s26c_build_preview_cart_rejects_second_line_currency_faults() {
    let good = || s26c_preview_line("S26C-ITEM", 1, 1000, "USD");
    // An unparseable currency on a later line is the same Invalid the
    // first line gets, not a silently re-stamped cart currency.
    match build_preview_cart(
        &[good(), s26c_preview_line("S26C-X", 1, 500, "NOT-A-CODE")],
        0,
    ) {
        Err(BridgeError::Invalid(message)) => assert!(
            message.contains("invalid currency"),
            "the refusal must name the currency, got {message}"
        ),
        other => panic!("bad second currency must be Invalid, got {other:?}"),
    }
    // A real but different currency is rejected by the cart itself:
    // one preview, one currency, never a mixed-currency payable.
    match build_preview_cart(&[good(), s26c_preview_line("S26C-X", 1, 500, "EUR")], 0) {
        Err(BridgeError::Invalid(message)) => assert!(
            message.contains("cart line rejected"),
            "the cart rejection must surface, got {message}"
        ),
        other => panic!("mixed currencies must be Invalid, got {other:?}"),
    }
    // A negative discount percent clamps to no discount (the shared
    // clamp), never a surcharge.
    let cart = build_preview_cart(std::slice::from_ref(&good()), -25).unwrap();
    assert_eq!(
        cart.discount_percent(),
        0,
        "negative percent is no discount"
    );
}

#[tokio::test]
async fn s26c_preview_real_promotions_stack_on_both_doors_and_spare_the_tip() {
    // No earlier test previewed an ACTUAL promotion: both doors'
    // discount mapping ran only over an empty vec, so a swapped
    // id/amount or a dropped description would have passed. Two
    // stacking promotions with distinct amounts pin the mapping, the
    // application order, and that promotions price the goods only.
    let bridge = owner_bridge("s26c-promo");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    s26c_store_exec(
        &bridge,
        "s26c-promo",
        "INSERT INTO promotions (id, name, description, promo_type, value_minor, min_order_minor, active, created_at, updated_at)
         VALUES ('promo-pct10', 'Ten Percent', '', 'percentage', 10, 0, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('promo-fixed50', 'Fifty Off', '', 'fixed_amount', 50, 0, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    let promo_ids = || vec!["promo-pct10".to_string(), "promo-fixed50".to_string()];

    let preview = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: promo_ids(),
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .unwrap();
    assert_eq!(preview.base_total_minor, 1000, "pre-promotion payable");
    assert_eq!(preview.total_minor, 850, "1000 - 100 - 50");
    assert_eq!(preview.discounts.len(), 2, "both promotions reported");
    assert_eq!(preview.discounts[0].promotion_id, "promo-pct10");
    assert_eq!(preview.discounts[0].discount_minor, 100, "10% of 1000");
    assert!(
        preview.discounts[0].description.contains("Ten Percent"),
        "the description names its promotion, got {}",
        preview.discounts[0].description
    );
    assert_eq!(preview.discounts[1].promotion_id, "promo-fixed50");
    assert_eq!(preview.discounts[1].discount_minor, 50, "fixed 50 off");
    assert!(
        preview.discounts[1].description.contains("Fifty Off"),
        "the description names its promotion, got {}",
        preview.discounts[1].description
    );
    // Previewing must not consume the cart.
    assert_eq!(load_cart(&bridge, "s26c-promo", &cart_id).line_count(), 1);

    // From lines, with a tip: the tip rides the payable but is not
    // discounted — the same 100 + 50 comes off the goods alone.
    let mut args = s26c_from_lines(
        vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
        promo_ids(),
    );
    args.tip_minor = Some(200);
    let preview = preview_promoted_total_from_lines_scoped(&bridge.ctx(), "tok", args)
        .await
        .unwrap();
    assert_eq!(
        preview.base_total_minor, 1200,
        "goods + tip before promotions"
    );
    assert_eq!(
        preview.total_minor, 1050,
        "1200 - 100 - 50; the tip is spared"
    );
    assert_eq!(
        preview
            .discounts
            .iter()
            .map(|d| (d.promotion_id.as_str(), d.discount_minor))
            .collect::<Vec<_>>(),
        vec![("promo-pct10", 100), ("promo-fixed50", 50)],
        "the lines door maps the same discounts in the same order"
    );

    // A ghost promotion on the CART door refuses (the lines door was
    // already pinned), and the same promotion twice refuses rather
    // than discounting twice.
    let ghost = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec!["no-such-promotion".into()],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("a ghost promotion must refuse the cart preview");
    assert!(
        format!("{ghost:?}").contains("no-such-promotion"),
        "the refusal must name the ghost promotion, got {ghost:?}"
    );
    let dup = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(
            vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
            vec!["promo-pct10".into(), "promo-pct10".into()],
        ),
    )
    .await
    .expect_err("the same promotion twice must refuse, not stack with itself");
    assert!(
        format!("{dup:?}").contains("already selected"),
        "the refusal must name the duplicate, got {dup:?}"
    );
}

#[tokio::test]
async fn s26c_preview_unsafe_store_and_poisoned_lock_refuse_both_doors() {
    // Unsafe store id: Internal at the store open on both doors,
    // never a file outside the data directory or a ghost-cart answer.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = crate::testing::TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "../s26c-escape".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let cart_door = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id: CartId::new(),
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await;
    assert!(
        matches!(&cart_door, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "cart preview with an unsafe store must refuse Internal, got {cart_door:?}"
    );
    let lines_door = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(vec![s26c_preview_line("S26C-ITEM", 1, 1000, "USD")], vec![]),
    )
    .await;
    assert!(
        matches!(&lines_door, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "lines preview with an unsafe store must refuse Internal, got {lines_door:?}"
    );

    // Poisoned store lock: Internal naming the lock on both doors.
    let bridge = owner_bridge("s26c-preview-poison");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    // Control: the same setup previews before the poison.
    assert_eq!(
        preview_promoted_total_scoped(
            &bridge.ctx(),
            "tok",
            PreviewPromotedTotalArgs {
                cart_id,
                promotion_ids: vec![],
                tip_minor: None,
                service_charge_minor: None,
            },
        )
        .await
        .unwrap()
        .total_minor,
        1000
    );
    let store_conn = bridge
        .db_manager()
        .open_store("s26c-preview-poison")
        .unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let cart_door = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await;
    assert!(
        matches!(&cart_door, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "cart preview under a poisoned lock must refuse Internal, got {cart_door:?}"
    );
    let lines_door = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(
            vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
            vec![],
        ),
    )
    .await;
    assert!(
        matches!(&lines_door, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "lines preview under a poisoned lock must refuse Internal, got {lines_door:?}"
    );
}

#[tokio::test]
async fn s26c_preview_faults_refuse_instead_of_pricing_a_guess() {
    // A broken active-carts table faults the cart load: a Core fault,
    // never a ghost-cart Invalid or a zero payable.
    let bridge = owner_bridge("s26c-preview-broken-cart");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    s26c_store_exec(
        &bridge,
        "s26c-preview-broken-cart",
        "DROP TABLE active_carts;",
    );
    let err = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("a broken cart table must fault the preview");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core cart-load fault, got {err:?}"
    );

    // A broken settings table faults the tax-rounding read inside
    // the tax lock on both doors: no guessed rounding mode.
    let bridge = owner_bridge("s26c-preview-broken-settings");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    s26c_store_exec(
        &bridge,
        "s26c-preview-broken-settings",
        "ALTER TABLE settings RENAME TO s26c_settings_gone;",
    );
    let cart_door = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await;
    assert!(
        cart_door.is_err(),
        "a broken settings table must fault the cart preview, got {cart_door:?}"
    );
    let lines_door = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(
            vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
            vec![],
        ),
    )
    .await;
    assert!(
        lines_door.is_err(),
        "a broken settings table must fault the lines preview, got {lines_door:?}"
    );

    // Negative charges refuse at the tax step on both doors: a
    // preview must never promise a payable below the goods by
    // smuggling a negative tip or service charge past the operator.
    let bridge = owner_bridge("s26c-preview-negative-charges");
    let (cart_id, _line_id) = started_cart_with_line(&bridge).await;
    for (tip, service, needle) in [(Some(-1_i64), None, "tip"), (None, Some(-1_i64), "service")] {
        let cart_door = preview_promoted_total_scoped(
            &bridge.ctx(),
            "tok",
            PreviewPromotedTotalArgs {
                cart_id,
                promotion_ids: vec![],
                tip_minor: tip,
                service_charge_minor: service,
            },
        )
        .await
        .expect_err("a negative charge must refuse the cart preview");
        assert!(
            format!("{cart_door:?}").contains(needle),
            "the refusal must name the {needle}, got {cart_door:?}"
        );
        let mut args = s26c_from_lines(
            vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
            vec![],
        );
        args.tip_minor = tip;
        args.service_charge_minor = service;
        let lines_door = preview_promoted_total_from_lines_scoped(&bridge.ctx(), "tok", args)
            .await
            .expect_err("a negative charge must refuse the lines preview");
        assert!(
            format!("{lines_door:?}").contains(needle),
            "the refusal must name the {needle}, got {lines_door:?}"
        );
    }
    // An absurd tip refuses too, never wraps the payable negative.
    let mut args = s26c_from_lines(
        vec![s26c_preview_line("POS15-ITEM", 1, 1000, "USD")],
        vec![],
    );
    args.tip_minor = Some(i64::MAX);
    assert!(
        preview_promoted_total_from_lines_scoped(&bridge.ctx(), "tok", args)
            .await
            .is_err(),
        "an overflowing tip must refuse the preview"
    );
}

#[tokio::test]
async fn s26c_preview_overflow_refuses_both_doors_and_before_plugin_hooks() {
    // A line total that overflows i64 has no payable: Invalid on
    // both doors, never a wrapped or saturated total. The unit price
    // sits AT the money ceiling (the most the wire doors accept), so
    // the overflow is driven by quantity alone.
    let cap = foundation::money::MAX_MINOR_UNITS;
    let overflow_qty = i64::MAX / cap + 1;
    let bridge = owner_bridge("s26c-preview-overflow");
    let err = preview_promoted_total_from_lines_scoped(
        &bridge.ctx(),
        "tok",
        s26c_from_lines(
            vec![s26c_preview_line("S26C-HUGE", overflow_qty, cap, "USD")],
            vec![],
        ),
    )
    .await
    .expect_err("an overflowing lines preview must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("overflow")),
        "expected the overflow Invalid, got {err:?}"
    );

    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("S26C-HUGE"),
        overflow_qty,
        price(cap),
    ))
    .unwrap();
    let cart_id = cart.id();
    {
        let conn = bridge
            .db_manager()
            .open_store("s26c-preview-overflow")
            .unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db).save_active_cart(&cart, None).unwrap();
    }
    let err = preview_promoted_total_scoped(
        &bridge.ctx(),
        "tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("an overflowing cart preview must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("overflow")),
        "expected the overflow Invalid, got {err:?}"
    );

    // With a plugin installed the unpriceable cart refuses BEFORE
    // any hook runs: hooks are never handed a zero total to
    // validate or discount against.
    let dir = plugin_dir(
        "preview-overflow-discounter",
        "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
        &["cart:read", "cart:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-preview-overflow",
        "user-plugin-preview-overflow",
        &["sales:process", "sales:discount"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("PLUGIN-COFFEE"),
        overflow_qty,
        price(cap),
    ))
    .unwrap();
    let cart_id = cart.id();
    {
        let conn = bridge.db_manager().open_store("store-plugin-gate").unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db).save_active_cart(&cart, None).unwrap();
    }
    let err = preview_promoted_total_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("an unpriceable cart must refuse before the plugin hooks");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("cannot be priced")),
        "expected the unpriceable-cart Invalid, got {err:?}"
    );
}

#[tokio::test]
async fn s26c_preview_plugin_faults_and_discount_gate_refuse_both_doors() {
    // Every plugin fault arm of the preview gates: a hook that
    // ERRORS is an Internal refusal (never a pass), an ambiguous
    // discount refuses, and a plugin discount shown to a caller
    // without SALES_DISCOUNT would predict a sale the checkout
    // refuses — so the preview refuses it on both doors.
    for (name, lua, role, user, permissions, needle) in [
        (
            "preview-apply-boom",
            "function apply_discount(lines)\n    error(\"boom-apply\")\nend\n",
            "role-plugin-preview-apply-boom",
            "user-plugin-preview-apply-boom",
            &["sales:process", "sales:discount"][..],
            "boom-apply",
        ),
        (
            "preview-before-boom",
            "function on_sale_before(sale)\n    error(\"boom-before\")\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
            "role-plugin-preview-before-boom",
            "user-plugin-preview-before-boom",
            &["sales:process", "sales:discount"][..],
            "boom-before",
        ),
        (
            "preview-ambiguous",
            "function apply_discount(lines)\n    return { percent = 10, label = \"Hook\" }\nend\nfunction on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
            "role-plugin-preview-ambiguous",
            "user-plugin-preview-ambiguous",
            &["sales:process", "sales:discount"][..],
            "twice",
        ),
        (
            "preview-discount-gate",
            "function on_sale_before(sale)\n    oz.apply_discount(\"cart\", 20)\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
            "role-plugin-preview-no-discount",
            "user-plugin-preview-no-discount",
            &["sales:process"][..],
            "sales:discount",
        ),
    ] {
        let dir = plugin_dir(name, lua, &["cart:read", "cart:write"]);
        let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
        let bridge = plugin_gate_bridge(role, user, permissions);
        let ctx = ctx_with_plugins(&bridge, &plugins);
        let cart_id = s26c_plugin_cart(&ctx).await;

        let cart_door = preview_promoted_total_scoped(
            &ctx,
            "plugin-tok",
            PreviewPromotedTotalArgs {
                cart_id,
                promotion_ids: vec![],
                tip_minor: None,
                service_charge_minor: None,
            },
        )
        .await
        .expect_err("the plugin fault must refuse the cart preview");
        assert!(
            format!("{cart_door:?}").contains(needle),
            "{name}: cart preview refusal must name {needle}, got {cart_door:?}"
        );
        let lines_door = preview_promoted_total_from_lines_scoped(
            &ctx,
            "plugin-tok",
            s26c_from_lines(
                vec![s26c_preview_line("PLUGIN-COFFEE", 1, 1000, "USD")],
                vec![],
            ),
        )
        .await
        .expect_err("the plugin fault must refuse the lines preview");
        assert!(
            format!("{lines_door:?}").contains(needle),
            "{name}: lines preview refusal must name {needle}, got {lines_door:?}"
        );
    }
}

#[tokio::test]
async fn s26c_preview_lua_tax_fault_refuses_both_doors() {
    // A calc_line_tax hook that errors refuses the preview rather
    // than silently pricing at the DB rate the checkout would not
    // charge either.
    let dir = plugin_dir(
        "preview-tax-boom",
        "function calc_line_tax(sku, qty, unit_price_minor, currency)\n    error(\"boom-tax\")\nend\n",
        &["tax:write"],
    );
    let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
    let bridge = plugin_gate_bridge(
        "role-plugin-preview-tax-boom",
        "user-plugin-preview-tax-boom",
        &["sales:process"],
    );
    let ctx = ctx_with_plugins(&bridge, &plugins);
    let cart_id = s26c_plugin_cart(&ctx).await;

    let cart_door = preview_promoted_total_scoped(
        &ctx,
        "plugin-tok",
        PreviewPromotedTotalArgs {
            cart_id,
            promotion_ids: vec![],
            tip_minor: None,
            service_charge_minor: None,
        },
    )
    .await
    .expect_err("a tax-hook fault must refuse the cart preview");
    assert!(
        format!("{cart_door:?}").contains("boom-tax"),
        "the tax hook error surfaces, got {cart_door:?}"
    );
    let lines_door = preview_promoted_total_from_lines_scoped(
        &ctx,
        "plugin-tok",
        s26c_from_lines(
            vec![s26c_preview_line("PLUGIN-COFFEE", 1, 1000, "USD")],
            vec![],
        ),
    )
    .await
    .expect_err("a tax-hook fault must refuse the lines preview");
    assert!(
        format!("{lines_door:?}").contains("boom-tax"),
        "the tax hook error surfaces, got {lines_door:?}"
    );
}

// ── Slice 29b: replay verdict arms the checkout doors cannot reach ──
//
// Both doors always supply a basket identity, so the no-basket
// refusals, the missing-sale faults and the count fault sit behind
// replay_verdict itself. They are pinned here directly, with the
// payment/sale rows seeded by hand — the state a partially deleted
// or corrupt store presents to the guard.

fn s29b_seed_keyed_sale(conn: &rusqlite::Connection, sale_id: &str, status: &str, key: &str) {
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES (?1, ?2, 700, 'USD', 1, '2026-12-27T00:00:00.000Z', '2026-12-27T00:00:00.000Z')",
        rusqlite::params![sale_id, status],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, idempotency_key)
         VALUES (?1, ?2, 'cash', 700, 'USD', '2026-12-27T00:00:00.000Z', ?3)",
        rusqlite::params![format!("pay-{sale_id}"), sale_id, key],
    )
    .unwrap();
}

#[test]
fn s29b_replay_verdict_no_attempt_and_no_basket_refusals() {
    let conn = crate::testing::temp_conn();

    // No attempt id is unguarded: Fresh, whatever the store holds.
    assert!(matches!(
        replay_verdict(&conn, None, None, None).unwrap(),
        ReplayVerdict::Fresh
    ));

    // A voided base sale with no basket identity cannot re-key:
    // refusing (start a new checkout) beats handing back the voided
    // receipt or settling under a stem nothing can find again.
    s29b_seed_keyed_sale(&conn, "sale-voided", "voided", "att-void:0");
    let err = replay_verdict(&conn, Some("att-void"), None, None)
        .err()
        .expect("a voided attempt without a basket must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("was voided")),
        "got {err:?}"
    );

    // A live base sale while the request cart still exists belongs
    // to a different basket; with no basket identity there is no
    // stem to settle under, so it refuses rather than replaying a
    // stranger's receipt.
    s29b_seed_keyed_sale(&conn, "sale-live", "completed", "att-live:0");
    let cart = kasirmu_core::Cart::new(usd());
    let cart_id = cart.id();
    Store::new(&conn).save_active_cart(&cart, None).unwrap();
    let err = replay_verdict(&conn, Some("att-live"), None, Some(&cart_id))
        .err()
        .expect("a different basket without an identity must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("different basket")),
        "got {err:?}"
    );

    // Control: the same live sale with the cart consumed replays.
    Store::new(&conn).delete_active_cart(&cart_id).unwrap();
    match replay_verdict(&conn, Some("att-live"), None, Some(&cart_id)).unwrap() {
        ReplayVerdict::Replayed(receipt) => assert_eq!(receipt.sale_id, "sale-live"),
        _ => panic!("a consumed cart must replay its own receipt"),
    }
}

#[test]
fn s29b_replay_verdict_missing_sale_is_internal_never_a_receipt() {
    // A payment key pointing at a sale that is not there (partial
    // deletion, a foreign tenant's row) is corruption: Internal on
    // both the base key and the re-key namespace, never Fresh
    // (which would settle a second sale over the key) and never a
    // fabricated receipt.
    for (label, key, basket) in [
        ("base", "att-ghost:0", None),
        ("rekey", "att-ghost:rekey:cart:c1:v0:0", Some("cart:c1")),
    ] {
        let conn = crate::testing::temp_conn();
        conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        conn.execute(
            "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, idempotency_key)
             VALUES ('pay-ghost', 'sale-ghost', 'cash', 700, 'USD', '2026-12-27T00:00:00.000Z', ?1)",
            [key],
        )
        .unwrap();
        let err = replay_verdict(&conn, Some("att-ghost"), basket, None)
            .err()
            .expect("a key pointing at a missing sale must refuse");
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("missing sale")),
            "{label}: got {err:?}"
        );
    }
}

#[test]
fn s29b_replay_verdict_faults_surface_instead_of_settling() {
    // The re-key count faulting (payments unreadable) is Internal
    // naming the count — the guard must not guess Fresh and settle
    // over a key it could not read.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("ALTER TABLE payments RENAME TO payments_away;")
        .unwrap();
    let err = replay_verdict(&conn, Some("att-x"), Some("cart:c1"), None)
        .err()
        .expect("an unreadable payments table must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("counting re-keyed")),
        "got {err:?}"
    );
    assert!(
        matches!(
            count_rekey_settlements(&conn, "att-x:rekey:cart:c1:v"),
            Err(BridgeError::Internal(_))
        ),
        "the count helper itself surfaces the fault"
    );

    // A corrupt active-cart row behind a live base sale: the
    // different-basket check cannot read the cart, so the verdict
    // faults instead of replaying a receipt it cannot tie to this
    // basket.
    let conn = crate::testing::temp_conn();
    s29b_seed_keyed_sale(&conn, "sale-live", "completed", "att-live:0");
    let cart_id = CartId::new();
    conn.execute(
        "INSERT INTO active_carts (id, cart_data, updated_at)
         VALUES (?1, 'not json', '2026-12-27T00:00:00.000Z')",
        [cart_id.to_string()],
    )
    .unwrap();
    let err = replay_verdict(&conn, Some("att-live"), Some("cart:c1"), Some(&cart_id))
        .err()
        .expect("a corrupt cart row must refuse the verdict");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
}

#[test]
fn s29b_rekey_count_ignores_like_wildcards_in_the_attempt() {
    // Attempt ids are client-supplied: `%` and `_` in one must not
    // widen the re-key count into another attempt's settlements.
    // The count compares by substr for exactly this reason; a LIKE
    // would count the neighbour below and skip an epoch.
    let conn = crate::testing::temp_conn();
    s29b_seed_keyed_sale(
        &conn,
        "sale-neighbour",
        "completed",
        "aXbYc:rekey:cart:c1:v0:0",
    );
    assert_eq!(
        count_rekey_settlements(&conn, "a%b_c:rekey:cart:c1:v").unwrap(),
        0,
        "wildcards in the attempt must not match a neighbour's stem"
    );
    assert!(matches!(
        replay_verdict(&conn, Some("a%b_c"), Some("cart:c1"), None).unwrap(),
        ReplayVerdict::Fresh
    ));
}

fn s29b_shortfall_args(lines: Vec<CartLineData>) -> CompleteSaleWithResolvedShortfallsArgs {
    CompleteSaleWithResolvedShortfallsArgs {
        cart_id: CartId::new(),
        payment_method: "cash".into(),
        tendered_minor: Some(5000),
        customer_id: None,
        payment_splits: None,
        customer_name: None,
        serial_numbers: None,
        lines,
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
        attempt_id: Some("att-x".into()),
    }
}

fn s29b_line(sku: &str, qty: i64, price: i64, currency: Option<&str>) -> CartLineData {
    CartLineData {
        sku: sku.into(),
        qty,
        unit_price_minor: price,
        unit_price_currency: currency.map(str::to_owned),
        course: None,
        modifiers_json: None,
        note: None,
    }
}

#[test]
fn s29b_shortfall_basket_key_binds_every_field_and_ignores_order() {
    let base_lines = || {
        vec![
            s29b_line("SKU-A", 1, 300, Some("USD")),
            s29b_line("SKU-B", 2, 200, None),
        ]
    };
    let base = s29b_shortfall_args(base_lines());
    let key = shortfall_basket_key(&base);
    assert!(key.starts_with("items"), "got {key}");

    // Ordering is not identity: the same lines reversed hash alike,
    // or a retry that re-sends them in another order double-settles.
    let reversed = s29b_shortfall_args(vec![
        s29b_line("SKU-B", 2, 200, None),
        s29b_line("SKU-A", 1, 300, Some("USD")),
    ]);
    assert_eq!(shortfall_basket_key(&reversed), key);

    // Every bound field moves the key: currency, total, discount,
    // and each line's sku/qty/price/currency. A field left out is a
    // different basket answering with this basket's receipt.
    let mut variants: Vec<CompleteSaleWithResolvedShortfallsArgs> = Vec::new();
    let mut v = s29b_shortfall_args(base_lines());
    v.currency = "IDR".into();
    variants.push(v);
    let mut v = s29b_shortfall_args(base_lines());
    v.total_minor = 701;
    variants.push(v);
    let mut v = s29b_shortfall_args(base_lines());
    v.discount_percent = 10;
    variants.push(v);
    for lines in [
        vec![
            s29b_line("SKU-A", 1, 300, Some("USD")),
            s29b_line("SKU-C", 2, 200, None),
        ],
        vec![
            s29b_line("SKU-A", 2, 300, Some("USD")),
            s29b_line("SKU-B", 2, 200, None),
        ],
        vec![
            s29b_line("SKU-A", 1, 301, Some("USD")),
            s29b_line("SKU-B", 2, 200, None),
        ],
        vec![
            s29b_line("SKU-A", 1, 300, Some("IDR")),
            s29b_line("SKU-B", 2, 200, None),
        ],
        // Absent line currency is not an empty one.
        vec![
            s29b_line("SKU-A", 1, 300, Some("USD")),
            s29b_line("SKU-B", 2, 200, Some("")),
        ],
    ] {
        variants.push(s29b_shortfall_args(lines));
    }
    for variant in &variants {
        assert_ne!(
            shortfall_basket_key(variant),
            key,
            "a changed basket field must change the key"
        );
    }

    // Field boundaries are part of the identity: without length
    // prefixes these two baskets hash the same byte stream (the
    // first sku's qty byte spells the second sku's tail, its
    // price/discriminant bytes shift into the second basket's
    // price tail and discriminant, and its currency absorbs the
    // discriminant byte), and the re-key stem would hand one
    // basket the other's receipt. The guard runs before line
    // validation, so crafted spellings reach it.
    let crafted_a = s29b_shortfall_args(vec![s29b_line("A", 66, 0, Some("\u{1}USD"))]);
    let crafted_b = s29b_shortfall_args(vec![s29b_line("AB", 0, 1_i64 << 56, Some("USD"))]);
    assert_ne!(
        shortfall_basket_key(&crafted_a),
        shortfall_basket_key(&crafted_b),
        "basket field boundaries must not be forgeable by concatenation"
    );
}

// ── Slice 30c: pos uncovered doors ───────────────────────────────────
//
// The slice-30 measurement (full bridge llvm-cov at ba3ca6eb6, 2943
// passed) left five uncovered lines in the pos module: the
// malformed-route skip in the runtime-plan reader, the main
// checkout's stock-location dedup, the post-commit invoice resolver
// fault, and two replay-verdict arms. Each is driven here; the
// invoice arm was a real defect (a resolver fault after the sale
// committed propagated and failed a settled sale) and is fixed by
// `invoice_number_best_effort`.

#[test]
fn s30c_runtime_plan_skips_malformed_stock_routes_and_keeps_valid_ones() {
    // A route that matches a stock shape but names no usable target
    // (absent, or not a string) is skipped, never a panic and never
    // a phantom warehouse; the valid route after it still routes,
    // once, in plan order.
    let plan = serde_json::json!({
        "routes": [
            {
                "source_instance_id": "pos-s30c",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            },
            {
                "source_instance_id": "pos-s30c",
                "target_instance_id": 42,
                "from_port_id": "operation-out",
                "to_port_id": "operation-in",
                "relationship_type": "generic",
                "target_node_kind": "warehouse"
            },
            {
                "source_instance_id": "pos-s30c",
                "target_instance_id": "warehouse-s30c",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            },
            {
                "source_instance_id": "pos-s30c",
                "target_instance_id": "warehouse-s30c",
                "from_port_id": "stock-out",
                "to_port_id": "stock-in",
                "relationship_type": "stock-routing"
            }
        ]
    });
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-s30c"),
        vec!["warehouse-s30c".to_string()],
        "malformed routes are skipped and the valid target is named once"
    );
}

#[test]
fn s30c_replay_verdict_voided_latest_rekey_epoch_rekeys_to_the_next() {
    // The latest re-key epoch settled and was then voided: the retry
    // must settle under the NEXT epoch, never replay the voided
    // receipt and never dead-end on the voided stem.
    let conn = crate::testing::temp_conn();
    s29b_seed_keyed_sale(
        &conn,
        "sale-s30c-voided-epoch",
        "voided",
        "att-s30c:rekey:cart:c1:v0:0",
    );
    match replay_verdict(&conn, Some("att-s30c"), Some("cart:c1"), None).unwrap() {
        ReplayVerdict::Rekey(stem) => assert_eq!(
            stem, "att-s30c:rekey:cart:c1:v1",
            "a voided latest epoch re-keys to the next epoch"
        ),
        _ => panic!("a voided latest re-key epoch must re-key, not replay or settle fresh"),
    }
}

#[test]
fn s30c_replay_verdict_missing_latest_epoch_falls_through_to_the_base_key() {
    // Settlements exist at v0 and v2, so the count says the latest
    // epoch is v1 — which has no payment row (a partial deletion).
    // The guard must not invent a receipt for the missing epoch and
    // must not fault: it falls through to the base key, which here
    // is absent (Fresh) and then, in the second store, live with its
    // cart consumed (that sale's receipt).
    let conn = crate::testing::temp_conn();
    s29b_seed_keyed_sale(
        &conn,
        "sale-s30c-v0",
        "completed",
        "att-s30c:rekey:cart:c1:v0:0",
    );
    s29b_seed_keyed_sale(
        &conn,
        "sale-s30c-v2",
        "completed",
        "att-s30c:rekey:cart:c1:v2:0",
    );
    assert!(
        matches!(
            replay_verdict(&conn, Some("att-s30c"), Some("cart:c1"), None).unwrap(),
            ReplayVerdict::Fresh
        ),
        "a missing latest epoch with no base sale settles fresh"
    );

    let conn = crate::testing::temp_conn();
    s29b_seed_keyed_sale(
        &conn,
        "sale-s30c-v0",
        "completed",
        "att-s30c:rekey:cart:c1:v0:0",
    );
    s29b_seed_keyed_sale(
        &conn,
        "sale-s30c-v2",
        "completed",
        "att-s30c:rekey:cart:c1:v2:0",
    );
    s29b_seed_keyed_sale(&conn, "sale-s30c-base", "completed", "att-s30c:0");
    match replay_verdict(&conn, Some("att-s30c"), Some("cart:c1"), None).unwrap() {
        ReplayVerdict::Replayed(receipt) => assert_eq!(
            receipt.sale_id, "sale-s30c-base",
            "the fall-through answers with the base sale, never a missing epoch"
        ),
        _ => panic!("a missing latest epoch must fall through to the base key"),
    }
}

#[tokio::test]
async fn s30c_main_checkout_dedups_two_warehouses_bound_to_one_location() {
    // Two routed warehouse instances bound to the SAME inventory
    // location: the main door's allocation list must name that
    // location once, or its stock is double-counted as available
    // (30 wanted against 20 on hand would look covered). The
    // shortfall door's dedup is pinned by slice23c; this is the main
    // door's own loop.
    let store_id = "store-s30c-dedup";
    let bridge = s25d_bridge_with_instance(store_id, "pos-s30c-dedup");
    {
        let plan = serde_json::json!({
            "routes": [
                {
                    "source_instance_id": "pos-s30c-dedup",
                    "target_instance_id": "wh-s30c-a",
                    "from_port_id": "stock-out",
                    "to_port_id": "stock-in",
                    "relationship_type": "stock-routing"
                },
                {
                    "source_instance_id": "pos-s30c-dedup",
                    "target_instance_id": "wh-s30c-a2",
                    "from_port_id": "stock-out",
                    "to_port_id": "stock-in",
                    "relationship_type": "stock-routing"
                }
            ]
        });
        let ctx = bridge.ctx();
        let global = ctx.lock_global().await;
        kasirmu_core::Settings::set(
            &global,
            &format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}"),
            &plan.to_string(),
        )
        .unwrap();
    }
    s25d_store_exec(
        &bridge,
        store_id,
        "INSERT INTO inventory_locations (id, name, type) VALUES
            ('loc-s30c-pos', 'S30C POS', 'store'),
            ('loc-s30c-wh', 'S30C Warehouse', 'warehouse');
         INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id) VALUES
            ('wh-s30c-a', 'warehouse', 'store-s30c-dedup-loc', 'S30C WH A', 'loc-s30c-wh'),
            ('wh-s30c-a2', 'warehouse', 'store-s30c-dedup-loc', 'S30C WH A2', 'loc-s30c-wh');
         INSERT INTO products (id, sku, name, price_minor, currency, product_type)
            VALUES ('s30c-product', 'S30C-COFFEE', 'S30C Coffee', 1000, 'USD', 'retail');
         INSERT INTO stock_summary (item_id, location_id, qty) VALUES
            ('s30c-product', 'loc-s30c-pos', 20),
            ('s30c-product', 'loc-s30c-wh', 20);",
    );

    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: "USD".into(),
        },
    )
    .await
    .unwrap();
    add_line_scoped(
        &bridge.ctx(),
        "tok",
        AddLineArgs {
            cart_id: started.cart_id,
            sku: Sku::new("S30C-COFFEE"),
            qty: 30,
            unit_price_minor: 1000,
            unit_price_currency: None,
            course: None,
            modifiers_json: None,
            note: None,
        },
    )
    .await
    .unwrap();
    let mut complete_args = s25d_complete_args(started.cart_id);
    complete_args.tendered_minor = Some(30000);
    let completed = complete_sale_scoped(&bridge.ctx(), "tok", complete_args).await;
    if !seeded_row_loads() {
        assert_signature_denial(&bridge, completed, "free").await;
        return;
    }
    let err = completed.expect_err(
        "30 wanted, 20 at the one shared location: the shortfall must refuse, \
         not double-count the location through its two warehouse instances",
    );
    assert!(
        matches!(&err, BridgeError::Core { sub_kind: kasirmu_core::CoreErrorKind::Validation, message }
            if message.contains("\"primaryQtyAvailable\":20") && message.contains("\"deficit\":10")),
        "the shortfall names the one location's real availability: {err:?}"
    );
    assert_eq!(
        s25d_sales_count(&bridge, store_id),
        0,
        "the refused sale writes nothing"
    );

    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let db = store_conn.lock().unwrap();
    let qty = |location: &str| -> i64 {
        db.query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 's30c-product' AND location_id = ?1",
            rusqlite::params![location],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        qty("loc-s30c-wh"),
        20,
        "the shared warehouse stock is untouched by the refusal"
    );
    assert_eq!(
        qty("loc-s30c-pos"),
        20,
        "POS stock is untouched by the route"
    );
}

#[test]
fn s30c_invoice_number_is_best_effort_after_the_sale_commits() {
    // The invoice claim runs after the deduction committed. A
    // resolver fault (here: the workspace table is gone and the
    // instance was never resolved, so no cache entry answers) and an
    // unconfigured invoice sequence both answer None — neither may
    // fail a settled sale. The configured success arm is pinned at
    // the door by slice19c.
    let conn = crate::testing::temp_conn();
    conn.execute_batch(
        "INSERT OR IGNORE INTO locations (id, name, is_primary)
            VALUES ('loc-s30c-invoice-store', 'S30C Invoice Store', 0);
         INSERT INTO inventory_locations (id, name, type)
            VALUES ('loc-s30c-invoice', 'S30C Invoice', 'store');
         INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id)
            VALUES ('instance-s30c-unbound', 'store-pos', 'loc-s30c-invoice-store',
                    'S30C Invoice POS', 'loc-s30c-invoice');
         INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
            VALUES ('sale-s30c', 'completed', 700, 'USD', 1,
                    '2026-12-27T00:00:00.000Z', '2026-12-27T00:00:00.000Z');",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert_eq!(
        invoice_number_best_effort(
            &store,
            "sale-s30c",
            "instance-s30c-unbound",
            "2026-12-27T00:00:00.000Z"
        ),
        None,
        "no invoice sequence configured claims no number"
    );

    conn.execute_batch("ALTER TABLE workspace_instances RENAME TO workspace_instances_away;")
        .unwrap();
    assert_eq!(
        invoice_number_best_effort(
            &store,
            "sale-s30c",
            "instance-s30c-never-resolved",
            "2026-12-27T00:00:00.000Z"
        ),
        None,
        "a resolver fault after commit claims no number instead of failing the sale"
    );
}

// ── Slice 31e: checkout fault doors ──────────────────────────────────
//
// The slice-30 measurement left ten uncovered lines in pos/checkout.rs:
// four poisoned-lock closures on locks a door reaches only after an
// earlier lock already answered (so a pre-poisoned store never reaches
// them), three plugin-hook error closures the preview door had pinned
// but the checkout doors had not, both cart-overflow refusals, and the
// main door's stock-location resolver fault. The lock and resolver
// loops were spelled identically at every site, so they are one helper
// each now and are pinned directly; the plugin and overflow arms are
// driven through the doors themselves.

#[test]
fn s31e_lock_store_db_poisoned_is_internal_and_control_answers() {
    let conn = std::sync::Arc::new(std::sync::Mutex::new(crate::testing::temp_conn()));
    // Control: a healthy lock hands back the connection.
    assert!(lock_store_db(&conn).is_ok());
    let poisoner_conn = conn.clone();
    let poisoner = std::thread::spawn(move || {
        let _guard = poisoner_conn.lock().unwrap();
        panic!("s31e deliberate poison");
    });
    assert!(poisoner.join().is_err());
    let err = lock_store_db(&conn).expect_err("a poisoned lock must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("store db lock")),
        "got {err:?}"
    );
}

#[test]
fn s31e_resolve_stock_locations_dedups_in_order_and_faults_on_unknown() {
    let conn = crate::testing::temp_conn();
    conn.execute_batch(
        "INSERT OR IGNORE INTO locations (id, name, is_primary) VALUES
            ('loc-s31e-store', 'S31E Store', 0);
         INSERT INTO inventory_locations (id, name, type) VALUES
            ('loc-s31e-wh', 'S31E Warehouse', 'warehouse'),
            ('loc-s31e-pos', 'S31E POS', 'store');
         INSERT INTO workspace_instances (id, type_key, location_id, name, bound_location_id) VALUES
            ('wh-s31e-a', 'warehouse', 'loc-s31e-store', 'S31E WH A', 'loc-s31e-wh'),
            ('wh-s31e-a2', 'warehouse', 'loc-s31e-store', 'S31E WH A2', 'loc-s31e-wh'),
            ('pos-s31e', 'store-pos', 'loc-s31e-store', 'S31E POS', 'loc-s31e-pos');",
    )
    .unwrap();
    // Two warehouses bound to one location name it once, in route
    // order, or allocation double-counts its stock.
    let locations = resolve_stock_locations(
        &conn,
        &[
            "wh-s31e-a".to_string(),
            "wh-s31e-a2".to_string(),
            "pos-s31e".to_string(),
        ],
    )
    .unwrap();
    assert_eq!(
        locations.iter().map(|l| l.as_str()).collect::<Vec<_>>(),
        vec!["loc-s31e-wh", "loc-s31e-pos"]
    );
    assert!(resolve_stock_locations(&conn, &[]).unwrap().is_empty());
    // An unknown routed instance faults: silently skipping it would
    // deduct from the remaining locations as if the route were whole.
    let err = resolve_stock_locations(&conn, &["wh-s31e-ghost".to_string()])
        .expect_err("an unknown routed instance must fault");
    assert!(
        format!("{err:?}").contains("wh-s31e-ghost"),
        "the fault names the unknown instance, got {err:?}"
    );
}

#[tokio::test]
async fn s31e_checkout_plugin_hook_faults_refuse_and_write_no_sale() {
    // A plugin hook that ERRORS at a checkout door is an Internal
    // refusal naming the hook fault — never a settled sale priced
    // without the plugin's rule. The preview door pinned these arms
    // (s26c); the two checkout doors spell their own map_err closures.
    for (name, lua, needle, shortfall) in [
        (
            "checkout-apply-boom",
            "function apply_discount(lines)\n    error(\"boom-apply\")\nend\n",
            "boom-apply",
            false,
        ),
        (
            "shortfall-apply-boom",
            "function apply_discount(lines)\n    error(\"boom-apply\")\nend\n",
            "boom-apply",
            true,
        ),
        (
            "shortfall-before-boom",
            "function on_sale_before(sale)\n    error(\"boom-before\")\nend\noz.register_hook(\"sale.before_complete\", \"on_sale_before\")\n",
            "boom-before",
            true,
        ),
    ] {
        let dir = plugin_dir(name, lua, &["cart:read", "cart:write"]);
        let plugins = tokio::sync::Mutex::new(Some(dev_plugin_manager(dir.path())));
        let bridge = plugin_gate_bridge(
            &format!("role-plugin-{name}"),
            &format!("user-plugin-{name}"),
            &["sales:process", "sales:discount"],
        );
        let ctx = ctx_with_plugins(&bridge, &plugins);
        let result = if shortfall {
            let mut args = s25d_shortfall_args();
            args.lines[0].sku = "PLUGIN-COFFEE".into();
            complete_sale_with_resolved_shortfalls_scoped(&ctx, "plugin-tok", args).await
        } else {
            let cart_id = s26c_plugin_cart(&ctx).await;
            complete_sale_scoped(&ctx, "plugin-tok", s25d_complete_args(cart_id)).await
        };
        let err = result.expect_err("a faulting plugin hook must refuse the checkout");
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains(needle)),
            "{name}: expected Internal naming {needle}, got {err:?}"
        );
        assert_eq!(
            s25d_sales_count(&bridge, "store-plugin-gate"),
            0,
            "{name}: the refused checkout writes no sale"
        );
    }
}

#[tokio::test]
async fn s31e_checkout_cart_overflow_refuses_both_doors_and_writes_no_sale() {
    // A cart whose total overflows i64 cannot be priced; both doors
    // refuse Invalid instead of settling a wrapped total. The preview
    // pinned its own overflow arm (s26c); these are the checkout
    // doors' Sale::from_cart refusals. The unit price sits AT the
    // money ceiling (the most the wire doors accept), so the
    // overflow is driven by quantity alone.
    let cap = foundation::money::MAX_MINOR_UNITS;
    let overflow_qty = i64::MAX / cap + 1;
    let bridge = owner_bridge("s31e-overflow-main");
    let mut cart = kasirmu_core::Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("S31E-HUGE"),
        overflow_qty,
        price(cap),
    ))
    .unwrap();
    let cart_id = cart.id();
    {
        let conn = bridge
            .db_manager()
            .open_store("s31e-overflow-main")
            .unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db).save_active_cart(&cart, None).unwrap();
    }
    let err = complete_sale_scoped(&bridge.ctx(), "tok", s25d_complete_args(cart_id))
        .await
        .expect_err("an overflowing cart must refuse the main checkout");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("overflow")),
        "got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s31e-overflow-main"), 0);

    let bridge = owner_bridge("s31e-overflow-shortfall");
    let mut args = s25d_shortfall_args();
    args.lines[0].sku = "S31E-HUGE".into();
    args.lines[0].qty = overflow_qty;
    args.lines[0].unit_price_minor = cap;
    let err = complete_sale_with_resolved_shortfalls_scoped(&bridge.ctx(), "tok", args)
        .await
        .expect_err("an overflowing basket must refuse the shortfall checkout");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("overflow")),
        "got {err:?}"
    );
    assert_eq!(s25d_sales_count(&bridge, "s31e-overflow-shortfall"), 0);
}

// ── Slice 33c: cart currency fallbacks and override refusal ──────────
//
// The slice-32 measurement left five uncovered lines in pos/cart.rs:
// add_line's second open, second lock and second cart load (each only
// reachable by racing the first phase, now one shared body each with
// the doors the s25d sweeps already fault), start_sale's no-default
// currency fallback, and the price override's currency-mismatch
// mapping. The last two are driven through their doors below.

#[tokio::test]
async fn s33c_start_sale_empty_currency_without_a_store_default_falls_back_to_usd() {
    // An empty wire currency asks for the store default; with none
    // configured the cart is denominated in USD — never a refusal,
    // never some other store's money. Once a default IS configured
    // the same empty request follows it, so the fallback cannot
    // shadow the store's own currency.
    let bridge = owner_bridge("s33c-no-default-currency");
    {
        let conn = bridge
            .ctx()
            .db_manager
            .open_store("s33c-no-default-currency")
            .unwrap();
        let db = conn.lock().unwrap();
        assert_eq!(
            kasirmu_core::Settings::get_default_currency(&db).unwrap(),
            None,
            "precondition: this store configures no default currency"
        );
    }
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: String::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s33c-no-default-currency", &started.cart_id)
            .currency()
            .to_string(),
        "USD",
        "no configured default falls back to USD"
    );

    {
        let conn = bridge
            .ctx()
            .db_manager
            .open_store("s33c-no-default-currency")
            .unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::Settings::set_default_currency(&db, "EUR").unwrap();
    }
    let started = start_sale_scoped(
        &bridge.ctx(),
        "tok",
        StartSaleArgs {
            currency: String::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        load_cart(&bridge, "s33c-no-default-currency", &started.cart_id)
            .currency()
            .to_string(),
        "EUR",
        "a configured default wins over the USD fallback"
    );
}

#[tokio::test]
async fn s33c_override_line_price_refuses_a_line_priced_in_another_currency() {
    // The override is built in the CART's currency. A persisted line
    // priced in another currency (corrupt or legacy row — add_line
    // refuses to mint one) must refuse Invalid naming both codes,
    // not silently re-denominate the line at the new price.
    let bridge = owner_bridge("s33c-override-currency");
    let (cart_id, line_id) = started_cart_with_line(&bridge).await;
    {
        let mut cart = load_cart(&bridge, "s33c-override-currency", &cart_id);
        cart.lines_mut()[0].unit_price.currency = "EUR".parse().unwrap();
        let conn = bridge
            .ctx()
            .db_manager
            .open_store("s33c-override-currency")
            .unwrap();
        let db = conn.lock().unwrap();
        Store::new(&db).save_active_cart(&cart, None).unwrap();
    }
    let err = override_line_price_scoped(
        &bridge.ctx(),
        "tok",
        OverrideLinePriceScopedArgs {
            cart_id,
            line_id,
            new_price_minor: 750,
        },
    )
    .await
    .expect_err("overriding a foreign-currency line must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.contains("currency mismatch") && m.contains("EUR") && m.contains("USD")),
        "the refusal names the mismatch and both codes, got {err:?}"
    );
    let cart = load_cart(&bridge, "s33c-override-currency", &cart_id);
    assert_eq!(
        cart.lines()[0].overridden_price,
        None,
        "a refused override must not be persisted"
    );
    assert_eq!(cart.lines()[0].unit_price.minor_units, 1000);
    assert_eq!(cart.lines()[0].unit_price.currency.to_string(), "EUR");
}

// ── Slice 34d: the runtime stock-plan read doors ───────────────────

#[test]
fn s34d_runtime_stock_targets_missing_corrupt_and_routeless_plans() {
    // No stored plan is the legacy path (no topology routing), a
    // corrupt plan is an Internal fault — never silently the legacy
    // path, which would deduct from the POS location instead of the
    // warehouse topology selected — and a plan without a routes
    // array selects no warehouse.
    let conn = crate::testing::temp_conn();
    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-s34d", "pos-main").unwrap(),
        Vec::<String>::new(),
        "a missing plan routes nowhere"
    );
    assert_eq!(
        resolve_runtime_stock_target(&conn, "store-s34d", "pos-main").unwrap(),
        None
    );

    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-s34d");
    kasirmu_core::Settings::set(&conn, &key, "{not json").unwrap();
    let fault = resolve_runtime_stock_targets(&conn, "store-s34d", "pos-main");
    assert!(
        matches!(&fault, Err(BridgeError::Internal(msg))
            if msg.contains("parse topology runtime plan")),
        "a corrupt plan must fault Internal naming the parse: {fault:?}"
    );
    assert!(
        matches!(
            resolve_runtime_stock_target(&conn, "store-s34d", "pos-main"),
            Err(BridgeError::Internal(_))
        ),
        "the singular door propagates the same fault"
    );

    // A routeless plan (and a non-array routes value) is a plan that
    // selects nothing, not a fault.
    for plan in [serde_json::json!({}), serde_json::json!({"routes": "none"})] {
        assert!(
            runtime_stock_target_instances(&plan, "pos-main").is_empty(),
            "routeless plan {plan} selects no warehouse"
        );
    }
    kasirmu_core::Settings::set(&conn, &key, "{}").unwrap();
    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-s34d", "pos-main").unwrap(),
        Vec::<String>::new()
    );
}

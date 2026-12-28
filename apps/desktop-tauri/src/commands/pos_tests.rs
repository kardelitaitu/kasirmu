//! The POS doors, driven through a real mock app.
//!
//! pos.rs keeps eighteen #[tauri::command] shims over kasirmu_bridge::pos, two
//! #[allow(dead_code)] helpers the module doc says this file calls directly, and
//! the only logic of its own: both completion doors nudge the two sync daemons
//! after a SUCCESSFUL sale (`if result.is_ok()`), so a refused completion and a
//! committed one are two different arms of the same shim.
//!
//! Every one of these sat at 0 / 241 lines in the pair-256 report: the bridge
//! suite owns the cart state machine, but nothing ever entered the shell. The
//! cases below drive the doors in the order a till drives them, and pin the
//! deliberate vertical split on the way past: an open bill is a Restaurant POS
//! concept, so a store-pos session may neither hold nor list one.
//!
//! Invariants pinned here:
//! * a cart becomes addable only after start_sale_scoped, which is what locks
//!   its deduction location (ADR-19 5.1),
//! * the deduction-location read answers the id the start door locked and an
//!   override stamps `overridden_at` without moving that id,
//! * a line price that differs from the catalog would need
//!   `sales:override_price`; an unknown SKU needs nothing, so the fixture can
//!   price freely (the session is role-owner anyway, so the arm cannot fail
//!   here -- the refusal is pinned in the bridge suite),
//! * held carts round trip and a ghost id neither reads nor deletes,
//! * both completion doors commit a real sale and refuse a ghost cart.

use super::*;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const POS_TOKEN: &str = "tok-pos-shim";
/// The provisioned baseline store id: the session, the store DB and the seeded
/// workspace instance all agree on it.
const POS_STORE: &str = "default";
const POS_INSTANCE: &str = "default-store-pos";
/// The one tracked product the fixture seeds at 5000 IDR minor with stock at
/// the canonical location, so a completion has nothing to resolve.
const POS_SKU: &str = "POS-SHIM-UNTESTED-SKU";

fn pos_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-pos', 'pos', 'hash-not-a-real-pin', 'POS',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(POS_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        // A completion deducts stock at the primary location and REFUSES to
        // sell an item with a deficit it was not asked to resolve -- which is
        // what an unknown SKU looks like (0 available). So the fixture owns one
        // tracked product at the catalog price the cases add at.
        db.execute_batch(&format!(
            r#"INSERT INTO products (id, sku, name, price_minor, currency)
               VALUES ('p-pos', '{sku}', 'Shim Line', 5000, 'IDR');
               INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
               VALUES ('p-pos', '{location}', 10, '2026-01-01T00:00:00.000Z');"#,
            sku = POS_SKU,
            location = kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
        ))
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        POS_TOKEN.into(),
        SessionContext::new(
            "user-pos".into(),
            "role-owner".into(),
            "terminal-1".into(),
            POS_STORE.into(),
            POS_INSTANCE.into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn pos_mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn pos_ok<T>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn add_line_args(cart_id: CartId) -> AddLineArgs {
    AddLineArgs {
        cart_id,
        sku: POS_SKU.into(),
        qty: 2,
        unit_price_minor: 5_000,
        unit_price_currency: Some("IDR".into()),
        course: Some("main".into()),
        modifiers_json: None,
        note: Some("no sugar".into()),
    }
}

fn complete_args(cart_id: CartId) -> CompleteSaleScopedArgs {
    CompleteSaleScopedArgs {
        cart_id,
        payment_method: "cash".into(),
        tendered_minor: Some(20_000),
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

/// Start a cart with one line and answer (cart id, line id).
async fn seeded_cart(app: &tauri::App<tauri::test::MockRuntime>) -> (CartId, LineId) {
    let start = pos_ok(
        "start_sale_scoped",
        start_sale_scoped(
            POS_TOKEN.into(),
            StartSaleArgs {
                currency: "IDR".into(),
            },
            app.state(),
        )
        .await,
    );
    let added = pos_ok(
        "add_line_scoped",
        add_line_scoped(
            POS_TOKEN.into(),
            add_line_args(start.cart_id.clone()),
            app.state(),
        )
        .await,
    );
    (start.cart_id, added.line_id)
}

#[tokio::test]
async fn the_cart_lifecycle_doors_answer_on_one_locked_cart() {
    let (state, _temp_dir) = pos_state();
    let app = pos_mock_app(state);

    let start = pos_ok(
        "start_sale_scoped",
        start_sale_scoped(
            POS_TOKEN.into(),
            StartSaleArgs {
                currency: "IDR".into(),
            },
            app.state(),
        )
        .await,
    );
    let locked = start
        .deduction_location_id
        .clone()
        .expect("start_sale_scoped must lock a deduction location on the cart");

    let added = pos_ok(
        "add_line_scoped",
        add_line_scoped(
            POS_TOKEN.into(),
            add_line_args(start.cart_id.clone()),
            app.state(),
        )
        .await,
    );
    assert_eq!(
        added
            .line_total
            .expect("a priced line answers its total")
            .minor_units,
        10_000,
        "two units at 5000 minor each"
    );

    pos_ok(
        "set_line_course_scoped",
        set_line_course_scoped(
            POS_TOKEN.into(),
            SetLineCourseArgs {
                cart_id: start.cart_id.clone(),
                line_id: added.line_id.clone(),
                course: Some("appetizer".into()),
                coursing_status: Some("fired".into()),
            },
            app.state(),
        )
        .await,
    );

    pos_ok(
        "set_cart_discount_scoped",
        set_cart_discount_scoped(
            POS_TOKEN.into(),
            SetCartDiscountScopedArgs {
                cart_id: start.cart_id.clone(),
                percent: 10,
                label: Some("Manager".into()),
            },
            app.state(),
        )
        .await,
    );

    // The refusal arm of the same door: 101 is outside 0..=100.
    let too_much = set_cart_discount_scoped(
        POS_TOKEN.into(),
        SetCartDiscountScopedArgs {
            cart_id: start.cart_id.clone(),
            percent: 101,
            label: None,
        },
        app.state(),
    )
    .await;
    let error = too_much.expect_err("a discount above 100 percent must refuse");
    assert!(
        format!("{error:?}").contains("between 0 and 100"),
        "the refusal names the range: {error:?}"
    );

    pos_ok(
        "override_line_price_scoped",
        override_line_price_scoped(
            POS_TOKEN.into(),
            OverrideLinePriceScopedArgs {
                cart_id: start.cart_id.clone(),
                line_id: added.line_id.clone(),
                new_price_minor: 4_500,
            },
            app.state(),
        )
        .await,
    );

    let info = pos_ok(
        "get_cart_deduction_location_scoped",
        get_cart_deduction_location_scoped(start.cart_id.clone(), POS_TOKEN.into(), app.state())
            .await,
    )
    .expect("the cart carries the location the start door locked");
    assert_eq!(info.location_id, locked);
    assert!(!info.location_name.is_empty());
    assert_eq!(info.overridden_at, None);

    pos_ok(
        "override_cart_deduction_location_scoped",
        override_cart_deduction_location_scoped(
            POS_TOKEN.into(),
            start.cart_id.clone(),
            app.state(),
        )
        .await,
    );
    let after = pos_ok(
        "get_cart_deduction_location_scoped",
        get_cart_deduction_location_scoped(start.cart_id.clone(), POS_TOKEN.into(), app.state())
            .await,
    )
    .expect("the override records on the same cart");
    assert_eq!(
        after.location_id, locked,
        "an override stamps, it does not move"
    );
    assert!(
        after.overridden_at.is_some(),
        "the manager override timestamp must be recorded"
    );

    let preview = pos_ok(
        "preview_promoted_total_scoped",
        preview_promoted_total_scoped(
            POS_TOKEN.into(),
            PreviewPromotedTotalArgs {
                cart_id: start.cart_id,
                promotion_ids: Vec::new(),
                tip_minor: Some(500),
                service_charge_minor: None,
            },
            app.state(),
        )
        .await,
    );
    assert!(
        preview.base_total_minor > 0,
        "a cart with a discounted line previews a positive base: {preview:?}"
    );
    assert!(preview.discounts.is_empty(), "no promotion ids were passed");
    assert!(
        preview.total_minor >= preview.base_total_minor,
        "the tip is added on top, never swallowed: {preview:?}"
    );
}

#[tokio::test]
async fn the_tax_and_lines_preview_doors_answer_from_raw_lines() {
    let (state, _temp_dir) = pos_state();
    let app = pos_mock_app(state);

    let tax = pos_ok(
        "compute_cart_tax_scoped",
        compute_cart_tax_scoped(
            POS_TOKEN.into(),
            vec![kasirmu_core::db::CartLineTaxInput {
                sku: POS_SKU.into(),
                qty: 2,
                unit_price_minor: 5_000,
            }],
            "IDR".into(),
            app.state(),
        )
        .await,
    );
    assert!(
        tax.tax_minor >= 0,
        "an unconfigured store answers zero tax, not a panic: {tax:?}"
    );

    let preview = pos_ok(
        "preview_promoted_total_from_lines_scoped",
        preview_promoted_total_from_lines_scoped(
            POS_TOKEN.into(),
            PreviewPromotedTotalFromLinesArgs {
                lines: vec![PreviewLineArgs {
                    sku: POS_SKU.into(),
                    qty: 2,
                    unit_price_minor: 5_000,
                    unit_price_currency: "IDR".into(),
                }],
                discount_percent: 10,
                promotion_ids: Vec::new(),
                tip_minor: Some(0),
                service_charge_minor: Some(0),
            },
            app.state(),
        )
        .await,
    );
    assert!(
        preview.base_total_minor > 0,
        "the reconstructed cart prices the lines: {preview:?}"
    );
    assert!(
        preview.discounts.is_empty(),
        "no promotion ids, no discount rows: {preview:?}"
    );
}

#[tokio::test]
async fn the_hold_doors_round_trip_and_refuse_the_other_vertical() {
    let (state, _temp_dir) = pos_state();
    let app = pos_mock_app(state);

    let held = pos_ok(
        "hold_cart_scoped",
        hold_cart_scoped(
            POS_TOKEN.into(),
            HoldCartArgs {
                label: "Table 4".into(),
                cart_data: r#"{"lines":[]}"#.into(),
                item_count: 3,
                total_minor: 15_000,
                currency: "IDR".into(),
                bill_type: default_bill_type(),
                customer_name: None,
                deduction_location_id: None,
            },
            app.state(),
        )
        .await,
    );

    let rows = pos_ok(
        "list_held_carts_scoped",
        list_held_carts_scoped(POS_TOKEN.into(), app.state()).await,
    );
    let row = rows
        .iter()
        .find(|row| row.id == held.id)
        .unwrap_or_else(|| panic!("the held cart must be listed: {rows:?}"));
    assert_eq!(row.label, "Table 4");
    assert_eq!(row.item_count, 3);
    assert_eq!(row.total_minor, 15_000);
    assert_eq!(row.currency, "IDR");

    let full = pos_ok(
        "get_held_cart_scoped",
        get_held_cart_scoped(POS_TOKEN.into(), held.id.clone(), app.state()).await,
    )
    .expect("the parked cart reads back by id");
    assert_eq!(full.label, "Table 4");
    assert_eq!(full.cart_data, r#"{"lines":[]}"#);

    // An open bill is a Restaurant POS concept: a store-pos session is refused
    // on BOTH doors (hold with the type, and the listing).
    let wrong_vertical = hold_cart_scoped(
        POS_TOKEN.into(),
        HoldCartArgs {
            label: "Bill".into(),
            cart_data: "{}".into(),
            item_count: 1,
            total_minor: 1_000,
            currency: "IDR".into(),
            bill_type: "open_bill".into(),
            customer_name: Some("Walk-in".into()),
            deduction_location_id: None,
        },
        app.state(),
    )
    .await;
    assert!(
        wrong_vertical.is_err(),
        "a store-pos workspace may not create an open bill"
    );
    let bills = list_open_bills_scoped(POS_TOKEN.into(), app.state()).await;
    assert!(
        bills.is_err(),
        "a store-pos workspace may not list open bills either"
    );

    pos_ok(
        "delete_held_cart_scoped",
        delete_held_cart_scoped(POS_TOKEN.into(), held.id.clone(), app.state()).await,
    );
    let gone = pos_ok(
        "get_held_cart_scoped",
        get_held_cart_scoped(POS_TOKEN.into(), held.id, app.state()).await,
    );
    assert!(gone.is_none(), "a deleted cart no longer reads");
    let ghost_delete =
        delete_held_cart_scoped(POS_TOKEN.into(), "held-does-not-exist".into(), app.state()).await;
    assert!(ghost_delete.is_err(), "deleting a ghost cart refuses");
}

#[tokio::test]
async fn both_completion_doors_commit_a_sale_and_refuse_a_ghost_cart() {
    let (state, _temp_dir) = pos_state();
    let app = pos_mock_app(state);

    let (cart_id, _line_id) = seeded_cart(&app).await;
    let sale = pos_ok(
        "complete_sale_scoped",
        complete_sale_scoped(POS_TOKEN.into(), complete_args(cart_id), app.state()).await,
    );
    assert_eq!(sale.line_count, 1, "the one seeded line is the sale");
    assert_eq!(
        sale.total
            .expect("a committed sale carries its total")
            .minor_units,
        10_000
    );

    // The fired-course door confirms the sale exists before it publishes, so a
    // real sale id is the only honest input.
    pos_ok(
        "publish_course_fired_scoped",
        publish_course_fired_scoped(
            POS_TOKEN.into(),
            PublishCourseFiredArgs {
                sale_id: sale.sale_id.clone(),
                course_id: "main".into(),
                display_number: Some(7),
                items: vec![PublishCourseFiredItem {
                    sku: POS_SKU.into(),
                    qty: 2,
                    name: "Shim Line".into(),
                }],
            },
            app.state(),
        )
        .await,
    );

    // The false arm of the shim's own `if result.is_ok()`: a completion that
    // refuses must not reach the daemon nudge.
    let ghost =
        complete_sale_scoped(POS_TOKEN.into(), complete_args(CartId::new()), app.state()).await;
    assert!(ghost.is_err(), "a ghost cart cannot be completed");

    // The shortfall retry rebuilds its cart from the request body, so it has no
    // cart to run out of: this is a second real sale through the other door.
    let retried = pos_ok(
        "complete_sale_with_resolved_shortfalls_scoped",
        complete_sale_with_resolved_shortfalls_scoped(
            POS_TOKEN.into(),
            CompleteSaleWithResolvedShortfallsArgs {
                cart_id: CartId::new(),
                payment_method: "cash".into(),
                tendered_minor: Some(10_000),
                customer_id: None,
                payment_splits: None,
                customer_name: None,
                serial_numbers: None,
                lines: vec![CartLineData {
                    sku: POS_SKU.into(),
                    qty: 1,
                    unit_price_minor: 5_000,
                    unit_price_currency: Some("IDR".into()),
                    course: None,
                    modifiers_json: None,
                    note: None,
                }],
                total_minor: 5_000,
                currency: "IDR".into(),
                discount_percent: 0,
                discount_label: None,
                resolutions: Vec::new(),
                base_currency: None,
                base_total_minor: None,
                tender_rate_millionths: None,
                tip_minor: None,
                service_charge_minor: None,
                promotion_ids: None,
                attempt_id: None,
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(retried.line_count, 1, "the reconstructed line is the sale");
    assert_eq!(
        retried
            .total
            .expect("the retry commits a total")
            .minor_units,
        5_000
    );

    // The two dead helpers the module doc keeps for this file: both are
    // shell-shaped wrappers over the bridge, so they must answer without a
    // store behind them.
    let args = add_line_args(CartId::new());
    let price = line_unit_price(&args, "IDR".parse().expect("IDR parses")).unwrap();
    assert_eq!(price.minor_units, 5_000, "the helper reads the wire price");
    let conn = migrations::fresh_db();
    let unchecked = run_override_line_price_unchecked(&conn, &CartId::new(), &LineId::new(), 1_000);
    assert!(
        unchecked.is_err(),
        "the helper refuses a cart that does not exist: {unchecked:?}"
    );
}

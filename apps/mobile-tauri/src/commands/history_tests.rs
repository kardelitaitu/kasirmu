use super::*;
use foundation::Currency;
use kasirmu_core::{Money, SaleLine};
use kasirmu_test_support::tempdir;

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn make_sale_line(sale_id: &str, sku: &str, qty: i64, unit: i64) -> SaleLine {
    SaleLine {
        id: uuid::Uuid::now_v7().to_string(),
        sale_id: sale_id.into(),
        sku: sku.into(),
        qty,
        unit_price: price(unit),
        line_total: price(unit * qty),
        line_position: 1,
        tax_amount: Money::zero(usd()),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    }
}

// ── SaleListItem ───────────────────────────────────────────────────

// ── F2-7: the estimate note rides the detail DTO ───────────────────

#[test]
fn sale_detail_carries_the_estimate_stamp_when_claimed() {
    let detail = SaleDetail {
        id: "s-est".into(),
        total: price(770),
        subtotal: price(700),
        tax_total: price(70),
        line_count: 1,
        status: "Pending".into(),
        payment_method: Some("cash".into()),
        tendered_minor: Some(770),
        user_id: None,
        created_at: "2026-09-10T00:00:00.000Z".into(),
        lines: vec![],
        tax_estimate_note: Some("{\"estimated\":true,\"computed_tax\":70}".into()),
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: std::collections::BTreeMap::new(),
    };
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(
        json["taxEstimateNote"], "{\"estimated\":true,\"computed_tax\":70}",
        "the badge source rides the wire camelCase"
    );
}

#[test]
fn sale_detail_serializes_null_when_unstamped() {
    let detail = SaleDetail {
        id: "s-est".into(),
        total: price(770),
        subtotal: price(700),
        tax_total: price(70),
        line_count: 1,
        status: "Pending".into(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: "2026-09-10T00:00:00.000Z".into(),
        lines: vec![],
        tax_estimate_note: None,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: std::collections::BTreeMap::new(),
    };
    let json = serde_json::to_value(&detail).unwrap();
    assert!(
        json["taxEstimateNote"].is_null(),
        "NULL = unstamped — absence must never read as a claim"
    );
}

#[test]
fn sale_list_item_debug() {
    let item = SaleListItem {
        id: "s1".into(),
        total: price(5000),
        line_count: 3,
        status: "completed".into(),
        payment_method: Some("cash".into()),
        user_id: Some("u1".into()),
        created_at: "2025-01-01".into(),
        display_code: None,
        faktur_pajak: None,
    };
    let d = format!("{item:?}");
    assert!(d.contains("s1"));
    assert!(d.contains("5000"));
    assert!(d.contains("completed"));
    assert!(d.contains("cash"));
}

#[test]
fn sale_list_item_serialize() {
    let item = SaleListItem {
        id: "s2".into(),
        total: price(7500),
        line_count: 1,
        status: "voided".into(),
        payment_method: None,
        user_id: None,
        created_at: "2025-06-01".into(),
        display_code: None,
        faktur_pajak: None,
    };
    let json = serde_json::to_value(&item).unwrap();
    assert_eq!(json["id"], "s2");
    assert_eq!(json["lineCount"], 1);
    assert_eq!(json["status"], "voided");
    assert!(json["paymentMethod"].is_null());
}

// ── SaleDetail ──────────────────────────────────────────────────────

#[test]
fn sale_detail_debug() {
    let detail = SaleDetail {
        id: "sd1".into(),
        total: price(10000),
        subtotal: price(10000),
        tax_total: price(0),
        line_count: 2,
        status: "completed".into(),
        payment_method: Some("card".into()),
        tendered_minor: Some(12000),
        user_id: Some("u2".into()),
        created_at: "2025-03-15".into(),
        lines: vec![make_sale_line("sd1", "SKU-A", 2, 5000)],
        tax_estimate_note: None,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: std::collections::BTreeMap::new(),
    };
    let d = format!("{detail:?}");
    assert!(d.contains("sd1"));
    assert!(d.contains("SKU-A"));
}

#[test]
fn sale_detail_serialize() {
    let detail = SaleDetail {
        id: "sd2".into(),
        total: price(3000),
        subtotal: price(3000),
        tax_total: price(0),
        line_count: 1,
        status: "completed".into(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: "2025-01-01".into(),
        lines: vec![],
        tax_estimate_note: None,
        display_code: None,
        faktur_pajak: None,
        statutory_number: None,
        discount_percent: 0,
        discount_label: None,
        tip_minor: 0,
        service_charge_minor: 0,
        refunded_qty_by_line: std::collections::BTreeMap::new(),
    };
    let json = serde_json::to_value(&detail).unwrap();
    assert_eq!(json["id"], "sd2");
    assert!(
        json["paymentMethod"].is_null(),
        "camelCase wire: paymentMethod"
    );
    assert!(
        json["tenderedMinor"].is_null(),
        "camelCase wire: tenderedMinor"
    );
    assert!(
        json["taxEstimateNote"].is_null(),
        "camelCase wire: taxEstimateNote"
    );
    assert_eq!(json["lines"].as_array().unwrap().len(), 0);
    // The discount / tip / service-charge block added by the sales-history polish
    // (a4a2f343c) reached this DTO without a single wire assertion, which is why a
    // later field addition broke the build here rather than a test. Pin the
    // camelCase spellings so the next one is a red test, not a compile error.
    assert_eq!(
        json["discountPercent"], 0,
        "camelCase wire: discountPercent"
    );
    assert!(
        json["discountLabel"].is_null(),
        "camelCase wire: discountLabel"
    );
    assert_eq!(json["tipMinor"], 0, "camelCase wire: tipMinor");
    assert_eq!(
        json["serviceChargeMinor"], 0,
        "camelCase wire: serviceChargeMinor"
    );
}

// ── PaymentBreakdown ────────────────────────────────────────────────

#[test]
fn payment_breakdown_debug() {
    let pb = PaymentBreakdown {
        method: "cash".into(),
        count: 15,
        total: 50000,
    };
    let d = format!("{pb:?}");
    assert!(d.contains("cash"));
    assert!(d.contains("15"));
    assert!(d.contains("50000"));
}

#[test]
fn payment_breakdown_serialize() {
    let pb = PaymentBreakdown {
        method: "card".into(),
        count: 42,
        total: 120000,
    };
    let json = serde_json::to_value(&pb).unwrap();
    assert_eq!(json["method"], "card");
    assert_eq!(json["count"], 42);
    assert_eq!(json["total"], 120000);
}

// ── EodReport ───────────────────────────────────────────────────────

#[test]
fn eod_report_debug() {
    let report = EodReport {
        total_sales: 100,
        total_revenue: 500000,
        currency: "IDR".into(),
        payment_breakdown: vec![],
        void_count: 3,
        void_total: 15000,
        discount_count: 10,
        discount_total: 25000,
        hourly_breakdown: vec![],
        receivable_collections_count: 0,
        receivable_collections_total: 0,
        receivable_breakdown: vec![],
        totals_by_currency: vec![],
        mixed_currency: false,
    };
    let d = format!("{report:?}");
    assert!(d.contains("100"));
    assert!(d.contains("IDR"));
}

#[test]
fn eod_report_serialize() {
    let report = EodReport {
        total_sales: 50,
        total_revenue: 250000,
        currency: "USD".into(),
        payment_breakdown: vec![PaymentBreakdown {
            method: "cash".into(),
            count: 30,
            total: 150000,
        }],
        void_count: 1,
        void_total: 5000,
        discount_count: 5,
        discount_total: 10000,
        hourly_breakdown: vec![],
        receivable_collections_count: 0,
        receivable_collections_total: 0,
        receivable_breakdown: vec![],
        totals_by_currency: vec![],
        mixed_currency: false,
    };
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["total_sales"], 50);
    assert_eq!(json["currency"], "USD");
    assert_eq!(json["void_count"], 1);
    assert_ne!(
        json["payment_breakdown"].as_array().unwrap().as_slice(),
        [] as [std::string::String; 0]
    );
}

// ── F-017: the five session-scoped twins must CHECK a permission ────────
//
// `resolve_scope` resolves the session and opens the store database and
// stops there, so a `_scoped` twin that asks nothing after it is a name that
// looks gated and is not — worse than an unscoped door, because it survives
// review. Each case drives the real command twice through the real harness:
// a session whose role lacks the permission must be refused, and the same
// door must open for a session that holds it. Deny comes first in every
// case, because a check that never runs can only fail the deny leg. The
// permission is named by constant, never by a copy of the wire string, and
// the refusal text is checked for what it must not carry.

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const HIST_SALE: &str = "s-hist-1";
const DENIED_TOKEN: &str = "tok-no-perm";
const GRANTED_TOKEN: &str = "tok-granted";

/// Global db seeded with the default roles AND the two test identities; store-a
/// holds one sale row to identify.
///
/// **The identities moved to the global db on 2026-09-25, with the R10 fix.** They
/// used to be seeded into the STORE db, because the doors then gated with
/// `require_permission_for_user` against the store connection — the very shape R10
/// calls the defect, since a store db carries no `users` rows in production
/// (identity lives only in the global db) and the check could therefore only ever
/// deny. The fixture had been arranged to match the broken gate. Under the
/// scope-aware gate the identities belong where the product keeps them, and the
/// `allow` leg of each test now proves the door finds them there.
fn history_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: a migrated-only DB is UNPROVISIONED — no subscription row for the tier
    // gate and no seeded location/instances. This fixture drives a provisioned store.
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    // Identity rows: GLOBAL db, where the scope-aware gate reads them.
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-nope', 'Nope', 'Nothing granted', '[]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
            ('role-full', 'Full', 'Both doors granted', '["sales:view","sales:process","reports:export"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-nope', 'nope', 'hash-not-a-real-pin', 'Nope', 'role-nope', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
            ('user-full', 'full', 'hash-not-a-real-pin', 'Full', 'role-full', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    let conn = state.db_manager.open_store("store-a").unwrap();
    let db = conn.lock().unwrap();
    // A store database is created by migrations only, so the baseline (the `default` location
    // the tier/location gates read) has to be rebuilt here as well.
    kasirmu_core::migrations::seed_provisioned_baseline(&db);
    db.execute_batch(
        r#"INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at) VALUES
            ('s-hist-1', 12000, 'USD', 1, 'completed', 'user-full', '2026-07-10T09:00:00Z');"#
    )
    .unwrap();
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    (state, temp_dir)
}

fn mint(state: &mut AppState, token: &str, user: &str, role: &str) {
    state.session_store.write().unwrap().insert(
        token.into(),
        kasirmu_core::session::SessionContext::new(
            user.into(),
            role.into(),
            "terminal-1".into(),
            "store-a".into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// The refusal must say no, name nothing it should not, and carry no value.
fn assert_refusal_text(cmd: &str, message: &str) {
    assert!(
        !message.is_empty(),
        "{cmd}: an empty refusal tells the cashier nothing"
    );
    for leak in [DENIED_TOKEN, GRANTED_TOKEN, "hash-not-a-real-pin", "12000"] {
        assert!(
            !message.contains(leak),
            "{cmd}: the refusal leaks a session token, a pin hash or a row value"
        );
    }
}

#[tokio::test]
async fn list_sales_scoped_requires_sales_view() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);

    // Deny first: this is the leg a missing check cannot pass.
    let denied = list_sales_scoped(DENIED_TOKEN.into(), None, None, app.state()).await;
    let Err(AppError::PermissionDenied(message)) = denied else {
        panic!("list_sales_scoped let a session without sales:view through: {denied:?}")
    };
    assert_refusal_text("list_sales_scoped", &message);

    // Allow: the same door, same data, one role apart.
    let allowed = list_sales_scoped(GRANTED_TOKEN.into(), None, None, app.state()).await;
    assert!(
        allowed.is_ok(),
        "list_sales_scoped must still open for a session holding sales:view: {allowed:?}"
    );
}

#[tokio::test]
async fn get_sale_scoped_requires_sales_view() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);

    // Deny first: this is the leg a missing check cannot pass.
    let denied = get_sale_scoped(DENIED_TOKEN.into(), HIST_SALE.into(), app.state()).await;
    let Err(AppError::PermissionDenied(message)) = denied else {
        panic!("get_sale_scoped let a session without sales:view through: {denied:?}")
    };
    assert_refusal_text("get_sale_scoped", &message);

    // Allow: the same door, same data, one role apart.
    let allowed = get_sale_scoped(GRANTED_TOKEN.into(), HIST_SALE.into(), app.state()).await;
    assert!(
        allowed.is_ok(),
        "get_sale_scoped must still open for a session holding sales:view: {allowed:?}"
    );
}

#[tokio::test]
async fn export_daily_summary_scoped_requires_reports_export() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);

    // Deny first: this is the leg a missing check cannot pass.
    let denied = export_daily_summary_scoped(DENIED_TOKEN.into(), app.state()).await;
    let Err(AppError::PermissionDenied(message)) = denied else {
        panic!(
            "export_daily_summary_scoped let a session without reports:export through: {denied:?}"
        )
    };
    assert_refusal_text("export_daily_summary_scoped", &message);

    // Allow: the same door, same data, one role apart.
    let allowed = export_daily_summary_scoped(GRANTED_TOKEN.into(), app.state()).await;
    assert!(
        allowed.is_ok(),
        "export_daily_summary_scoped must still open for a session holding reports:export: {allowed:?}"
    );
}

#[tokio::test]
async fn export_sales_by_hour_scoped_requires_reports_export() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);

    // Deny first: this is the leg a missing check cannot pass.
    let denied = export_sales_by_hour_scoped(DENIED_TOKEN.into(), app.state()).await;
    let Err(AppError::PermissionDenied(message)) = denied else {
        panic!(
            "export_sales_by_hour_scoped let a session without reports:export through: {denied:?}"
        )
    };
    assert_refusal_text("export_sales_by_hour_scoped", &message);

    // Allow: the same door, same data, one role apart.
    let allowed = export_sales_by_hour_scoped(GRANTED_TOKEN.into(), app.state()).await;
    assert!(
        allowed.is_ok(),
        "export_sales_by_hour_scoped must still open for a session holding reports:export: {allowed:?}"
    );
}

/// MIXED-CURRENCY GUARD (mirror of bridge `EOD-MIXED-CURRENCY-SUM-01`).
///
/// The sheet cannot add a USD sale to an IDR sale, so the headline is ONE
/// currency's slice: the largest by completed-sales total (IDR 500 000 beats
/// USD 5 000 here — the same fixture the bridge test uses). Before the repair
/// `total_revenue` was 505 000, a number true in no currency, and the payment
/// breakdown carried two unlabelled cash rows.
#[tokio::test]
async fn export_eod_report_scoped_does_not_sum_across_currencies() {
    let (mut state, _dir) = history_state();
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    {
        let conn = state.db_manager.open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            r#"INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at) VALUES
                ('eod-usd', 5000, 'USD', 1, 'completed', 'user-full', strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                ('eod-idr', 500000, 'IDR', 1, 'completed', 'user-full', strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                ('eod-void-usd', 7000, 'USD', 1, 'voided', 'user-full', strftime('%Y-%m-%dT%H:%M:%fZ','now'));
               INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at) VALUES
                ('p-eod-usd', 'eod-usd', 'cash', 5000, 'USD', strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                ('p-eod-idr', 'eod-idr', 'cash', 500000, 'IDR', strftime('%Y-%m-%dT%H:%M:%fZ','now'));"#,
        )
        .unwrap();
    }
    let app = mock_app(state);
    let report = export_eod_report_scoped(GRANTED_TOKEN.into(), app.state())
        .await
        .expect("granted session must get its report");

    assert_eq!(
        report.currency, "IDR",
        "headline = the largest currency slice"
    );
    assert_eq!(
        report.total_revenue, 500000,
        "the USD sale must not be added"
    );
    assert_eq!(report.total_sales, 1, "one IDR sale, not two sales");
    assert!(
        report.payment_breakdown.iter().all(|r| r.total == 500000),
        "breakdown leaked a non-headline currency: {:?}",
        report.payment_breakdown
    );
    assert_eq!(
        report.void_count, 0,
        "the voided USD sale must not be claimed by an IDR sheet"
    );
}
#[tokio::test]
async fn export_eod_report_scoped_requires_reports_export() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);

    // Deny first: this is the leg a missing check cannot pass.
    let denied = export_eod_report_scoped(DENIED_TOKEN.into(), app.state()).await;
    let Err(AppError::PermissionDenied(message)) = denied else {
        panic!("export_eod_report_scoped let a session without reports:export through: {denied:?}")
    };
    assert_refusal_text("export_eod_report_scoped", &message);

    // Allow: the same door, same data, one role apart.
    let allowed = export_eod_report_scoped(GRANTED_TOKEN.into(), app.state()).await;
    assert!(
        allowed.is_ok(),
        "export_eod_report_scoped must still open for a session holding reports:export: {allowed:?}"
    );
}

// ── INVERTED PIN — a voided sale must not reach revenue ─────────────
//
/// INVERTED PIN (C5b). This began as a pin of a known hazard: the EOD header
/// counted voided and pending sales as revenue because
/// `Store::export_daily_summary` filtered on DATE only. That query now
/// carries `status = 'completed'` (C5, crates/kasirmu-core/src/db/sales.rs)
/// and the tablet EOD builder no longer re-implements the body queries
/// (C5b, this file's sibling), so this pin asserts the CORRECTED behaviour:
/// a voided sale is excluded from revenue and reported once, as a void.
///
/// `Store::export_daily_summary` (crates/kasirmu-core/src/db/sales.rs:436)
/// filters on DATE only — no status predicate at all — and consumers
/// then sum or count what comes back: the dashboard tile
/// (ui/src/features/sales/widgets/DailyTotalWidget.tsx), the tablet
/// scoped path (apps/mobile-tauri/src/commands/history.rs:80), and
/// the desktop bridge path (crates/kasirmu-bridge/src/history.rs:203) which
/// feeds the same daily rows into total_sales and total_revenue at
/// crates/kasirmu-reporting/src/eod.rs:273-274. `void_sale`
/// (crates/kasirmu-core/src/db/sales_lifecycle.rs:1389) sets status to
/// voided and never touches total_minor, so cancelled money stays in.
///
/// The contamination is status `voided` plus anything still open: `active`
/// and `pending` sit in the same family, because an open till mid-shift is
/// not revenue yet either. (Held carts are NOT a sale status — they live in
/// held_carts — so they are not what this pin is about.)
///
/// Why it is a reconciliation error rather than a cosmetic one: three lines
/// from the unfiltered sum, the same report filters hard — the payment
/// breakdown requires status completed, the void stats require status voided,
/// the discount stats require completed and a discount. So on a day with one
/// void, total_revenue exceeds the sum of the payment breakdown and the void
/// amount is reported twice in one sheet, once inside total_revenue and once
/// as void_total. A drawer counted against payment_breakdown will NOT equal
/// total_revenue, and nothing on the sheet says why.
///
/// The decision the old pin left open has been made: completed-only. The
/// header now agrees with the payment breakdown, and the voided money still
/// appears on the sheet exactly once — as `void_total`, which is where a
/// merchant reads it. If a future change puts a row back into `total_revenue`
/// that the payment breakdown does not also carry, this pin fails.
#[tokio::test]
async fn known_hazard_daily_totals_count_voided_sales_as_revenue() {
    let (mut state, _dir) = history_state();
    let completed_minor: i64 = 4_000;
    let voided_minor: i64 = 1_500;
    let today = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    {
        let conn = state.db_manager.open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            r#"INSERT INTO sales
                 (id, total_minor, currency, line_count, status, payment_method, user_id, created_at)
               VALUES ('s-pin-completed', ?1, 'USD', 1, 'completed', 'cash', 'user-full', ?2),
                      ('s-pin-voided',    ?3, 'USD', 1, 'active',   'card', 'user-full', ?2);"#,
            rusqlite::params![completed_minor, today, voided_minor],
        )
        .unwrap();
    }
    // The void goes through the real lifecycle method, not a hand-written
    // UPDATE, and the status is read back: a fixture that silently failed to
    // void cannot produce a green pin.
    let conn = state.db_manager.open_store("store-a").unwrap();
    {
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .void_sale("s-pin-voided", "user-full", "pin fixture")
            .expect("the fixture must be able to void its own active sale");
        let back = store
            .get_sale("s-pin-voided")
            .unwrap()
            .expect("voiding must not delete the row");
        assert_eq!(
            back.status,
            kasirmu_core::SaleStatus::Voided,
            "the pin needs a real voided row, got {:?}",
            back.status
        );
        assert_eq!(
            back.total.minor_units, voided_minor,
            "void_sale is expected to leave total_minor alone; if that changed, the hazard this pins changed too"
        );
        let daily = store.export_daily_summary().unwrap();
        assert_eq!(
            daily.len(),
            1,
            "vacuity guard: only the completed sale is revenue, got {} (ids: {:?})",
            daily.len(),
            daily.iter().map(|r| r.sale_id.clone()).collect::<Vec<_>>()
        );
        assert_eq!(
            daily[0].sale_id, "s-pin-completed",
            "the surviving row must be the completed one, not the void"
        );
    }
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);
    let report = export_eod_report_scoped(GRANTED_TOKEN.into(), app.state())
        .await
        .expect("the EOD twin must answer for a session holding reports:export");

    // Half one: the header counts completed sales only.
    assert_eq!(
        report.total_sales, 1,
        "total_sales must count the completed sale and not the void"
    );
    assert_eq!(
        report.total_revenue, completed_minor,
        "the voided sale must not change total revenue"
    );

    // Half two: the body of the same report shares the day and the status
    // predicate, so it reconciles with the header.
    let paid: i64 = report.payment_breakdown.iter().map(|p| p.total).sum();
    assert_eq!(
        paid, completed_minor,
        "the payment breakdown carries the completed sale only"
    );
    assert_eq!(
        report.void_count, 1,
        "the voided row is still reported, exactly once, as a void"
    );
    assert_eq!(
        report.void_total, voided_minor,
        "void_total is where the voided money appears — not inside total_revenue"
    );

    // The pair, stated as the merchant meets it: the drawer counted against
    // the payment breakdown equals the revenue line on the sheet.
    assert_eq!(
        report.total_revenue, paid,
        "the header must reconcile with the payment breakdown"
    );
}

// ── INVERTED PIN — one day definition across the whole EOD sheet ────

/// INVERTED PIN (C5b). This began as a pin of a known hazard: one `EodReport`
/// was assembled from two different answers to “what day is it”. The header
/// half applied the store's offset (`Store::export_daily_summary`,
/// `export_sales_by_hour`), while every money sub-query in the same struct was
/// bare `date(created_at) = date('now')` — the UTC day even for a +07:00
/// store, so a row could be today to `total_revenue` and yesterday to the
/// payment breakdown meant to explain it.
///
/// The decision the old pin left open has been made: the money sub-queries
/// gain the store modifier. Every figure on the sheet now comes from a `Store`
/// query sharing ONE store-local business day (REP-03) — C5 in
/// crates/kasirmu-core/src/db/sales.rs, C5b in this lane's sibling
/// (apps/mobile-tauri/src/commands/history.rs) and the desktop bridge's
/// `build_eod_report`. This pin asserts the corrected behaviour: the boundary
/// row lands in the header AND in the breakdown, and the two reconcile.
///
/// Why nothing ever caught it, kept because it is still the reason the
/// anti-vacuity block below exists. The pin above this one seeds both rows at
/// `chrono::Utc::now()`, and a now-created row satisfies the offset predicate
/// and the bare predicate at once because both sides of each shift together:
/// structurally blind, in whichever door runs it. The second blindness is
/// `tz_modifier` (crates/kasirmu-core/src/db/reports/datetime.rs:61 to :84), which
/// reads the offset from the `locations` table of whichever database it is
/// handed and falls back to `+00:00` for anything unparseable — a name neither
/// an `±HH:MM` offset nor a zone `crate::timezone` knows, which excludes the
/// three Indonesian launch zones — so a misconfigured store makes the halves
/// AGREE and turns this
/// pin green having measured nothing. The anti-vacuity block below is what
/// stops that.
#[tokio::test]
async fn known_hazard_eod_header_and_payment_breakdown_use_different_day_boundaries() {
    const OFFSET_HOURS: i64 = 7;
    let (state, _dir) = history_state();

    // Derived from `now`, not hardcoded: a fixed instant sits in the
    // disagreeing band only while the clock allows it, so a hardcoded pin
    // passes today and rots silently. The time-invariant thing is the CLASS — a
    // row on today's store-local date whose UTC date is not today's UTC date.
    // The control row agrees with both halves, so this cannot pass empty.
    let now = chrono::Utc::now();
    let shift = chrono::Duration::hours(OFFSET_HOURS);
    let local_date = (now + shift).date_naive();
    let mut boundary: Option<chrono::DateTime<chrono::Utc>> = None;
    let mut control: Option<chrono::DateTime<chrono::Utc>> = None;
    for hour in 0..24 {
        let local = local_date
            .and_hms_opt(hour, 30, 0)
            .expect("fixture hour")
            .and_utc();
        let utc = local - shift;
        if (utc + shift).date_naive() != local_date {
            continue;
        }
        if utc.date_naive() != now.date_naive() {
            boundary.get_or_insert(utc);
        } else {
            control.get_or_insert(utc);
        }
    }
    let (boundary_at, control_at) = match (boundary, control) {
        (Some(b), Some(c)) => (b, c),
        _ => panic!("no disagreeing row constructible for +{OFFSET_HOURS}:00"),
    };
    let boundary_local = boundary_at + shift;
    let ts =
        |t: chrono::DateTime<chrono::Utc>| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let boundary_minor: i64 = 3_300;
    let control_minor: i64 = 1_100;

    {
        let db = state.db.lock().await;
        // tz_modifier reads locations.is_primary = 1 from THIS database and
        // nothing else here creates that row: a missed seed means +00:00, which
        // makes both halves agree and turns this pin green having measured
        // nothing. Asserted before it is trusted.
        //
        // An UPDATE, not an INSERT: since the fixture seeds the provisioned baseline
        // (ADR #56 §2.6), 'default' is already the one primary location — the unique partial
        // index on is_primary = 1 refuses a second, and a second primary is not what
        // tz_modifier reads anyway. The affected-row count is the assertion that the row the
        // reader resolves is the row this writes.
        let moved = db
            .execute(
                "UPDATE locations SET timezone = '+07:00' WHERE id = 'default' AND is_primary = 1",
                [],
            )
            .expect("stamp the primary location with a fixed numeric offset");
        assert_eq!(
            moved, 1,
            "the seeded primary location must be the row tz_modifier reads"
        );
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, user_id, created_at) VALUES ('s-tz-boundary', ?1, 'USD', 1, 'completed', 'cash', 'user-full', ?2)",
            rusqlite::params![boundary_minor, ts(boundary_at)],
        )
        .expect("seed the boundary row");
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, user_id, created_at) VALUES ('s-tz-control', ?1, 'USD', 1, 'completed', 'card', 'user-full', ?2)",
            rusqlite::params![control_minor, ts(control_at)],
        )
        .expect("seed the control row");

        // Anti-vacuity, all three before any verdict is asserted.
        let seeded_tz: String = db
            .query_row(
                "SELECT timezone FROM locations WHERE is_primary = 1 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or_else(|e| panic!("no primary location row seeded: {e}"));
        assert_eq!(
            seeded_tz, "+07:00",
            "a +00:00 fallback would make the two boundaries agree and this pass empty"
        );
        let rows: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM sales WHERE id IN ('s-tz-boundary','s-tz-control')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            rows, 2,
            "both rows must exist before judging which day they land in"
        );
        let in_header_day: bool = db
            .query_row(
                "SELECT DATE(?1, '+07:00') = DATE('now', '+07:00')",
                rusqlite::params![ts(boundary_at)],
                |r| r.get(0),
            )
            .unwrap();
        let in_body_day: bool = db
            .query_row(
                "SELECT DATE(?1) = DATE('now')",
                rusqlite::params![ts(boundary_at)],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            in_header_day && !in_body_day,
            "boundary row {boundary_local} local must be today for the header and not today ",
        );
    }

    let report = {
        let db = state.db.lock().await;
        kasirmu_bridge::history::build_eod_report(&db).expect("eod report")
    };

    // 1. The store-local header counts the boundary row.
    assert_eq!(report.total_sales, 2, "the header must see both rows");
    assert_eq!(
        report.total_revenue,
        boundary_minor + control_minor,
        "total_revenue comes from the store-local day, so it includes the boundary row"
    );
    // 2. The payment breakdown, three lines later in the same struct, shares
    //    that day and so carries the boundary row too.
    let breakdown_total: i64 = report.payment_breakdown.iter().map(|row| row.total).sum();
    assert_eq!(
        breakdown_total,
        boundary_minor + control_minor,
        "the breakdown shares the store-local day, so the boundary row at {} UTC is in it",
        ts(boundary_at)
    );
    // 3. The reconciliation a merchant does on the sheet closes.
    assert_eq!(
        breakdown_total, report.total_revenue,
        "sum(payment_breakdown) must equal total_revenue: one sheet, one day",
    );
    //    And the boundary row is what makes that a real check: if the day
    //    definition were bare, the breakdown would drop it.
    assert!(
        breakdown_total > control_minor,
        "vacuity guard: the boundary row must actually be inside the breakdown total,          not just agree by both halves being empty of it"
    );
}

/// Security pin: the unscoped history doors must not be registered.
/// Scoped twins require SALES_VIEW / REPORTS_EXPORT; an unscoped twin
/// beside them is a session-free read of the whole sales history.
#[test]
fn unscoped_history_doors_are_not_registered() {
    let builder = include_str!("../app_builder.rs");
    for door in [
        "commands::history::list_sales,",
        "commands::history::get_sale,",
        "commands::history::export_daily_summary,",
        "commands::history::export_sales_by_hour,",
        "commands::history::export_eod_report,",
    ] {
        assert!(
            !builder.contains(door),
            "{door} is registered without a session; use the scoped twin"
        );
    }
}

// ── List rows carry display code + faktur pajak (Red-first) ─────────
//
// The desktop list door delegates to the bridge, which batch-attaches
// the frozen receipt hierarchy code and the DJP e-Faktur string to
// every row. The tablet carried a native copy with its own DTO that
// had neither field, so a stamped sale listed on the tablet showed
// no display code and no faktur pajak even though both are stored on
// the sale row — and its tier window read the wall clock
// (`effective_tier`) where the bridge reads the monotonic licence
// ledger (`effective_tier_for_connection`, MSL-36), so a clock
// rollback could re-open a lapsed paid history window on the tablet
// alone. Delegating the body closes both drifts at once.
#[tokio::test]
async fn faktur_wrappers_enforce_sales_process_and_reach_the_bridge() {
    let (mut state, _dir) = history_state();
    mint(&mut state, DENIED_TOKEN, "user-nope", "role-nope");
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    let app = mock_app(state);
    let args = StampFakturPajakArgs {
        sale_id: HIST_SALE.into(),
        nsfp: "2600000000123".into(),
        kode_transaksi: None,
    };

    let denied_stamp = stamp_faktur_pajak_scoped(DENIED_TOKEN.into(), args, app.state()).await;
    assert!(matches!(denied_stamp, Err(AppError::PermissionDenied(_))));
    let denied_replacement =
        create_faktur_pengganti_scoped(DENIED_TOKEN.into(), HIST_SALE.into(), app.state()).await;
    assert!(matches!(
        denied_replacement,
        Err(AppError::PermissionDenied(_))
    ));

    let stamped = stamp_faktur_pajak_scoped(
        GRANTED_TOKEN.into(),
        StampFakturPajakArgs {
            sale_id: HIST_SALE.into(),
            nsfp: "2600000000123".into(),
            kode_transaksi: None,
        },
        app.state(),
    )
    .await
    .expect("authorized stamp reaches the bridge");
    assert_eq!(stamped.nsfp, "2600000000123");
    let replacement =
        create_faktur_pengganti_scoped(GRANTED_TOKEN.into(), HIST_SALE.into(), app.state())
            .await
            .expect("authorized replacement reaches the bridge");
    assert_eq!(replacement.nsfp, "2600000000123");
}

#[tokio::test]
async fn list_sales_scoped_rows_carry_display_code_and_faktur_pajak() {
    let (mut state, _dir) = history_state();
    mint(&mut state, GRANTED_TOKEN, "user-full", "role-full");
    {
        let conn = state.db_manager.open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "UPDATE sales SET created_at = strftime('%Y-%m-%dT%H:%M:%fZ','now'), \
             display_code = 'loc-term-261231-staff-0001', \
             faktur_pajak_nsfp = '1234567890123', \
             faktur_pajak_kode_transaksi = '01', \
             faktur_pajak_status = '00' WHERE id = 's-hist-1';",
        )
        .unwrap();
    }
    let app = mock_app(state);

    let allowed = list_sales_scoped(GRANTED_TOKEN.into(), None, None, app.state())
        .await
        .expect("granted session must list sales");
    let row = allowed
        .sales
        .iter()
        .find(|s| s.id == HIST_SALE)
        .expect("the seeded sale must be inside the tier window");
    let json = serde_json::to_value(row).unwrap();
    assert_eq!(
        json["displayCode"], "loc-term-261231-staff-0001",
        "tablet list rows must carry the frozen receipt code like desktop"
    );
    assert_eq!(
        json["fakturPajak"], "01001234567890123",
        "tablet list rows must carry the stamped e-Faktur string like desktop"
    );
}

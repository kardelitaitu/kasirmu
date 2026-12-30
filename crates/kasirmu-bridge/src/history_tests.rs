//! Unit tests for the sales-history DTOs and session rejection (test
//! relocation: moved out of `apps/desktop-client/src/commands/history_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `history.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs from the bridge module directly. The
//! three token-rejection tests drive `BridgeCtx::resolve_session` through
//! the headless `TestBridge` harness instead of the tauri `AppState`.

use super::*;
use crate::testing::TestBridge;

// ── Session token rejection tests ─────────────────────────────────

#[test]
fn list_sales_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn get_sale_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn export_reports_scoped_reject_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Phase 6: e-Faktur tests ────────────────────────────────────────

#[test]
fn stamp_faktur_pajak_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn create_faktur_pengganti_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("bad-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Slice 9: scoped doors (refusal + reads) ───────────────────────

fn slice9_seed_sales(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    for (id, total, status) in [
        ("sale-9a", 5_000_i64, "completed"),
        ("sale-9b", 2_000, "completed"),
        ("sale-9p", 7_000, "pending"),
    ] {
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at) \
             VALUES (?1, ?2, 'USD', 1, ?3, 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![id, total, status],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn slice9_history_scoped_reads_and_exports() {
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    let ctx = bridge.ctx();

    let listed = list_sales_scoped(&ctx, &view).await.unwrap();
    assert_eq!(
        listed.sales.len(),
        3,
        "list carries pending too; EOD is completed-only"
    );
    assert!(listed.sales.iter().any(|s| s.id == "sale-9a"));
    let bounded = list_sales_scoped_bounded(&ctx, &view, Some(1), Some(0))
        .await
        .unwrap();
    assert_eq!(bounded.sales.len(), 1, "limit pushed down");
    let beyond = list_sales_scoped_bounded(&ctx, &view, Some(10), Some(99))
        .await
        .unwrap();
    assert!(
        beyond.sales.is_empty(),
        "offset past end is empty, not error"
    );

    let detail = get_sale_scoped(&ctx, &view, "sale-9a")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.total.minor_units, 5_000);
    assert!(
        get_sale_scoped(&ctx, &view, "ghost")
            .await
            .unwrap()
            .is_none()
    );
    assert!(get_sale_scoped(&ctx, &view, "").await.unwrap().is_none());

    assert!(
        !export_daily_summary_scoped(&ctx, &export)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        !export_sales_by_hour_scoped(&ctx, &export)
            .await
            .unwrap()
            .is_empty()
    );
    let eod = export_eod_report_scoped(&ctx, &export).await.unwrap();
    assert_eq!(eod.total_sales, 2);
    assert_eq!(eod.total_revenue, 7_000);
}

#[tokio::test]
async fn slice9_history_refusals() {
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let ctx = bridge.ctx();

    // Wrong-permission tokens refuse every door they do not hold.
    assert!(matches!(
        export_daily_summary_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        export_eod_report_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_sales_scoped(&ctx, &process).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sale_scoped(&ctx, &process, "sale-9a").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &view,
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Invalid session refuses all doors.
    assert!(matches!(
        list_sales_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_sale_scoped(&ctx, "bogus", "x").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_sales_by_hour_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_faktur_pengganti_scoped(&ctx, "bogus", "x").await,
        Err(BridgeError::InvalidSession)
    ));

    // Faktur refusals: ghost sale, malformed NSFP, pengganti before stamp.
    assert!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &process,
            StampFakturPajakArgs {
                sale_id: "ghost".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None
            },
        )
        .await
        .is_err()
    );
    assert!(
        stamp_faktur_pajak_scoped(
            &ctx,
            &process,
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "123".into(),
                kode_transaksi: None
            },
        )
        .await
        .is_err()
    );
    assert!(
        create_faktur_pengganti_scoped(&ctx, &process, "sale-9b")
            .await
            .is_err()
    );
    assert!(
        create_faktur_pengganti_scoped(&ctx, &process, "ghost")
            .await
            .is_err()
    );

    // Happy path: stamp then pengganti, detail carries the faktur.
    let stamped = stamp_faktur_pajak_scoped(
        &ctx,
        &process,
        StampFakturPajakArgs {
            sale_id: "sale-9a".into(),
            nsfp: "2600000000123".into(),
            kode_transaksi: Some("01".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(stamped.nsfp, "2600000000123");
    let detail = get_sale_scoped(&ctx, &view, "sale-9a")
        .await
        .unwrap()
        .unwrap();
    assert!(detail.faktur_pajak.is_some());
    let pengganti = create_faktur_pengganti_scoped(&ctx, &process, "sale-9a")
        .await
        .unwrap();
    assert_eq!(pengganti.nsfp, "2600000000123");
}

// ── Slice 26c: history uncovered doors ───────────────────────────────
//
// The slice-25 measurement left history.rs with 21 uncovered lines:
// the void-only EOD slice (never seeded), the list/detail mapping
// over fully-populated rows (display code and faktur were only ever
// None on the list door), the subscription faults behind the list
// door, and the unsafe-store / poisoned-lock / broken-table arms of
// every scoped door. The void-only pin also exposed a headline bug:
// a day with only a voided USD sale and an IDR piutang collection
// picked the void's currency as the headline and filtered the
// collection off the sheet entirely.

fn s26c_store_exec(bridge: &TestBridge, sql: &str) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(sql).unwrap();
}

/// Every history door, normalised to `Result<(), BridgeError>` so one
/// fault posture can be asserted across all of them.
async fn s26c_all_history_doors(
    bridge: &TestBridge,
    view: &str,
    process: &str,
    export: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "list_sales",
            list_sales_scoped(&ctx, view).await.map(|_| ()),
        ),
        (
            "get_sale",
            get_sale_scoped(&ctx, view, "sale-9a").await.map(|_| ()),
        ),
        (
            "stamp_faktur_pajak",
            stamp_faktur_pajak_scoped(
                &ctx,
                process,
                StampFakturPajakArgs {
                    sale_id: "sale-9a".into(),
                    nsfp: "2600000000123".into(),
                    kode_transaksi: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "create_faktur_pengganti",
            create_faktur_pengganti_scoped(&ctx, process, "sale-9a")
                .await
                .map(|_| ()),
        ),
        (
            "export_daily_summary",
            export_daily_summary_scoped(&ctx, export).await.map(|_| ()),
        ),
        (
            "export_sales_by_hour",
            export_sales_by_hour_scoped(&ctx, export).await.map(|_| ()),
        ),
        (
            "export_eod_report",
            export_eod_report_scoped(&ctx, export).await.map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s26c_history_list_and_detail_map_every_field_and_cap_old_sales() {
    // One fully-populated sale with distinct values in every field,
    // so a swapped mapping (display code <-> faktur, tip <-> service,
    // subtotal <-> tax) cannot pass. The list door previously only
    // ever mapped rows whose display_code and faktur were None.
    let bridge = TestBridge::new();
    s26c_store_exec(
        &bridge,
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            subtotal_minor, tax_total_minor, tip_minor, service_charge_minor,
                            display_code, tax_estimate_note, statutory_number,
                            faktur_pajak_nsfp, faktur_pajak_kode_transaksi, faktur_pajak_status,
                            created_at, updated_at)
         VALUES ('s26c-rich', 12345, 'USD', 2, 'completed', 'card',
                 13000, 7, 'Senior', 'user-rich',
                 11000, 1345, 111, 222,
                 'LOC1-TERM1-261227-STF-0001', '{\"estimated\":true}', 'INV-2026-0042',
                 '2600000000123', '01', '00',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('s26c-line1', 's26c-rich', 'RICH-1', 3, 4000, 12000, 'USD', 1),
                ('s26c-line2', 's26c-rich', 'RICH-2', 1, 345, 345, 'USD', 2);
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('s26c-refund', 's26c-rich', 4000, 'USD', 'damaged', '', 'user-rich',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('s26c-refund-line', 's26c-refund', 's26c-line1', 'RICH-1', 1, 4000, 4000, 'USD',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'));
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
         VALUES ('s26c-old', 999, 'USD', 1, 'completed', 'cash',
                 strftime('%Y-%m-%dT%H:%M:%fZ','now','-400 days'),
                 strftime('%Y-%m-%dT%H:%M:%fZ','now','-400 days'));",
    );
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let ctx = bridge.ctx();

    let listed = list_sales_scoped(&ctx, &view).await.unwrap();
    assert!(
        listed.sales_history_capped,
        "the free tier window is applied and must say so"
    );
    assert_eq!(
        listed.sales.len(),
        1,
        "the 400-day-old sale is outside the window"
    );
    let item = &listed.sales[0];
    assert_eq!(item.id, "s26c-rich");
    assert_eq!(item.total.minor_units, 12345);
    assert_eq!(item.total.currency.to_string(), "USD");
    assert_eq!(item.line_count, 2);
    assert_eq!(item.status, "Completed");
    assert_eq!(item.payment_method.as_deref(), Some("card"));
    assert_eq!(item.user_id.as_deref(), Some("user-rich"));
    assert_eq!(
        item.display_code.as_deref(),
        Some("LOC1-TERM1-261227-STF-0001"),
        "the frozen receipt code rides the list row"
    );
    assert_eq!(
        item.faktur_pajak.as_deref(),
        Some("01002600000000123"),
        "the formatted 17-digit faktur rides the list row, not the display code"
    );

    // A zero limit clamps to one row rather than erroring or
    // returning the whole history.
    let bounded = list_sales_scoped_bounded(&ctx, &view, Some(0), None)
        .await
        .unwrap();
    assert_eq!(bounded.sales.len(), 1, "limit 0 clamps to a single row");

    let detail = get_sale_scoped(&ctx, &view, "s26c-rich")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail.id, "s26c-rich");
    assert_eq!(detail.total.minor_units, 12345);
    assert_eq!(detail.subtotal.minor_units, 11000, "subtotal, not tax");
    assert_eq!(detail.tax_total.minor_units, 1345, "tax, not subtotal");
    assert_eq!(detail.line_count, 2);
    assert_eq!(detail.status, "Completed");
    assert_eq!(detail.payment_method.as_deref(), Some("card"));
    assert_eq!(detail.tendered_minor, Some(13000));
    assert_eq!(detail.user_id.as_deref(), Some("user-rich"));
    assert_eq!(detail.lines.len(), 2);
    assert_eq!(detail.lines[0].sku, "RICH-1");
    assert_eq!(detail.lines[0].qty, 3);
    assert_eq!(
        detail.display_code.as_deref(),
        Some("LOC1-TERM1-261227-STF-0001")
    );
    assert_eq!(
        detail.tax_estimate_note.as_deref(),
        Some("{\"estimated\":true}")
    );
    let faktur = detail.faktur_pajak.expect("stamped faktur on the detail");
    assert_eq!(faktur.nsfp, "2600000000123");
    assert_eq!(faktur.kode_transaksi, "01");
    assert_eq!(faktur.status, "00");
    assert_eq!(faktur.formatted, "01002600000000123");
    assert_eq!(detail.statutory_number.as_deref(), Some("INV-2026-0042"));
    assert_eq!(detail.discount_percent, 7);
    assert_eq!(detail.discount_label.as_deref(), Some("Senior"));
    assert_eq!(detail.tip_minor, 111, "tip, not service");
    assert_eq!(detail.service_charge_minor, 222, "service, not tip");
    assert_eq!(
        detail.refunded_qty_by_line.get("s26c-line1"),
        Some(&1),
        "one of the three RICH-1 units is already back"
    );
    assert_eq!(detail.refunded_qty_by_line.get("s26c-line2"), None);

    // The detail door has no history window: the old sale the list
    // capped away is still fetchable by id.
    let old = get_sale_scoped(&ctx, &view, "s26c-old")
        .await
        .unwrap()
        .expect("detail reads past the list window");
    assert_eq!(old.total.minor_units, 999);
}

#[tokio::test]
async fn s26c_history_unsafe_store_and_poisoned_lock_refuse_every_door() {
    // Unsafe store id: every door refuses Internal at the store
    // open — including the list door, whose subscription read runs
    // against the global DB first.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let mut unsafe_tokens = Vec::new();
    for permission in [
        permissions::SALES_VIEW,
        permissions::SALES_PROCESS,
        permissions::REPORTS_EXPORT,
    ] {
        let token = bridge.token_granting(permission).await;
        let mut session = bridge
            .sessions()
            .read()
            .unwrap()
            .get(&token)
            .expect("token_granting registered the session")
            .clone();
        session.store_id = "../s26c-escape".into();
        let unsafe_token = format!("unsafe-{permission}");
        bridge
            .sessions()
            .write()
            .unwrap()
            .insert(unsafe_token.clone(), session);
        unsafe_tokens.push(unsafe_token);
    }
    let doors = s26c_all_history_doors(
        &bridge,
        &unsafe_tokens[0],
        &unsafe_tokens[1],
        &unsafe_tokens[2],
    )
    .await;
    assert_eq!(doors.len(), 7, "every history door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }

    // Poisoned store lock: Internal naming the lock on every door,
    // never an empty list, a missing sale, or a stamped faktur.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    // Control: the same setup answers before the poison.
    assert_eq!(
        list_sales_scoped(&bridge.ctx(), &view)
            .await
            .unwrap()
            .sales
            .len(),
        3
    );
    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let doors = s26c_all_history_doors(&bridge, &view, &process, &export).await;
    assert_eq!(doors.len(), 7, "every history door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s26c_history_remaining_session_and_permission_gates() {
    // The gates slice 9 did not reach: bogus tokens on the stamp,
    // daily-summary and EOD doors, and view-only tokens on the
    // pengganti and sales-by-hour doors.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let ctx = bridge.ctx();

    assert!(matches!(
        stamp_faktur_pajak_scoped(
            &ctx,
            "bogus",
            StampFakturPajakArgs {
                sale_id: "sale-9a".into(),
                nsfp: "2600000000123".into(),
                kode_transaksi: None,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_daily_summary_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        export_eod_report_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_faktur_pengganti_scoped(&ctx, &view, "sale-9a").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        export_sales_by_hour_scoped(&ctx, &view).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn s26c_history_list_subscription_faults_refuse() {
    // No subscription row at all: the list door refuses Internal
    // rather than guessing a history window.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch("DELETE FROM tenant_subscription;")
            .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("a missing subscription must refuse the list");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("subscription not found")),
        "expected the missing-subscription Internal, got {err:?}"
    );

    // A broken subscription table is a Core fault, not the
    // missing-row Internal and not an uncapped list.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch("ALTER TABLE tenant_subscription RENAME TO s26c_subscription_gone;")
            .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("a broken subscription table must fault the list");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected a Core subscription fault, got {err:?}"
    );

    // A tampered licence payload: load degrades the row to Free,
    // and the list door then refuses on signature verification
    // rather than serving history under an unverifiable row.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    {
        let db = bridge.ctx().lock_global().await;
        db.execute_batch(
            "UPDATE tenant_subscription
             SET tier_key = 'premium', signature = 'forged-signature',
                 signed_payload = '{\"tier_key\":\"premium\"}';",
        )
        .unwrap();
    }
    let err = list_sales_scoped(&bridge.ctx(), &view)
        .await
        .expect_err("an unverifiable subscription must refuse the list");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::InvalidSubscriptionSignature,
                ..
            }
        ),
        "expected the signature refusal, got {err:?}"
    );
}

#[tokio::test]
async fn s26c_history_broken_tables_refuse_instead_of_empty_or_partial() {
    // Sales table gone: every read/export door faults Core rather
    // than answering empty, missing, or a zeroed sheet.
    let bridge = TestBridge::new();
    slice9_seed_sales(&bridge);
    let view = bridge.token_granting(permissions::SALES_VIEW).await;
    let process = bridge.token_granting(permissions::SALES_PROCESS).await;
    let export = bridge.token_granting(permissions::REPORTS_EXPORT).await;
    s26c_store_exec(&bridge, "DROP TABLE sales;");
    for (door, result) in s26c_all_history_doors(&bridge, &view, &process, &export).await {
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "{door} with a broken sales table must fault Core: {result:?}"
        );
    }

    // The list door's batch sub-reads fault individually: a renamed
    // display-code or faktur column must not degrade to None codes.
    for column in ["display_code", "faktur_pajak_nsfp"] {
        let bridge = TestBridge::new();
        slice9_seed_sales(&bridge);
        let view = bridge.token_granting(permissions::SALES_VIEW).await;
        s26c_store_exec(
            &bridge,
            &format!("ALTER TABLE sales RENAME COLUMN {column} TO s26c_gone;"),
        );
        let err = list_sales_scoped(&bridge.ctx(), &view)
            .await
            .expect_err("a broken list sub-read must fault the list");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "renamed {column}: expected a Core fault, got {err:?}"
        );
    }

    // The detail door's sub-reads likewise: each renamed column (or
    // the dropped refund-lines table) faults the detail rather than
    // answering a partial sale with the field silently absent.
    for sql in [
        "ALTER TABLE sales RENAME COLUMN tax_estimate_note TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN display_code TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN faktur_pajak_nsfp TO s26c_gone;",
        "ALTER TABLE sales RENAME COLUMN statutory_number TO s26c_gone;",
        "DROP TABLE refund_lines;",
    ] {
        let bridge = TestBridge::new();
        slice9_seed_sales(&bridge);
        let view = bridge.token_granting(permissions::SALES_VIEW).await;
        s26c_store_exec(&bridge, sql);
        let err = get_sale_scoped(&bridge.ctx(), &view, "sale-9a")
            .await
            .expect_err("a broken detail sub-read must fault the detail");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{sql}: expected a Core fault, got {err:?}"
        );
    }
}

// ── EOD bridge wrapper: typed reporting error -> wire variant ──────
//
// The builder and its behaviour pins live in `kasirmu_reporting::eod`
// since ceiling bank slice B; these two pins keep the delegation's
// error mapping honest: overflow stays `Invalid`, store faults stay
// `Core` with their discriminator.

#[test]
fn eod_bridge_wrapper_maps_overflow_to_invalid() {
    // Two methods in separate hourly buckets, each just under i64::MAX:
    // every SQL sum fits, only the reporting fold can overflow.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    for (method, hour) in [("cash", 1_u32), ("card", 2_u32)] {
        let created_at = format!(
            "{}T{hour:02}:00:00.000Z",
            chrono::Utc::now().format("%Y-%m-%d")
        );
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, 'completed', ?3, ?4, ?4)",
            rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                i64::MAX - 10,
                method,
                created_at
            ],
        )
        .expect("seed sale");
    }
    match build_eod_report(&conn) {
        Err(BridgeError::Invalid(m)) => {
            assert_eq!(m, "EOD report total overflow", "wire message unchanged")
        }
        other => panic!("expected the EOD overflow Invalid, got {other:?}"),
    }
}

#[test]
fn eod_bridge_wrapper_maps_store_fault_to_core() {
    let conn = crate::testing::temp_conn();
    conn.execute_batch("ALTER TABLE sales RENAME COLUMN payment_method TO eod_gone;")
        .unwrap();
    assert!(
        matches!(build_eod_report(&conn), Err(BridgeError::Core { .. })),
        "a broken breakdown query stays a Core fault on the wire"
    );
}

#[test]
fn eod_bridge_wrapper_folds_duplicate_method_rows() {
    // Duplicate-row fold: the core breakdown queries COALESCE a NULL
    // method for display ('other' for sales, 'cash' for collections)
    // but GROUP BY the raw column, so a NULL-method row and a literal
    // 'other'/'cash' row reach the sheet as two rows with the same
    // method; blank and case/trim variants split further (collections
    // cannot be NULL -- the column is NOT NULL -- but blank/case rows
    // split the same way). The twin
    // payment-method breakdown normalizes lower(trim(...)) and files
    // blank under 'other'. The sheet must show one row per method,
    // with counts/totals conserved.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("UPDATE locations SET timezone = 'UTC';")
        .unwrap();
    let now = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S.000Z")
        .to_string();
    for (id, method, total) in [
        ("fold-null", None, 100_i64),
        ("fold-other", Some("other"), 200),
        ("fold-blank", Some(""), 50),
        ("fold-cash-pad", Some(" Cash "), 30),
        ("fold-cash", Some("cash"), 20),
    ] {
        conn.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, created_at, updated_at)
             VALUES (?1, ?2, 'USD', 1, 'completed', ?3, ?4, ?4)",
            rusqlite::params![id, total, method, now],
        )
        .expect("seed sale");
    }
    conn.execute_batch(&format!(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES ('fold-c1', 'A', '{now}', '{now}');
         INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor, paid_minor, currency, status, note, created_at, updated_at)
         VALUES ('fold-r1', 'default', 'fold-c1', 'pos', 'INV', 1050, 1050, 'USD', 'paid', '', '{now}', '{now}');"
    ))
    .unwrap();
    for (id, method, amount) in [
        ("fold-p1", Some("cash"), 700_i64),
        ("fold-p2", Some(" Cash "), 300),
        ("fold-p3", Some(""), 50),
    ] {
        conn.execute(
            "INSERT INTO receivable_payments (id, tenant_id, receivable_id, amount_minor, currency, method, paid_at, note)
             VALUES (?1, 'default', 'fold-r1', ?2, 'USD', ?3, ?4, 'settled')",
            rusqlite::params![id, amount, method, now],
        )
        .expect("seed collection");
    }

    let report = build_eod_report(&conn).expect("EOD report");
    assert_eq!(report.total_sales, 5);
    assert_eq!(report.total_revenue, 400, "fold conserves revenue");
    let rows: Vec<(&str, i64, i64)> = report
        .payment_breakdown
        .iter()
        .map(|r| (r.method.as_str(), r.count, r.total))
        .collect();
    assert_eq!(
        rows,
        vec![("other", 3, 350), ("cash", 2, 50)],
        "one row per method, largest first"
    );
    assert_eq!(report.receivable_collections_count, 3);
    assert_eq!(report.receivable_collections_total, 1050);
    let collections: Vec<(&str, i64, i64)> = report
        .receivable_breakdown
        .iter()
        .map(|r| (r.method.as_str(), r.count, r.total))
        .collect();
    assert_eq!(collections, vec![("cash", 3, 1050)]);
}

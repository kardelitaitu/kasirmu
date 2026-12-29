//! Unit tests for the refund command bodies (Wave-D test relocation:
//! moved out of `apps/desktop-client/src/commands/refunds_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `refunds.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs, args and the `kasirmu_core` store types
//! the module imports. The two Store-level refund-arithmetic tests run
//! against `kasirmu_core`'s fully migrated in-memory database exactly as
//! before (the store work is not Tauri-coupled); session rejection goes
//! through the bridge context's shared session map; DTO and serde
//! assertions are verbatim.

use super::*;
use crate::testing::TestBridge;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    crate::testing::temp_conn()
}

fn seed_completed_sale(conn: &Connection) -> String {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('sale-1', 700, 'USD', 2, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('sl-1', 'sale-1', 'COFFEE', 2, 350, 700, 'USD', 1);"
    ).unwrap();
    "sale-1".to_string()
}

#[test]
fn process_full_refund() {
    let conn = fresh_conn();
    let sale_id = seed_completed_sale(&conn);
    let store = Store::new(&conn);

    let lines = [RefundLineArg {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        qty: 2,
        unit_price_minor: 350,
        currency: "USD".into(),
        line_total_minor: 700,
    }];

    let refund_lines: Vec<RefundLine> = lines
        .iter()
        .map(|l| {
            let currency: kasirmu_core::Currency = l.currency.parse().unwrap();
            RefundLine::new(
                &l.sale_line_id,
                &l.sku,
                l.qty,
                Money {
                    minor_units: l.unit_price_minor,
                    currency,
                },
                Money {
                    minor_units: l.line_total_minor,
                    currency,
                },
            )
        })
        .collect();

    let refund = Refund::new(
        &sale_id,
        Money {
            minor_units: 700,
            currency: "USD".parse().unwrap(),
        },
        "Customer changed mind",
        "",
        "user-1",
        refund_lines,
    );

    store.create_refund(&refund).unwrap();

    let refunds = store.list_refunds_for_sale(&sale_id).unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].total.minor_units, 700);
    assert_eq!(refunds[0].lines.len(), 1);
}

#[test]
fn refund_nonexistent_sale_fails() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let lines = vec![RefundLine::new(
        "sl-x",
        "COFFEE",
        1,
        Money {
            minor_units: 350,
            currency: "USD".parse().unwrap(),
        },
        Money {
            minor_units: 350,
            currency: "USD".parse().unwrap(),
        },
    )];
    let refund = Refund::new(
        "nonexistent",
        Money {
            minor_units: 350,
            currency: "USD".parse().unwrap(),
        },
        "test",
        "",
        "user-1",
        lines,
    );
    let result = store.create_refund(&refund);
    assert!(result.is_err());
}

// ── C64: the completed-sale guard is what makes the clamp unreachable ──

/// A NON-completed sale must be refused, and this guard is load-bearing
/// rather than defensive.
///
/// WHY IT MATTERS BEYOND "bad input". `total_spent_minor` is an increment on
/// completion (sales_lifecycle.rs:56) and a CLAMPED subtraction on refund
/// (db/refunds.rs:570 -> reverse_customer_spend_on_refund at :1025 -> the
/// `MAX(total_spent_minor - ?1, 0)` floor at db/customers.rs:404), so refunding
/// a sale that never completed reverses spend
/// that was never accrued: the floor eats the reversal, and the later
/// transition to completed then adds the FULL sale on top of a base that
/// never absorbed the refund — a silent double-count.
///
/// That arithmetic is reachable in principle and is pinned in `kasirmu-core`
/// by `the_refund_before_accrual_ordering_is_unreachable_and_the_floor_is_why_it_is_safe`.
/// What makes it unreachable in PRACTICE is this check, and until now nothing
/// tested it: every case in this file calls `store.create_refund` directly,
/// which has no status predicate at all.
#[test]
fn process_refund_unchecked_refuses_a_sale_that_never_completed() {
    let conn = fresh_conn();
    seed_completed_sale(&conn);
    // The exact ordering C64 describes: the sale exists but has not accrued.
    conn.execute(
        "UPDATE sales SET status = 'pending' WHERE id = 'sale-1'",
        [],
    )
    .unwrap();

    let lines = [RefundLineArg {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 350,
        currency: "USD".into(),
        line_total_minor: 350,
    }];

    let err = process_refund_unchecked(&conn, "sale-1", "too early", None, "user-1", &lines)
        .expect_err("a pending sale must not be refundable");
    assert!(
        err.to_string().contains("only completed sales"),
        "the refusal must name the rule, got: {err}"
    );

    // And nothing was written: the guard runs before any mutation.
    let refund_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE sale_id = 'sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(refund_rows, 0, "a refused refund must leave no refunds row");
}

// ── DTO struct tests ─────────────────────────────────────────────

#[test]
fn refund_line_arg_fields() {
    let arg = RefundLineArg {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        qty: 2,
        unit_price_minor: 350,
        currency: "USD".into(),
        line_total_minor: 700,
    };
    assert_eq!(arg.sale_line_id, "sl-1");
    assert_eq!(arg.sku, "COFFEE");
    assert_eq!(arg.qty, 2);
    assert_eq!(arg.unit_price_minor, 350);
    assert_eq!(arg.currency, "USD");
    assert_eq!(arg.line_total_minor, 700);
}

#[test]
fn refund_line_arg_debug() {
    let arg = RefundLineArg {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".into(),
        line_total_minor: 100,
    };
    let debug = format!("{arg:?}");
    assert!(debug.contains("COFFEE"));
}

#[test]
fn process_refund_args_debug() {
    let args = ProcessRefundArgs {
        sale_id: "sale-1".into(),
        reason: "Customer changed mind".into(),
        note: Some("Returned item".into()),
        user_id: "user-1".into(),
        lines: vec![],
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("sale-1"));
    assert!(debug.contains("changed mind"));
}

#[test]
fn process_refund_result_fields() {
    let result = ProcessRefundResult {
        refund_id: "ref-1".into(),
        total_minor: 700,
    };
    assert_eq!(result.refund_id, "ref-1");
    assert_eq!(result.total_minor, 700);
}

// ── Scoped struct & token tests ─────────────────────────────────

#[test]
fn process_refund_scoped_args_deserialize() {
    // camelCase — the exact format the frontend sends
    // (ui/src/api/sales.ts ProcessRefundScopedArgs: { saleId, reason, note, lines }).
    let json = r##"{"saleId":"sale-1","reason":"Changed mind","note":null,"lines":[]}"##;
    let args: ProcessRefundScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "sale-1");
    assert_eq!(args.reason, "Changed mind");
    assert!(args.note.is_none());
}

#[test]
fn process_refund_scoped_args_debug() {
    let args = ProcessRefundScopedArgs {
        sale_id: "sale-1".into(),
        reason: "Changed mind".into(),
        note: Some("Note".into()),
        lines: vec![],
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("sale-1"));
}

#[test]
fn process_refund_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Bug #11: invalid currency must not silently fall back ────

// ── Frontend camelCase parity (Bug #13) ──────────────────────────────
//
// The frontend (ui/src/api/sales.ts) sends camelCase keys:
//   RefundLineArg:      { saleLineId, sku, qty, unitPriceMinor, currency, lineTotalMinor }
//   ProcessRefundArgs:  { saleId, reason, note, userId, lines }
//   ProcessRefundScopedArgs: { saleId, reason, note, lines }
// wrapped in { args: { ... } }. Tauri does NOT rename struct fields
// — serde uses the exact field names. Without #[serde(rename_all =
// "camelCase")], serde looks for "sale_line_id"/"unit_price_minor"/
// "line_total_minor"/"sale_id"/"user_id" and fails on the real
// frontend payload, breaking every refund call.

#[test]
fn refund_line_arg_deserialize_frontend_camelcase() {
    let json = r##"{"saleLineId":"sl-1","sku":"COFFEE","qty":2,"unitPriceMinor":350,"currency":"USD","lineTotalMinor":700}"##;
    let line: RefundLineArg = serde_json::from_str(json)
        .expect("RefundLineArg must accept the frontend's camelCase payload");
    assert_eq!(line.sale_line_id, "sl-1");
    assert_eq!(line.unit_price_minor, 350);
    assert_eq!(line.line_total_minor, 700);
}

#[test]
fn process_refund_args_deserialize_frontend_camelcase() {
    let json = r##"{"saleId":"sale-1","reason":"Customer return","note":"damaged","userId":"u1","lines":[{"saleLineId":"sl-1","sku":"COFFEE","qty":2,"unitPriceMinor":350,"currency":"USD","lineTotalMinor":700}]}"##;
    let args: ProcessRefundArgs = serde_json::from_str(json)
        .expect("ProcessRefundArgs must accept the frontend's camelCase payload");
    assert_eq!(args.sale_id, "sale-1");
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.lines.len(), 1);
    assert_eq!(args.lines[0].sale_line_id, "sl-1");
}

#[test]
fn process_refund_scoped_args_deserialize_frontend_camelcase() {
    let json = r##"{"saleId":"sale-1","reason":"Customer return","note":null,"lines":[]}"##;
    let args: ProcessRefundScopedArgs = serde_json::from_str(json)
        .expect("ProcessRefundScopedArgs must accept the frontend's camelCase payload");
    assert_eq!(args.sale_id, "sale-1");
    assert_eq!(args.reason, "Customer return");
    assert!(args.lines.is_empty());
}

#[test]
fn process_refund_result_serializes_frontend_camelcase() {
    // Response-side half of Bug #13: the UI reads result.refundId /
    // result.totalMinor (ui/src/api/sales.ts ProcessRefundResult,
    // the refund modal), so the serialized keys must be
    // camelCase — snake_case here rendered an undefined amount on desktop
    // while the call itself succeeded (same class as the SaleDetail drift
    // fixed in bfe8b885, backend as the drift side).
    let result = ProcessRefundResult {
        refund_id: "ref-1".into(),
        total_minor: 700,
    };
    let json = serde_json::to_string(&result).expect("ProcessRefundResult must serialize");
    assert!(
        json.contains("\"refundId\""),
        "expected camelCase refundId, got: {json}"
    );
    assert!(
        json.contains("\"totalMinor\""),
        "expected camelCase totalMinor, got: {json}"
    );
    assert!(
        !json.contains("refund_id") && !json.contains("total_minor"),
        "snake_case keys leaked: {json}"
    );
}

// ── Slice 10: unchecked arithmetic refusals + scoped doors ─────────

fn slice10_line(currency: &str, total: i64) -> RefundLineArg {
    RefundLineArg {
        sale_line_id: "sl-1".into(),
        sku: "COFFEE".into(),
        qty: 1,
        unit_price_minor: total,
        currency: currency.into(),
        line_total_minor: total,
    }
}

#[test]
fn process_refund_unchecked_happy_and_arithmetic_refusals() {
    let conn = fresh_conn();
    seed_completed_sale(&conn);

    let ok = process_refund_unchecked(
        &conn,
        "sale-1",
        "changed mind",
        Some("note"),
        "user-1",
        &[slice10_line("USD", 350)],
    )
    .expect("happy refund");
    assert_eq!(ok.total_minor, 350);
    assert!(!ok.refund_id.is_empty());
    assert_eq!(
        Store::new(&conn)
            .list_refunds_for_sale("sale-1")
            .unwrap()
            .len(),
        1
    );

    // Unknown sale names itself.
    let err = process_refund_unchecked(&conn, "ghost", "r", None, "u", &[slice10_line("USD", 1)])
        .expect_err("ghost sale");
    assert!(err.to_string().contains("not found"), "got {err}");

    // Invalid currency code refuses instead of falling back to sale currency.
    let err = process_refund_unchecked(&conn, "sale-1", "r", None, "u", &[slice10_line("USDD", 1)])
        .expect_err("bad currency");
    assert!(err.to_string().contains("invalid currency"), "got {err}");

    // Line currency differing from the sale currency refuses at the total fold.
    let err = process_refund_unchecked(&conn, "sale-1", "r", None, "u", &[slice10_line("IDR", 1)])
        .expect_err("currency mismatch");
    assert!(err.to_string().contains("mismatch"), "got {err}");

    // Overflow of the running total refuses rather than wrapping.
    let err = process_refund_unchecked(
        &conn,
        "sale-1",
        "r",
        None,
        "u",
        &[slice10_line("USD", i64::MAX), slice10_line("USD", 1)],
    )
    .expect_err("overflow");
    assert!(err.to_string().contains("overflow"), "got {err}");

    // Only the happy refund was written.
    assert_eq!(
        Store::new(&conn)
            .list_refunds_for_sale("sale-1")
            .unwrap()
            .len(),
        1,
        "refused refunds must not persist"
    );
}

#[tokio::test]
async fn refund_scoped_doors_process_list_lookup_and_gates() {
    use kasirmu_core::permissions;

    let bridge = TestBridge::new();
    let refund_token = bridge.token_granting(permissions::SALES_REFUND).await;
    let process_token = bridge.token_granting(permissions::SALES_PROCESS).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        seed_completed_sale(&guard);
        Store::new(&guard)
            .save_receipt_barcode("sale-1", "BC-SLICE10")
            .expect("seed barcode");
    }
    let ctx = bridge.ctx();
    let args = ProcessRefundScopedArgs {
        sale_id: "sale-1".into(),
        reason: "scoped".into(),
        note: None,
        lines: vec![RefundLineArg {
            qty: 2,
            ..slice10_line("USD", 700)
        }],
    };

    // SALES_PROCESS alone cannot refund; SALES_REFUND alone cannot list/lookup.
    assert!(matches!(
        process_refund_scoped(&ctx, &process_token, &args).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_refunds_scoped(&ctx, &refund_token, "sale-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        lookup_sale_by_receipt_barcode_scoped(&ctx, &refund_token, "BC-SLICE10").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        process_refund_scoped(&ctx, "bogus", &args).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_refunds_scoped(&ctx, "bogus", "sale-1").await,
        Err(BridgeError::InvalidSession)
    ));

    let done = process_refund_scoped(&ctx, &refund_token, &args)
        .await
        .expect("scoped refund");
    assert_eq!(done.total_minor, 700);

    let listed = list_refunds_scoped(&ctx, &process_token, "sale-1")
        .await
        .expect("list refunds");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].total.minor_units, 700);
    assert!(
        list_refunds_scoped(&ctx, &process_token, "ghost-sale")
            .await
            .expect("list ghost")
            .is_empty()
    );

    let found = lookup_sale_by_receipt_barcode_scoped(&ctx, &process_token, "BC-SLICE10")
        .await
        .expect("lookup")
        .expect("sale present");
    assert_eq!(found.id, "sale-1");
    assert!(
        lookup_sale_by_receipt_barcode_scoped(&ctx, &process_token, "BC-GHOST")
            .await
            .expect("lookup ghost")
            .is_none()
    );
}

// ── slice 34a: poisoned store lock on every refund door ─────────────

/// A poisoned store lock is an Internal refusal naming the lock on
/// all three scoped doors — never a panic, a denial, or an empty
/// list that reads as "no refunds".
#[tokio::test]
async fn s34a_poisoned_store_lock_is_internal_for_every_refund_door() {
    use kasirmu_core::permissions;

    let bridge = TestBridge::new();
    let refund_token = bridge.token_granting(permissions::SALES_REFUND).await;
    let process_token = bridge.token_granting(permissions::SALES_PROCESS).await;
    let ctx = bridge.ctx();
    // Control: the same setup answers before the poison.
    assert!(
        list_refunds_scoped(&ctx, &process_token, "sale-1")
            .await
            .unwrap()
            .is_empty()
    );

    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let args = ProcessRefundScopedArgs {
        sale_id: "sale-1".into(),
        reason: "s34a".into(),
        note: None,
        lines: vec![slice10_line("USD", 100)],
    };
    let doors: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "process_refund",
            process_refund_scoped(&ctx, &refund_token, &args)
                .await
                .map(|_| ()),
        ),
        (
            "list_refunds",
            list_refunds_scoped(&ctx, &process_token, "sale-1")
                .await
                .map(|_| ()),
        ),
        (
            "lookup_sale_by_receipt_barcode",
            lookup_sale_by_receipt_barcode_scoped(&ctx, &process_token, "BC-S34A")
                .await
                .map(|_| ()),
        ),
    ];
    assert_eq!(doors.len(), 3, "every scoped refund door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

// ── live-roster gate: trashed-but-active holders ───────────────────

/// Trashing sets `deleted_at` but leaves `is_active = 1`; the
/// permission gate checks `is_active` only and `resolve_session`
/// revalidation skips a token's first resolve. A trashed cashier
/// holding `sales:refund` / `sales:process` could therefore refund
/// money (and list/look up sales) on first use. Every refund door
/// must refuse directly, persist nothing, and admit the same holder
/// once restored live; a deactivated holder refuses too.
#[tokio::test]
async fn refund_doors_refuse_trashed_but_active_and_deactivated_holders() {
    use kasirmu_core::permissions;

    let bridge = TestBridge::new();
    let refund_token = bridge.token_granting(permissions::SALES_REFUND).await;
    let process_token = bridge.token_granting(permissions::SALES_PROCESS).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        seed_completed_sale(&guard);
        Store::new(&guard)
            .save_receipt_barcode("sale-1", "BC-LIVE-GATE")
            .expect("seed barcode");
    }
    let ctx = bridge.ctx();
    let args = ProcessRefundScopedArgs {
        sale_id: "sale-1".into(),
        reason: "live gate probe".into(),
        note: None,
        lines: vec![RefundLineArg {
            qty: 2,
            ..slice10_line("USD", 700)
        }],
    };
    let refund_rows = |bridge: &TestBridge| -> i64 {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        guard
            .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
            .unwrap()
    };

    // Trash both holders BEFORE any token is resolved: first resolve
    // skips revalidation by design, so only a direct live read refuses.
    {
        let global = ctx.lock_global().await;
        let trashed = global
            .execute(
                "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' \
                 WHERE id LIKE 'user-pin-sales:%' AND is_active = 1",
                [],
            )
            .unwrap();
        assert_eq!(trashed, 2, "both holders trashed, still active");
    }
    for (door, result) in [
        (
            "process_refund",
            process_refund_scoped(&ctx, &refund_token, &args)
                .await
                .map(|_| ()),
        ),
        (
            "list_refunds",
            list_refunds_scoped(&ctx, &process_token, "sale-1")
                .await
                .map(|_| ()),
        ),
        (
            "lookup_sale_by_receipt_barcode",
            lookup_sale_by_receipt_barcode_scoped(&ctx, &process_token, "BC-LIVE-GATE")
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} must refuse a trashed-but-active holder: {result:?}"
        );
    }
    assert_eq!(refund_rows(&bridge), 0, "no refund may persist");

    // Deactivated (restored from trash, is_active = 0) also refuses.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL, is_active = 0 \
                 WHERE id LIKE 'user-pin-sales:%'",
                [],
            )
            .unwrap();
    }
    assert!(matches!(
        process_refund_scoped(&ctx, &refund_token, &args).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(refund_rows(&bridge), 0, "no refund may persist");

    // Live control: the same holders, restored, refund/list/look up.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET is_active = 1 WHERE id LIKE 'user-pin-sales:%'",
                [],
            )
            .unwrap();
    }
    let done = process_refund_scoped(&ctx, &refund_token, &args)
        .await
        .expect("live holder refunds");
    assert_eq!(done.total_minor, 700);
    assert_eq!(refund_rows(&bridge), 1);
    assert_eq!(
        list_refunds_scoped(&ctx, &process_token, "sale-1")
            .await
            .expect("live holder lists")
            .len(),
        1
    );
    assert_eq!(
        lookup_sale_by_receipt_barcode_scoped(&ctx, &process_token, "BC-LIVE-GATE")
            .await
            .expect("live holder looks up")
            .expect("sale present")
            .id,
        "sale-1"
    );
}

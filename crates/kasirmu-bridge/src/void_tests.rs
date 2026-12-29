//! Unit tests for the void-sale command body (Wave-D test relocation:
//! moved out of `apps/desktop-client/src/commands/void_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `void.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the args DTOs directly. The desktop file
//! exercised session validation through `AppState`; here the same
//! rejection goes through the bridge context's shared session map. The
//! frontend camelCase parity assertions (Bug #13) are verbatim.

use super::*;
use crate::testing::TestBridge;

#[test]
fn void_sale_args_deserialize() {
    // Uses camelCase — the exact format the frontend sends
    // (ui/src/api/sales.ts VoidSaleArgs: { saleId, userId, reason }).
    let json = r##"{"saleId":"s1","userId":"u1","reason":"Wrong item"}"##;
    let args: VoidSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s1");
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.reason, "Wrong item");
}

#[test]
fn void_sale_args_debug() {
    let args = VoidSaleArgs {
        sale_id: "s2".into(),
        user_id: "u2".into(),
        reason: "Test".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("s2"));
    assert!(d.contains("Test"));
}

#[test]
fn void_sale_scoped_args_deserialize() {
    // camelCase — the exact format the frontend sends for the
    // scoped variant ({ saleId, reason }).
    let json = r##"{"saleId":"s1","reason":"Wrong item"}"##;
    let args: VoidSaleScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s1");
    assert_eq!(args.reason, "Wrong item");
}

#[test]
fn void_sale_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn void_sale_args_deserialize_empty_reason() {
    // camelCase — the exact format the frontend sends.
    let json = r##"{"saleId":"s3","userId":"u3","reason":""}"##;
    let args: VoidSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s3");
    assert_eq!(args.reason, "");
}

// ── Frontend camelCase parity (Bug #13) ──────────────────────────────
//
// The frontend (ui/src/api/sales.ts VoidSaleArgs) sends camelCase keys:
//   { saleId, userId, reason }
// The frontend VoidSaleScopedArgs + the scoped invoke send:
//   { saleId, reason }
// wrapped in { args: { ... } }. Tauri auto-converts bare command
// params (sessionToken) but does NOT rename struct fields — serde
// uses the exact field names. Without #[serde(rename_all =
// "camelCase")], serde looks for "sale_id"/"user_id" and fails on
// the real frontend payload. The tests above only pass because
// they use snake_case — a false-positive coverage gap.

#[test]
fn void_sale_args_deserialize_frontend_camelcase() {
    // Exact payload shape the frontend sends (ui/src/api/sales.ts:332).
    let json = r##"{"saleId":"s1","userId":"u1","reason":"Wrong item"}"##;
    let args: VoidSaleArgs = serde_json::from_str(json)
        .expect("VoidSaleArgs must accept the frontend's camelCase payload");
    assert_eq!(args.sale_id, "s1");
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.reason, "Wrong item");
}

#[test]
fn void_sale_scoped_args_deserialize_frontend_camelcase() {
    // Exact payload shape the frontend sends for the scoped variant
    // (ui/src/api/sales.ts:415-416 -> { args: { saleId, reason } }).
    let json = r##"{"saleId":"s1","reason":"Wrong item"}"##;
    let args: VoidSaleScopedArgs = serde_json::from_str(json)
        .expect("VoidSaleScopedArgs must accept the frontend's camelCase payload");
    assert_eq!(args.sale_id, "s1");
    assert_eq!(args.reason, "Wrong item");
}

// ── low15: void_sale_scoped authz + refusal paths ───────────────────

fn low15_seed_sale(tb: &TestBridge, sale_id: &str, status: &str) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at)
         VALUES (?1, 25000, 'IDR', 1, ?2, 'cashier-1', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![sale_id, status],
    )
    .unwrap();
}

fn low15_sale_status(tb: &TestBridge, sale_id: &str) -> String {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.query_row(
        "SELECT status FROM sales WHERE id = ?1",
        rusqlite::params![sale_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn low15_void_scoped_voids_active_sale_and_refuses_second_void() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_VOID)
        .await;
    low15_seed_sale(&tb, "low15-sale-active", "active");

    let args = VoidSaleScopedArgs {
        sale_id: "low15-sale-active".into(),
        reason: "customer changed mind".into(),
    };
    let sale = void_sale_scoped(&tb.ctx(), &token, &args).await.unwrap();
    assert_eq!(sale.id, "low15-sale-active");
    assert_eq!(sale.status, kasirmu_core::SaleStatus::Voided);
    assert_eq!(low15_sale_status(&tb, "low15-sale-active"), "voided");

    // Exactly one audit row, attributed to the session user (the args
    // carry no user_id — the session is the authority).
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let (count, actor): (i64, String) = db
            .query_row(
                "SELECT COUNT(*), COALESCE(MAX(user_id), '') FROM audit_log
                 WHERE action = 'sale.void' AND target_id = 'low15-sale-active'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(count, 1);
        assert_eq!(actor, "user-pin-sales:void");
    }

    // A double-clicked Void must be refused, not re-applied.
    let err = void_sale_scoped(&tb.ctx(), &token, &args)
        .await
        .expect_err("second void must be refused");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
    assert_eq!(low15_sale_status(&tb, "low15-sale-active"), "voided");
}

#[tokio::test]
async fn low15_void_scoped_refusals() {
    let tb = TestBridge::new();
    let void_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VOID)
        .await;
    let view_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    low15_seed_sale(&tb, "low15-sale-guarded", "active");
    low15_seed_sale(&tb, "low15-sale-completed", "completed");
    low15_seed_sale(&tb, "low15-sale-pending", "pending");
    let ctx = tb.ctx();
    let args = |sale_id: &str| VoidSaleScopedArgs {
        sale_id: sale_id.into(),
        reason: "low15 refusal probe".into(),
    };

    // Unknown session: refused before any store work.
    assert!(matches!(
        void_sale_scoped(&ctx, "low15-no-such-session", &args("low15-sale-guarded")).await,
        Err(BridgeError::InvalidSession)
    ));

    // A session without sales:void is denied and the sale is untouched.
    let err = void_sale_scoped(&ctx, &view_token, &args("low15-sale-guarded"))
        .await
        .expect_err("sales:view must not void");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    assert_eq!(low15_sale_status(&tb, "low15-sale-guarded"), "active");

    // Authorized, but the sale does not exist.
    let err = void_sale_scoped(&ctx, &void_token, &args("low15-sale-missing"))
        .await
        .expect_err("missing sale must be refused");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");

    // Only active sales void: completed (paid) and pending both refuse
    // and keep their status.
    for (sale_id, status) in [
        ("low15-sale-completed", "completed"),
        ("low15-sale-pending", "pending"),
    ] {
        let err = void_sale_scoped(&ctx, &void_token, &args(sale_id))
            .await
            .expect_err("non-active sale must be refused");
        assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
        assert_eq!(low15_sale_status(&tb, sale_id), status);
    }
}

// ── slice 35e: poisoned store lock ───────────────────────────────────

/// A poisoned store-db lock is an Internal fault naming the arm, not
/// a panic and not a silent success: the void must not be applied
/// (or reported applied) when the store connection cannot be taken.
#[tokio::test]
async fn s35e_void_scoped_poisoned_store_lock_is_internal() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_VOID)
        .await;
    low15_seed_sale(&tb, "s35e-sale-control", "active");
    low15_seed_sale(&tb, "s35e-sale-poisoned", "active");
    let ctx = tb.ctx();
    let args = |sale_id: &str| VoidSaleScopedArgs {
        sale_id: sale_id.into(),
        reason: "s35e poison probe".into(),
    };

    // Control: the same door voids before the poison.
    let sale = void_sale_scoped(&ctx, &token, &args("s35e-sale-control"))
        .await
        .unwrap();
    assert_eq!(sale.status, kasirmu_core::SaleStatus::Voided);

    let store_conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    let err = void_sale_scoped(&ctx, &token, &args("s35e-sale-poisoned"))
        .await
        .expect_err("a poisoned store lock must refuse the void");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("store db lock")),
        "poisoned lock must refuse Internal naming the arm: {err:?}"
    );
}

// ── live-roster gate: trashed-but-active holder ────────────────────

/// Trashing sets `deleted_at` but leaves `is_active = 1`; the
/// permission gate checks `is_active` only and `resolve_session`
/// revalidation skips a token's first resolve. A trashed cashier
/// holding `sales:void` could therefore void a sale (restoring stock)
/// on first use. The door must refuse directly, leave the sale and
/// audit log untouched, and admit the same holder once restored
/// live; a deactivated holder refuses too.
#[tokio::test]
async fn void_door_refuses_trashed_but_active_and_deactivated_holder() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_VOID)
        .await;
    low15_seed_sale(&tb, "live-gate-sale", "active");
    let ctx = tb.ctx();
    let args = VoidSaleScopedArgs {
        sale_id: "live-gate-sale".into(),
        reason: "live gate probe".into(),
    };
    let audit_rows = |tb: &TestBridge| -> i64 {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.void' \
             AND target_id = 'live-gate-sale'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };

    // Trash the holder BEFORE the token is resolved: first resolve
    // skips revalidation by design, so only a direct live read refuses.
    {
        let global = ctx.lock_global().await;
        let trashed = global
            .execute(
                "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' \
                 WHERE id = 'user-pin-sales:void' AND is_active = 1",
                [],
            )
            .unwrap();
        assert_eq!(trashed, 1, "holder trashed, still active");
    }
    let err = void_sale_scoped(&ctx, &token, &args)
        .await
        .expect_err("trashed-but-active holder must not void");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    assert_eq!(low15_sale_status(&tb, "live-gate-sale"), "active");
    assert_eq!(audit_rows(&tb), 0, "no void audit row may persist");

    // Deactivated (restored from trash, is_active = 0) also refuses.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL, is_active = 0 \
                 WHERE id = 'user-pin-sales:void'",
                [],
            )
            .unwrap();
    }
    assert!(matches!(
        void_sale_scoped(&ctx, &token, &args).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert_eq!(low15_sale_status(&tb, "live-gate-sale"), "active");
    assert_eq!(audit_rows(&tb), 0);

    // Live control: the same holder, restored, voids.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET is_active = 1 WHERE id = 'user-pin-sales:void'",
                [],
            )
            .unwrap();
    }
    let sale = void_sale_scoped(&ctx, &token, &args)
        .await
        .expect("live holder voids");
    assert_eq!(sale.status, kasirmu_core::SaleStatus::Voided);
    assert_eq!(low15_sale_status(&tb, "live-gate-sale"), "voided");
    assert_eq!(audit_rows(&tb), 1);
}

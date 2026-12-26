//! Unit tests for the shift command bodies (Wave-D test relocation:
//! moved out of `apps/desktop-client/src/commands/shifts_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `shifts.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs and args directly. The desktop file
//! exercised session validation through `AppState`; here the same
//! rejection goes through the bridge context's shared session map. DTO
//! and serde assertions are verbatim.

use super::*;
use crate::testing::TestBridge;

#[test]
fn shifts_scoped_rejects_invalid_token() {
    let bridge = TestBridge::new();
    let result = bridge.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// -- DTO struct tests --

#[test]
fn shift_dto_debug() {
    let dto = ShiftDto {
        id: "s1".into(),
        user_id: "u1".into(),
        terminal_id: None,
        opened_at: "2025-01-01".into(),
        closed_at: None,
        opening_balance_minor: 500,
        closing_balance_minor: None,
        expected_cash_minor: None,
        cash_difference_minor: None,
        total_sales_minor: 0,
        total_cash_minor: 0,
        total_card_minor: 0,
        total_other_minor: 0,
        total_voids_minor: 0,
        total_refunds_minor: 0,
        total_payouts_minor: 0,
        notes: String::default(),
        status: "open".into(),
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("s1"));
}

#[test]
fn shift_dto_serialize() {
    let dto = ShiftDto {
        id: "s2".into(),
        user_id: "u2".into(),
        terminal_id: Some("t1".into()),
        opened_at: "2025-02-01".into(),
        closed_at: Some("2025-02-01".into()),
        opening_balance_minor: 1000,
        closing_balance_minor: Some(2000),
        expected_cash_minor: Some(1500),
        cash_difference_minor: Some(500),
        total_sales_minor: 5000,
        total_cash_minor: 3000,
        total_card_minor: 2000,
        total_other_minor: 0,
        total_voids_minor: 0,
        total_refunds_minor: 0,
        total_payouts_minor: 0,
        notes: "Good shift".into(),
        status: "closed".into(),
        created_at: "2025-02-01".into(),
        updated_at: "2025-02-01".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["status"], "closed");
    assert_eq!(json["totalSalesMinor"], 5000);
}

#[test]
fn open_shift_args_deserialize() {
    let json = r##"{"userId":"u1","openingBalanceMinor":500}"##;
    let args: OpenShiftArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.opening_balance_minor, 500);
    assert_eq!(args.terminal_id, None);
}

#[test]
fn open_shift_args_debug() {
    let args = OpenShiftArgs {
        user_id: "u".into(),
        terminal_id: None,
        opening_balance_minor: 100,
    };
    let d = format!("{args:?}");
    assert!(d.contains('u'));
}

#[test]
fn close_shift_args_deserialize() {
    let json = r##"{"userId":"u1","id":"s1","closingBalanceMinor":2000}"##;
    let args: CloseShiftArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "s1");
    assert_eq!(args.closing_balance_minor, 2000);
    assert_eq!(args.notes, None);
}

#[test]
fn close_shift_args_debug() {
    let args = CloseShiftArgs {
        user_id: "u".into(),
        id: "s".into(),
        closing_balance_minor: 0,
        notes: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains('s'));
}

#[test]
fn cash_payout_dto_serialize() {
    let dto = CashPayoutDto {
        id: "cp1".into(),
        shift_id: "s1".into(),
        amount_minor: 1000,
        reason: "Safe drop".into(),
        created_at: "2025-01-01".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["amountMinor"], 1000);
    assert_eq!(json["reason"], "Safe drop");
}

#[test]
fn cash_payout_dto_debug() {
    let dto = CashPayoutDto {
        id: "cp2".into(),
        shift_id: "s2".into(),
        amount_minor: 500,
        reason: "Test".into(),
        created_at: "2025-01-01".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("cp2"));
}

#[test]
fn create_cash_payout_args_deserialize() {
    let json = r##"{"shiftId":"s1","amountMinor":1000,"reason":"Safe drop"}"##;
    let args: CreateCashPayoutArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.shift_id, "s1");
    assert_eq!(args.amount_minor, 1000);
}

#[test]
fn create_cash_payout_args_debug() {
    let args = CreateCashPayoutArgs {
        shift_id: "s".into(),
        amount_minor: 100,
        reason: "R".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains('R'));
}

#[tokio::test]
async fn open_shift_scoped_succeeds_end_to_end() {
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SHIFTS_OPEN).await;

    let args = OpenShiftScopedArgs {
        terminal_id: Some("term-1".into()),
        opening_balance_minor: 10000,
    };
    let shift = open_shift_scoped(&bridge.ctx(), &token, &args)
        .await
        .unwrap();
    assert_eq!(shift.opening_balance_minor, 10000);
    assert_eq!(shift.status, "open");
    assert_eq!(shift.terminal_id.as_deref(), Some("terminal-pin"));

    // And verify get_active_shift_scoped retrieves it
    let active = get_active_shift_scoped(&bridge.ctx(), &token)
        .await
        .unwrap();
    assert!(active.is_some());
    assert_eq!(active.unwrap().id, shift.id);
}

// ── State-transition refusals (coverage slice 3) ─────────────────────

#[tokio::test]
async fn open_shift_twice_for_same_user_refused_and_close_twice_refused() {
    let bridge = TestBridge::new();
    let open_token = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let args = OpenShiftScopedArgs {
        terminal_id: None,
        opening_balance_minor: 5000,
    };
    let shift = open_shift_scoped(&bridge.ctx(), &open_token, &args)
        .await
        .unwrap();
    // Already-open is a refused transition, not a second shift.
    let again = open_shift_scoped(&bridge.ctx(), &open_token, &args).await;
    assert!(again.is_err(), "duplicate open must refuse: {again:?}");
    let close_token = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let close_args = CloseShiftScopedArgs {
        id: shift.id.clone(),
        closing_balance_minor: 5000,
        notes: None,
    };
    let closed = close_shift_scoped(&bridge.ctx(), &close_token, &close_args)
        .await
        .unwrap();
    assert_eq!(closed.status, "closed");
    let reclose = close_shift_scoped(&bridge.ctx(), &close_token, &close_args).await;
    assert!(
        reclose.is_err(),
        "closing a closed shift must refuse: {reclose:?}"
    );
    // Expected-cash on a closed shift refuses: stored figure is final.
    let exp = get_shift_expected_cash_scoped(
        &bridge.ctx(),
        &close_token,
        &GetShiftExpectedCashArgs { id: shift.id },
    )
    .await;
    assert!(
        exp.is_err(),
        "expected cash after close must refuse: {exp:?}"
    );
}

#[tokio::test]
async fn shift_commands_refuse_empty_ids_and_unknown_shift() {
    let bridge = TestBridge::new();
    let close_token = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let err = close_shift_scoped(
        &bridge.ctx(),
        &close_token,
        &CloseShiftScopedArgs {
            id: "  ".into(),
            closing_balance_minor: 0,
            notes: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let err = close_shift_scoped(
        &bridge.ctx(),
        &close_token,
        &CloseShiftScopedArgs {
            id: "no-such".into(),
            closing_balance_minor: 0,
            notes: None,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    let view_token = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    assert!(matches!(
        get_shift_scoped(&bridge.ctx(), "", &view_token)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(
        get_shift_scoped(&bridge.ctx(), "no-such", &view_token)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        get_shift_report_scoped(&bridge.ctx(), "", &view_token)
            .await
            .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(
        get_shift_report_scoped(&bridge.ctx(), "no-such", &view_token)
            .await
            .is_err()
    );
    assert!(
        list_shifts_scoped(&bridge.ctx(), &view_token)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn shift_commands_refuse_without_permission() {
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(matches!(
        open_shift_scoped(
            &bridge.ctx(),
            &token,
            &OpenShiftScopedArgs {
                terminal_id: None,
                opening_balance_minor: 0
            }
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        list_shifts_scoped(&bridge.ctx(), &token).await.unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        get_shift_scoped(&bridge.ctx(), "s1", &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        create_cash_payout_scoped(
            &bridge.ctx(),
            &CreateCashPayoutArgs {
                shift_id: "s1".into(),
                amount_minor: 1,
                reason: "x".into()
            },
            &token
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
}

#[tokio::test]
async fn cash_payout_refuses_nonpositive_and_unknown_shift_then_lands_in_report() {
    let bridge = TestBridge::new();
    let cash_token = bridge.token_granting(permissions::PAYMENTS_CASH).await;
    for amount in [0, -100] {
        let err = create_cash_payout_scoped(
            &bridge.ctx(),
            &CreateCashPayoutArgs {
                shift_id: "s1".into(),
                amount_minor: amount,
                reason: "drop".into(),
            },
            &cash_token,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    }
    assert!(matches!(
        create_cash_payout_scoped(
            &bridge.ctx(),
            &CreateCashPayoutArgs {
                shift_id: "".into(),
                amount_minor: 1,
                reason: "x".into()
            },
            &cash_token
        )
        .await
        .unwrap_err(),
        BridgeError::Invalid(_)
    ));
    assert!(
        create_cash_payout_scoped(
            &bridge.ctx(),
            &CreateCashPayoutArgs {
                shift_id: "no-such".into(),
                amount_minor: 1,
                reason: "x".into()
            },
            &cash_token
        )
        .await
        .is_err()
    );
    let open_token = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let shift = open_shift_scoped(
        &bridge.ctx(),
        &open_token,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: 10000,
        },
    )
    .await
    .unwrap();
    let payout = create_cash_payout_scoped(
        &bridge.ctx(),
        &CreateCashPayoutArgs {
            shift_id: shift.id.clone(),
            amount_minor: 2500,
            reason: "safe drop".into(),
        },
        &cash_token,
    )
    .await
    .unwrap();
    assert_eq!(payout.amount_minor, 2500);
    let close_token = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let exp = get_shift_expected_cash_scoped(
        &bridge.ctx(),
        &close_token,
        &GetShiftExpectedCashArgs {
            id: shift.id.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(exp.expected_cash_minor, 7500);
    let view_token = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    let report = get_shift_report_scoped(&bridge.ctx(), &shift.id, &view_token)
        .await
        .unwrap();
    assert_eq!(report.cash_payouts.len(), 1);
    // COGS/margin are core-computed and must reach the wire DTO
    // (the bridge used to drop them; no sales here, so all zero).
    assert_eq!(report.cogs_minor, 0);
    assert_eq!(report.gross_profit_minor, 0);
    assert_eq!(report.gross_margin_percent, 0.0);
}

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
    // Padded/garbled ids are malformed identities, not unknown shifts.
    for bad in [" shift-1", "shift 1", "shift\u{1}1"] {
        assert!(matches!(
            get_shift_scoped(&bridge.ctx(), bad, &view_token)
                .await
                .unwrap_err(),
            BridgeError::Invalid(_)
        ));
    }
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

// ── Slice 25d: fault doors, report DTO truth, gate asymmetry ─────────

fn s25d_poison_store(bridge: &TestBridge, store_id: &str) {
    let store_conn = bridge.db_manager().open_store(store_id).unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
}

#[tokio::test]
async fn s25d_poisoned_store_lock_is_internal_for_every_shift_door() {
    // A poisoned store connection is a fault (Internal naming the lock),
    // never a permission/session refusal and never an empty list / None
    // active shift a till would read as "no shift open" and open a
    // second drawer against. Every scoped shift door, including the
    // deliberately ungated active-shift read.
    let bridge = TestBridge::new();
    let open = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let close = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let view = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    let cash = bridge.token_granting(permissions::PAYMENTS_CASH).await;
    // Control: the same setup answers before the poison.
    assert!(
        get_active_shift_scoped(&bridge.ctx(), &open)
            .await
            .unwrap()
            .is_none()
    );
    s25d_poison_store(&bridge, "store-pin");

    let doors: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "open",
            open_shift_scoped(
                &bridge.ctx(),
                &open,
                &OpenShiftScopedArgs {
                    terminal_id: None,
                    opening_balance_minor: 100,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "close",
            close_shift_scoped(
                &bridge.ctx(),
                &close,
                &CloseShiftScopedArgs {
                    id: "s1".into(),
                    closing_balance_minor: 100,
                    notes: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "get_active",
            get_active_shift_scoped(&bridge.ctx(), &open)
                .await
                .map(|_| ()),
        ),
        (
            "list",
            list_shifts_scoped(&bridge.ctx(), &view).await.map(|_| ()),
        ),
        (
            "get",
            get_shift_scoped(&bridge.ctx(), "s1", &view)
                .await
                .map(|_| ()),
        ),
        (
            "payout",
            create_cash_payout_scoped(
                &bridge.ctx(),
                &CreateCashPayoutArgs {
                    shift_id: "s1".into(),
                    amount_minor: 1,
                    reason: "drop".into(),
                },
                &cash,
            )
            .await
            .map(|_| ()),
        ),
        (
            "report",
            get_shift_report_scoped(&bridge.ctx(), "s1", &view)
                .await
                .map(|_| ()),
        ),
        (
            "expected_cash",
            get_shift_expected_cash_scoped(
                &bridge.ctx(),
                &close,
                &GetShiftExpectedCashArgs { id: "s1".into() },
            )
            .await
            .map(|_| ()),
        ),
    ];
    assert_eq!(doors.len(), 8, "every scoped shift door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25d_broken_shift_tables_fault_not_empty_for_every_shift_door() {
    // With the shift tables gone every door faults as Core. An
    // Ok(empty)/Ok(None) here would present a broken store DB as a
    // quiet till with no shift open.
    let bridge = TestBridge::new();
    let open = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let close = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let view = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    let cash = bridge.token_granting(permissions::PAYMENTS_CASH).await;
    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "DROP TABLE IF EXISTS cash_payouts;
             DROP TABLE IF EXISTS shifts;",
        )
        .unwrap();
    }
    let doors: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "open",
            open_shift_scoped(
                &bridge.ctx(),
                &open,
                &OpenShiftScopedArgs {
                    terminal_id: None,
                    opening_balance_minor: 100,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "close",
            close_shift_scoped(
                &bridge.ctx(),
                &close,
                &CloseShiftScopedArgs {
                    id: "s1".into(),
                    closing_balance_minor: 100,
                    notes: None,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "get_active",
            get_active_shift_scoped(&bridge.ctx(), &open)
                .await
                .map(|_| ()),
        ),
        (
            "list",
            list_shifts_scoped(&bridge.ctx(), &view).await.map(|_| ()),
        ),
        (
            "get",
            get_shift_scoped(&bridge.ctx(), "s1", &view)
                .await
                .map(|_| ()),
        ),
        (
            "payout",
            create_cash_payout_scoped(
                &bridge.ctx(),
                &CreateCashPayoutArgs {
                    shift_id: "s1".into(),
                    amount_minor: 1,
                    reason: "drop".into(),
                },
                &cash,
            )
            .await
            .map(|_| ()),
        ),
        (
            "report",
            get_shift_report_scoped(&bridge.ctx(), "s1", &view)
                .await
                .map(|_| ()),
        ),
        (
            "expected_cash",
            get_shift_expected_cash_scoped(
                &bridge.ctx(),
                &close,
                &GetShiftExpectedCashArgs { id: "s1".into() },
            )
            .await
            .map(|_| ()),
        ),
    ];
    assert_eq!(doors.len(), 8, "every scoped shift door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken shift tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s25d_shift_gates_deny_the_rest_and_active_read_stays_ungated() {
    // The permission matrix the earlier sweep left partial: close,
    // report and expected-cash each deny a token holding an unrelated
    // permission (a gate swapped for a weaker one must fail), an
    // unknown token is InvalidSession at every door, and the
    // active-shift read stays deliberately ungated — the session
    // identity scopes the row, so an unrelated permission still reads
    // its own (absent) shift rather than a denial.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(matches!(
        close_shift_scoped(
            &bridge.ctx(),
            &token,
            &CloseShiftScopedArgs {
                id: "s1".into(),
                closing_balance_minor: 0,
                notes: None,
            },
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        get_shift_report_scoped(&bridge.ctx(), "s1", &token)
            .await
            .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(matches!(
        get_shift_expected_cash_scoped(
            &bridge.ctx(),
            &token,
            &GetShiftExpectedCashArgs { id: "s1".into() },
        )
        .await
        .unwrap_err(),
        BridgeError::PermissionDenied(_)
    ));
    assert!(
        get_active_shift_scoped(&bridge.ctx(), &token)
            .await
            .unwrap()
            .is_none(),
        "the ungated active read answers for its own session"
    );

    let bad = "no-such-token";
    assert!(matches!(
        open_shift_scoped(
            &bridge.ctx(),
            bad,
            &OpenShiftScopedArgs {
                terminal_id: None,
                opening_balance_minor: 0,
            },
        )
        .await
        .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        close_shift_scoped(
            &bridge.ctx(),
            bad,
            &CloseShiftScopedArgs {
                id: "s1".into(),
                closing_balance_minor: 0,
                notes: None,
            },
        )
        .await
        .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        get_active_shift_scoped(&bridge.ctx(), bad)
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        list_shifts_scoped(&bridge.ctx(), bad).await.unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        get_shift_scoped(&bridge.ctx(), "s1", bad)
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        create_cash_payout_scoped(
            &bridge.ctx(),
            &CreateCashPayoutArgs {
                shift_id: "s1".into(),
                amount_minor: 1,
                reason: "x".into(),
            },
            bad,
        )
        .await
        .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        get_shift_report_scoped(&bridge.ctx(), "s1", bad)
            .await
            .unwrap_err(),
        BridgeError::InvalidSession
    ));
    assert!(matches!(
        get_shift_expected_cash_scoped(
            &bridge.ctx(),
            bad,
            &GetShiftExpectedCashArgs { id: "s1".into() },
        )
        .await
        .unwrap_err(),
        BridgeError::InvalidSession
    ));
    // Empty-id validation precedes the session check at the doors that
    // validate first, so a blank id is Invalid even with a bad token.
    assert!(matches!(
        get_shift_expected_cash_scoped(
            &bridge.ctx(),
            bad,
            &GetShiftExpectedCashArgs { id: "  ".into() },
        )
        .await
        .unwrap_err(),
        BridgeError::Invalid(_)
    ));
}

#[tokio::test]
async fn s25d_negative_balances_refuse_and_leave_the_shift_untouched() {
    // A negative float or counted drawer is a keypad slip, not money:
    // both doors refuse, no shift is minted by the refused open, and
    // the refused close leaves the shift open for a corrected count.
    let bridge = TestBridge::new();
    let open = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let err = open_shift_scoped(
        &bridge.ctx(),
        &open,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: -100,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    assert!(
        get_active_shift_scoped(&bridge.ctx(), &open)
            .await
            .unwrap()
            .is_none(),
        "a refused open must not mint a shift"
    );
    let shift = open_shift_scoped(
        &bridge.ctx(),
        &open,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: 5000,
        },
    )
    .await
    .unwrap();
    let close = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let err = close_shift_scoped(
        &bridge.ctx(),
        &close,
        &CloseShiftScopedArgs {
            id: shift.id.clone(),
            closing_balance_minor: -1,
            notes: Some("slip".into()),
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    let active = get_active_shift_scoped(&bridge.ctx(), &open)
        .await
        .unwrap()
        .expect("the refused close leaves the shift open");
    assert_eq!(active.id, shift.id);
    assert_eq!(active.status, "open");
    // The corrected close records the count, the notes and a zero
    // difference against the untouched float.
    let closed = close_shift_scoped(
        &bridge.ctx(),
        &close,
        &CloseShiftScopedArgs {
            id: shift.id,
            closing_balance_minor: 5000,
            notes: Some("counted twice".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(closed.closing_balance_minor, Some(5000));
    assert_eq!(closed.expected_cash_minor, Some(5000));
    assert_eq!(closed.cash_difference_minor, Some(0));
    assert_eq!(closed.notes, "counted twice");
}

#[test]
fn s25d_shift_report_dto_carries_every_breakdown_field() {
    // Distinct values in every field: a swapped or dropped field in
    // any From impl (payment/hourly breakdowns were only ever mapped
    // from empty vecs) fails here, and the wire names stay camelCase.
    let report = ShiftReport {
        shift: Shift {
            id: "shift-1".into(),
            user_id: "user-1".into(),
            terminal_id: Some("term-1".into()),
            opened_at: "2026-01-01T08:00:00Z".into(),
            closed_at: Some("2026-01-01T16:00:00Z".into()),
            opening_balance_minor: 101,
            closing_balance_minor: Some(202),
            expected_cash_minor: Some(303),
            cash_difference_minor: Some(-101),
            total_sales_minor: 404,
            total_cash_minor: 505,
            total_card_minor: 606,
            total_other_minor: 707,
            total_voids_minor: 808,
            total_refunds_minor: 909,
            total_payouts_minor: 111,
            notes: "note".into(),
            status: "closed".into(),
            created_at: "2026-01-01T08:00:00Z".into(),
            updated_at: "2026-01-01T16:00:00Z".into(),
        },
        payment_breakdown: vec![
            ShiftPaymentBreakdown {
                method: "cash".into(),
                count: 3,
                total_minor: 1500,
            },
            ShiftPaymentBreakdown {
                method: "card".into(),
                count: 2,
                total_minor: 2600,
            },
        ],
        hourly_breakdown: vec![
            ShiftSalesByHour {
                hour: 9,
                total_minor: 700,
                sale_count: 1,
            },
            ShiftSalesByHour {
                hour: 14,
                total_minor: 3400,
                sale_count: 4,
            },
        ],
        cash_payouts: vec![CashPayout {
            id: "pay-1".into(),
            shift_id: "shift-1".into(),
            amount_minor: 111,
            reason: "safe drop".into(),
            created_at: "2026-01-01T12:00:00Z".into(),
        }],
        sale_count: 5,
        void_count: 1,
        refund_count: 2,
        cogs_minor: 1234,
        gross_profit_minor: 2866,
        gross_margin_percent: 69.9,
    };
    let dto = ShiftReportDto::from(report);
    assert_eq!(dto.shift.opening_balance_minor, 101);
    assert_eq!(dto.shift.closing_balance_minor, Some(202));
    assert_eq!(dto.shift.expected_cash_minor, Some(303));
    assert_eq!(dto.shift.cash_difference_minor, Some(-101));
    assert_eq!(dto.shift.total_sales_minor, 404);
    assert_eq!(dto.shift.total_cash_minor, 505);
    assert_eq!(dto.shift.total_card_minor, 606);
    assert_eq!(dto.shift.total_other_minor, 707);
    assert_eq!(dto.shift.total_voids_minor, 808);
    assert_eq!(dto.shift.total_refunds_minor, 909);
    assert_eq!(dto.shift.total_payouts_minor, 111);
    assert_eq!(dto.payment_breakdown.len(), 2);
    assert_eq!(dto.payment_breakdown[0].method, "cash");
    assert_eq!(dto.payment_breakdown[0].count, 3);
    assert_eq!(dto.payment_breakdown[0].total_minor, 1500);
    assert_eq!(dto.payment_breakdown[1].method, "card");
    assert_eq!(dto.payment_breakdown[1].count, 2);
    assert_eq!(dto.payment_breakdown[1].total_minor, 2600);
    assert_eq!(dto.hourly_breakdown.len(), 2);
    assert_eq!(dto.hourly_breakdown[0].hour, 9);
    assert_eq!(dto.hourly_breakdown[0].total_minor, 700);
    assert_eq!(dto.hourly_breakdown[0].sale_count, 1);
    assert_eq!(dto.hourly_breakdown[1].hour, 14);
    assert_eq!(dto.hourly_breakdown[1].total_minor, 3400);
    assert_eq!(dto.hourly_breakdown[1].sale_count, 4);
    assert_eq!(dto.cash_payouts[0].amount_minor, 111);
    assert_eq!(dto.cash_payouts[0].reason, "safe drop");
    assert_eq!(dto.sale_count, 5);
    assert_eq!(dto.void_count, 1);
    assert_eq!(dto.refund_count, 2);
    assert_eq!(dto.cogs_minor, 1234);
    assert_eq!(dto.gross_profit_minor, 2866);
    assert_eq!(dto.gross_margin_percent, 69.9);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["paymentBreakdown"][1]["totalMinor"], 2600);
    assert_eq!(json["hourlyBreakdown"][1]["saleCount"], 4);
    assert_eq!(json["grossMarginPercent"], 69.9);

    // The drawer-expectation DTO likewise: every term distinct, so a
    // transposed refund/payout term cannot hide.
    let exp = ShiftExpectedCashDto::from(kasirmu_core::db::ShiftExpectedCash {
        opening_balance_minor: 1000,
        total_cash_minor: 2000,
        receivable_cash_minor: 300,
        cash_refunds_minor: 40,
        total_payouts_minor: 500,
        expected_cash_minor: 2760,
    });
    assert_eq!(exp.opening_balance_minor, 1000);
    assert_eq!(exp.total_cash_minor, 2000);
    assert_eq!(exp.receivable_cash_minor, 300);
    assert_eq!(exp.cash_refunds_minor, 40);
    assert_eq!(exp.total_payouts_minor, 500);
    assert_eq!(exp.expected_cash_minor, 2760);
    let json = serde_json::to_value(&exp).unwrap();
    assert_eq!(json["receivableCashMinor"], 300);
    assert_eq!(json["cashRefundsMinor"], 40);
}

#[tokio::test]
async fn active_shift_read_never_leaks_another_users_open_shift() {
    // Gate-debt justification pin: `get_active_shift_scoped` names no
    // permission on either shell, which is only sound if the session
    // identity scopes the row. The existing pins read the active shift
    // for a session with no shift open anywhere in the store, so a body
    // that returned the store's first open shift would pass them while
    // handing one cashier another's float and sales totals. Here a real
    // open shift exists first, then other sessions ask.
    let bridge = TestBridge::new();
    let opener = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let opened = open_shift_scoped(
        &bridge.ctx(),
        &opener,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: 777_001,
        },
    )
    .await
    .unwrap();

    // A different user in the same store with no shift permission at
    // all: ungated must still mean own-only, never the opener's money.
    let bystander = bridge.token_granting(permissions::PRODUCTS_READ).await;
    assert!(
        get_active_shift_scoped(&bridge.ctx(), &bystander)
            .await
            .unwrap()
            .is_none(),
        "another user's open shift must not leak through the ungated active read"
    );

    // Even a shifts:view_any holder gets identity scoping here, not
    // permission scoping: cross-shift visibility belongs to list/get.
    let manager = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    assert!(
        get_active_shift_scoped(&bridge.ctx(), &manager)
            .await
            .unwrap()
            .is_none(),
        "the active read answers for the session user, not for a permission"
    );

    let own = get_active_shift_scoped(&bridge.ctx(), &opener)
        .await
        .unwrap()
        .expect("the opener still reads their own active shift");
    assert_eq!(own.id, opened.id);
    assert_eq!(own.user_id, opened.user_id);
    assert_eq!(own.opening_balance_minor, 777_001);
}

// ── live-roster gate: trashed-but-active holders ───────────────────

/// Trashing sets `deleted_at` but leaves `is_active = 1`; the
/// permission gate checks `is_active` only and `resolve_session`
/// revalidation skips a token's first resolve. A trashed holder could
/// therefore open/close shifts, record cash payouts, and read every
/// shift report on first use. Every gated shift door must refuse
/// directly, persist nothing, and admit the same holders once
/// restored live; deactivated holders refuse too.
#[tokio::test]
async fn shift_doors_refuse_trashed_but_active_and_deactivated_holders() {
    let bridge = TestBridge::new();
    let open_token = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let close_token = bridge.token_granting(permissions::SHIFTS_CLOSE).await;
    let view_token = bridge.token_granting(permissions::SHIFTS_VIEW_ANY).await;
    let cash_token = bridge.token_granting(permissions::PAYMENTS_CASH).await;
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO shifts (id, user_id, opening_balance_minor, status, \
                 opened_at, created_at, updated_at) VALUES ('live-gate-shift', \
                 'live-gate-opener', 10000, 'open', '2026-12-29T00:00:00.000Z', \
                 '2026-12-29T00:00:00.000Z', '2026-12-29T00:00:00.000Z')",
                [],
            )
            .unwrap();
    }
    let ctx = bridge.ctx();

    async fn every_door(
        ctx: &BridgeCtx<'_>,
        open: &str,
        close: &str,
        view: &str,
        cash: &str,
    ) -> Vec<(&'static str, Result<(), BridgeError>)> {
        vec![
            (
                "open_shift",
                open_shift_scoped(
                    ctx,
                    open,
                    &OpenShiftScopedArgs {
                        terminal_id: None,
                        opening_balance_minor: 5000,
                    },
                )
                .await
                .map(|_| ()),
            ),
            (
                "create_cash_payout",
                create_cash_payout_scoped(
                    ctx,
                    &CreateCashPayoutArgs {
                        shift_id: "live-gate-shift".into(),
                        amount_minor: 2500,
                        reason: "live gate probe".into(),
                    },
                    cash,
                )
                .await
                .map(|_| ()),
            ),
            (
                "get_shift_expected_cash",
                get_shift_expected_cash_scoped(
                    ctx,
                    close,
                    &GetShiftExpectedCashArgs {
                        id: "live-gate-shift".into(),
                    },
                )
                .await
                .map(|_| ()),
            ),
            (
                "list_shifts",
                list_shifts_scoped(ctx, view).await.map(|_| ()),
            ),
            (
                "get_shift",
                get_shift_scoped(ctx, "live-gate-shift", view)
                    .await
                    .map(|_| ()),
            ),
            (
                "get_shift_report",
                get_shift_report_scoped(ctx, "live-gate-shift", view)
                    .await
                    .map(|_| ()),
            ),
            (
                "close_shift",
                close_shift_scoped(
                    ctx,
                    close,
                    &CloseShiftScopedArgs {
                        id: "live-gate-shift".into(),
                        closing_balance_minor: 10000,
                        notes: None,
                    },
                )
                .await
                .map(|_| ()),
            ),
        ]
    }

    let counts = |bridge: &TestBridge| -> (i64, i64, String) {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let guard = conn.lock().unwrap();
        let shifts: i64 = guard
            .query_row("SELECT COUNT(*) FROM shifts", [], |r| r.get(0))
            .unwrap();
        let payouts: i64 = guard
            .query_row("SELECT COUNT(*) FROM cash_payouts", [], |r| r.get(0))
            .unwrap();
        let status: String = guard
            .query_row(
                "SELECT status FROM shifts WHERE id = 'live-gate-shift'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (shifts, payouts, status)
    };

    // Trash all four holders BEFORE any token is resolved: first
    // resolve skips revalidation by design, so only a direct live
    // read refuses.
    {
        let global = ctx.lock_global().await;
        let trashed = global
            .execute(
                "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z' \
                 WHERE (id LIKE 'user-pin-shifts:%' \
                 OR id = 'user-pin-payments:cash') AND is_active = 1",
                [],
            )
            .unwrap();
        assert_eq!(trashed, 4, "all holders trashed, still active");
    }
    for (door, result) in
        every_door(&ctx, &open_token, &close_token, &view_token, &cash_token).await
    {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} must refuse a trashed-but-active holder: {result:?}"
        );
    }
    assert_eq!(
        counts(&bridge),
        (1, 0, "open".to_string()),
        "no shift opened, no cash moved, seeded shift untouched"
    );

    // Deactivated (restored from trash, is_active = 0) also refuses.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL, is_active = 0 \
                 WHERE id LIKE 'user-pin-shifts:%' \
                 OR id = 'user-pin-payments:cash'",
                [],
            )
            .unwrap();
    }
    for (door, result) in
        every_door(&ctx, &open_token, &close_token, &view_token, &cash_token).await
    {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} must refuse a deactivated holder: {result:?}"
        );
    }
    assert_eq!(counts(&bridge), (1, 0, "open".to_string()));

    // Live control: the same holders, restored, work every door.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET is_active = 1 \
                 WHERE id LIKE 'user-pin-shifts:%' \
                 OR id = 'user-pin-payments:cash'",
                [],
            )
            .unwrap();
    }
    let opened = open_shift_scoped(
        &ctx,
        &open_token,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: 5000,
        },
    )
    .await
    .expect("live holder opens");
    assert_eq!(opened.status, "open");
    let payout = create_cash_payout_scoped(
        &ctx,
        &CreateCashPayoutArgs {
            shift_id: "live-gate-shift".into(),
            amount_minor: 2500,
            reason: "live gate probe".into(),
        },
        &cash_token,
    )
    .await
    .expect("live holder records cash payout");
    assert_eq!(payout.amount_minor, 2500);
    let expectation = get_shift_expected_cash_scoped(
        &ctx,
        &close_token,
        &GetShiftExpectedCashArgs {
            id: "live-gate-shift".into(),
        },
    )
    .await
    .expect("live holder reads drawer expectation");
    assert_eq!(expectation.expected_cash_minor, 7500);
    assert_eq!(
        list_shifts_scoped(&ctx, &view_token)
            .await
            .expect("live holder lists")
            .len(),
        2
    );
    assert_eq!(
        get_shift_scoped(&ctx, "live-gate-shift", &view_token)
            .await
            .expect("live holder gets")
            .expect("seeded shift present")
            .id,
        "live-gate-shift"
    );
    assert_eq!(
        get_shift_report_scoped(&ctx, "live-gate-shift", &view_token)
            .await
            .expect("live holder reports")
            .cash_payouts
            .len(),
        1
    );
    let closed = close_shift_scoped(
        &ctx,
        &close_token,
        &CloseShiftScopedArgs {
            id: "live-gate-shift".into(),
            closing_balance_minor: 7500,
            notes: None,
        },
    )
    .await
    .expect("live holder closes");
    assert_eq!(closed.status, "closed");
    assert_eq!(counts(&bridge), (2, 1, "closed".to_string()));
}

/// `get_active_shift_scoped` names no permission (the session identity
/// scopes the row), and `resolve_session` revalidation is windowed, so
/// without a direct live-roster read a holder trashed or deactivated
/// after opening a shift could still read its float and totals. The
/// door must refuse `InvalidSession` in both dead states and admit
/// the same holder once restored live.
#[tokio::test]
async fn get_active_shift_refuses_trashed_and_deactivated_holders() {
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SHIFTS_OPEN).await;
    let ctx = bridge.ctx();
    let opened = open_shift_scoped(
        &ctx,
        &token,
        &OpenShiftScopedArgs {
            terminal_id: None,
            opening_balance_minor: 424_242,
        },
    )
    .await
    .expect("live holder opens");
    assert_eq!(
        get_active_shift_scoped(&ctx, &token)
            .await
            .expect("live holder reads")
            .expect("shift is active")
            .id,
        opened.id
    );

    for (phase, update) in [
        (
            "trashed",
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z', is_active = 1 \
             WHERE id = ?1",
        ),
        (
            "deactivated",
            "UPDATE users SET deleted_at = NULL, is_active = 0 WHERE id = ?1",
        ),
    ] {
        {
            let global = ctx.lock_global().await;
            global.execute(update, [&opened.user_id]).unwrap();
        }
        assert!(
            matches!(
                get_active_shift_scoped(&ctx, &token).await,
                Err(BridgeError::InvalidSession)
            ),
            "{phase} holder must not read the active shift"
        );
    }

    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL, is_active = 1 WHERE id = ?1",
                [&opened.user_id],
            )
            .unwrap();
    }
    assert_eq!(
        get_active_shift_scoped(&ctx, &token)
            .await
            .expect("restored holder reads")
            .expect("shift is still active")
            .opening_balance_minor,
        424_242
    );
}

//! Unit tests for EDC payment-terminal multi-terminal routing and CRUD.

use super::*;
use crate::testing::TestBridge;
use kasirmu_hal::drivers::mock::MockEdcTerminal;
use kasirmu_hal::{HalErrorKind, TerminalStatus};
use std::sync::Arc;

#[tokio::test]
async fn unconfigured_terminal_fails_closed_with_not_found() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    let err = edc_terminal_status(&ctx, None).await.unwrap_err();
    assert!(matches!(
        err,
        BridgeError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            ..
        }
    ));

    let err_custom = edc_terminal_status(&ctx, Some("non-existent"))
        .await
        .unwrap_err();
    assert!(matches!(
        err_custom,
        BridgeError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            ..
        }
    ));
}

#[tokio::test]
async fn multi_terminal_explicit_routing_and_default_fallback() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    // Register terminal-a as default, and terminal-b explicitly
    let driver_a = Arc::new(MockEdcTerminal::new());
    driver_a.set_status(Some(TerminalStatus::Ready));

    let driver_b = Arc::new(MockEdcTerminal::new());
    driver_b.set_status(Some(TerminalStatus::Busy));

    ctx.registry
        .register_terminal("default", driver_a.clone())
        .await;
    ctx.registry.register_terminal("term-a", driver_a).await;
    ctx.registry.register_terminal("term-b", driver_b).await;

    // None or empty string resolves default (term-a) -> Ready
    let status_default = edc_terminal_status(&ctx, None).await.unwrap();
    assert_eq!(status_default.status, TerminalStatus::Ready);

    let status_empty = edc_terminal_status(&ctx, Some("")).await.unwrap();
    assert_eq!(status_empty.status, TerminalStatus::Ready);

    // Explicit term-b -> Busy
    let status_b = edc_terminal_status(&ctx, Some("term-b")).await.unwrap();
    assert_eq!(status_b.status, TerminalStatus::Busy);

    // Non-existent terminal -> NotFound
    let err_c = edc_terminal_status(&ctx, Some("term-c")).await.unwrap_err();
    assert!(matches!(
        err_c,
        BridgeError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            ..
        }
    ));
}

#[tokio::test]
async fn sale_permission_and_routing() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry.register_terminal("bca-01", driver).await;

    // Fails closed if terminal not found
    let err_missing = edc_sale(&ctx, &token, 50000, "IDR", Some("mandiri-01"), None)
        .await
        .unwrap_err();
    assert!(matches!(
        err_missing,
        BridgeError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            ..
        }
    ));

    // Succeeds when routing to bca-01 with reference
    let result = edc_sale(&ctx, &token, 50000, "IDR", Some("bca-01"), Some("INV-001"))
        .await
        .unwrap();
    assert!(result.success);
    assert!(result.transaction_id.is_some());
}

#[tokio::test]
async fn edc_terminals_crud_and_dynamic_registration() {
    let tb = TestBridge::new();
    let token_settings = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let token_cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    // 1. Initial listing is empty
    let list = list_edc_terminals_scoped(&ctx, &token_cashier)
        .await
        .unwrap();
    assert_eq!(list, []);

    // 2. Create terminal 1 (wired serial)
    let created1 = create_edc_terminal_scoped(
        &ctx,
        &token_settings,
        CreateEdcTerminalArgs {
            name: "Counter 1 EDC".into(),
            connection_type: "wired".into(),
            transport: "serial".into(),
            address: "COM3".into(),
            vendor: Some("ingenico".into()),
            model: Some("iPP320".into()),
            is_active: Some(true),
        },
    )
    .await
    .unwrap();

    assert_eq!(created1.name, "Counter 1 EDC");
    assert!(created1.is_active);

    // Verified: Driver registered in registry under UUID AND "default"
    assert!(ctx.registry.terminal(&created1.id).await.is_some());
    assert!(ctx.registry.terminal("default").await.is_some());

    // 3. Create terminal 2 (wireless tcp)
    let created2 = create_edc_terminal_scoped(
        &ctx,
        &token_settings,
        CreateEdcTerminalArgs {
            name: "Mobile Pax A920".into(),
            connection_type: "wireless".into(),
            transport: "tcp".into(),
            address: "192.168.1.150:9000".into(),
            vendor: Some("pax".into()),
            model: Some("A920".into()),
            is_active: Some(true),
        },
    )
    .await
    .unwrap();

    // Both terminals exist
    assert!(ctx.registry.terminal(&created2.id).await.is_some());
    let list_after = list_edc_terminals_scoped(&ctx, &token_cashier)
        .await
        .unwrap();
    assert_eq!(list_after.len(), 2);

    // 4. Update terminal 1: deactivate it
    let updated1 = update_edc_terminal_scoped(
        &ctx,
        &token_settings,
        UpdateEdcTerminalArgs {
            id: created1.id.clone(),
            name: created1.name.clone(),
            connection_type: created1.connection_type.clone(),
            transport: created1.transport.clone(),
            address: created1.address.clone(),
            vendor: created1.vendor.clone(),
            model: created1.model.clone(),
            is_active: false,
        },
    )
    .await
    .unwrap();
    assert!(!updated1.is_active);

    // Unregistered from registry, and default alias shifts to created2
    assert!(ctx.registry.terminal(&created1.id).await.is_none());
    assert!(ctx.registry.terminal("default").await.is_some());

    // 5. Delete terminal 2
    delete_edc_terminal_scoped(&ctx, &token_settings, &created2.id)
        .await
        .unwrap();

    assert!(ctx.registry.terminal(&created2.id).await.is_none());
    // Since no active terminals remain, default is also unregistered
    assert!(ctx.registry.terminal("default").await.is_none());

    let final_list = list_edc_terminals_scoped(&ctx, &token_cashier)
        .await
        .unwrap();
    assert_eq!(final_list.len(), 1);
    assert!(!final_list[0].is_active);
}

#[tokio::test]
async fn loopback_terminal_dynamic_sync_and_payment_simulation() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    let token_settings = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let token_cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;

    // 1. Create a loopback terminal
    let term = create_edc_terminal_scoped(
        &ctx,
        &token_settings,
        CreateEdcTerminalArgs {
            name: "Simulator Terminal".into(),
            connection_type: "wired".into(),
            transport: "serial".into(),
            address: "loopback".into(),
            vendor: Some("loopback".into()),
            model: Some("Sim01".into()),
            is_active: Some(true),
        },
    )
    .await
    .unwrap();

    // The simulator registers only in debug builds (`sync_terminal_driver`
    // passes `cfg!(debug_assertions)`): it approves card sales with no
    // acquirer behind it, so a release build must refuse the row and fail
    // closed. Fork at runtime on the same predicate -- asserting only the
    // debug arm is what turned the release-profile CI job red, and
    // weakening the production gate to satisfy this test would ship the
    // simulator. The release arm pins the refusal instead.
    if cfg!(debug_assertions) {
        // Check status via scoped endpoint
        let status = edc_terminal_status_scoped(&ctx, &token_cashier, Some(&term.id))
            .await
            .unwrap();
        assert_eq!(status.status, TerminalStatus::Ready);

        // Perform sale on loopback terminal
        let sale_res = edc_sale(&ctx, &token_cashier, 25000, "IDR", Some(&term.id), None)
            .await
            .unwrap();
        assert!(sale_res.success);
        assert!(sale_res.transaction_id.is_some());
        assert_eq!(sale_res.message, "approved");

        // 2. Create a declining loopback terminal
        let decline_term = create_edc_terminal_scoped(
            &ctx,
            &token_settings,
            CreateEdcTerminalArgs {
                name: "Declining Simulator".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "loopback://decline?reason=lost_card".into(),
                vendor: Some("loopback".into()),
                model: Some("Sim02".into()),
                is_active: Some(true),
            },
        )
        .await
        .unwrap();

        let dec_res = edc_sale(
            &ctx,
            &token_cashier,
            15000,
            "IDR",
            Some(&decline_term.id),
            None,
        )
        .await
        .unwrap();
        assert!(!dec_res.success);
        assert_eq!(dec_res.message, "lost card");
    } else {
        assert!(
            ctx.registry.terminal(&term.id).await.is_none(),
            "a simulator row must not register a driver in a release build"
        );
        assert!(
            ctx.registry.terminal("default").await.is_none(),
            "a refused simulator row must not become the default terminal"
        );
        let status_err = edc_terminal_status_scoped(&ctx, &token_cashier, Some(&term.id))
            .await
            .unwrap_err();
        assert!(matches!(
            status_err,
            BridgeError::Hardware {
                sub_kind: HalErrorKind::NotFound,
                ..
            }
        ));
        let sale_err = edc_sale(&ctx, &token_cashier, 25000, "IDR", Some(&term.id), None)
            .await
            .unwrap_err();
        assert!(matches!(
            sale_err,
            BridgeError::Hardware {
                sub_kind: HalErrorKind::NotFound,
                ..
            }
        ));
    }
}

#[tokio::test]
async fn edc_settle_and_inquiry_permission_and_execution() {
    let tb = TestBridge::new();
    let token_cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let token_guest = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let token_settler = tb
        .token_granting(kasirmu_core::permissions::PAYMENTS_SETTLE)
        .await;
    let ctx = tb.ctx();

    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry.register_terminal("edc-pos1", driver).await;

    // 1. Permission checks: settlement is PAYMENTS_SETTLE alone — a
    // sales-only custom role (SALES_PROCESS without payments:settle)
    // must not force-settle the batch.
    let sales_only_settle = edc_settle(&ctx, &token_cashier, Some("edc-pos1")).await;
    assert!(
        matches!(sales_only_settle, Err(BridgeError::PermissionDenied(_))),
        "SALES_PROCESS alone must not settle: {sales_only_settle:?}"
    );
    let guest_settle = edc_settle(&ctx, &token_guest, Some("edc-pos1")).await;
    assert!(matches!(
        guest_settle,
        Err(BridgeError::PermissionDenied(_))
    ));

    let guest_inq = edc_inquiry(&ctx, &token_guest, "INV-100", Some("edc-pos1")).await;
    assert!(matches!(guest_inq, Err(BridgeError::PermissionDenied(_))));

    // 2. Settle execution (PAYMENTS_SETTLE passes the gate)
    let settle = edc_settle(&ctx, &token_settler, Some("edc-pos1"))
        .await
        .unwrap();
    assert!(settle.success);
    assert_eq!(settle.batch_number.as_deref(), Some("000001"));
    assert_eq!(settle.message, "settlement approved");

    // 3. Inquiry execution
    let inq = edc_inquiry(&ctx, &token_cashier, "INV-100", Some("edc-pos1"))
        .await
        .unwrap();
    assert!(inq.success);
    assert_eq!(inq.transaction_id.as_deref(), Some("mock-inq-INV-100"));
}

/// EDC-AMOUNT-SIGN-01: the direction of a card transaction is the FUNCTION, not
/// the sign. `edc_sale` with a negative amount used to reach the terminal as a
/// charge request whose amount is negative — which some terminals execute as a
/// refund and others reject mid-flow. Red: the driver received it.
#[tokio::test]
async fn a_card_amount_must_be_positive() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = tb.ctx();

    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry
        .register_terminal("bca-01", driver.clone())
        .await;

    let negative = edc_sale(&ctx, &token, -25000, "IDR", Some("bca-01"), None).await;
    assert!(
        matches!(negative, Err(BridgeError::Invalid(_))),
        "a negative sale amount must be refused before the terminal sees it: {negative:?}"
    );

    let zero = edc_sale(&ctx, &token, 0, "IDR", Some("bca-01"), None).await;
    assert!(
        matches!(zero, Err(BridgeError::Invalid(_))),
        "a zero-amount card sale must be refused: {zero:?}"
    );

    // The positive path still reaches the driver.
    let ok = edc_sale(&ctx, &token, 25000, "IDR", Some("bca-01"), None)
        .await
        .unwrap();
    assert!(ok.success);
}

// ── Slice 4: decline / timeout mapping + permission refusals ────────

#[tokio::test]
async fn edc_decline_is_a_result_not_an_error_and_timeout_maps_typed() {
    let tb = TestBridge::new();
    let cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let settler = tb
        .token_granting(kasirmu_core::permissions::PAYMENTS_SETTLE)
        .await;
    let ctx = tb.ctx();
    ctx.registry
        .register_terminal(
            "declining",
            Arc::new(
                kasirmu_hal::drivers::edc::LoopbackEdcTerminal::from_address(
                    "loopback://decline?reason=insufficient-funds",
                ),
            ),
        )
        .await;
    ctx.registry
        .register_terminal(
            "quiet",
            Arc::new(
                kasirmu_hal::drivers::edc::LoopbackEdcTerminal::from_address("loopback://timeout"),
            ),
        )
        .await;

    // A host decline is a completed transaction with success=false —
    // it must NOT surface as a BridgeError (the UI shows the reason).
    let declined = edc_sale(&ctx, &cashier, 50_000, "IDR", Some("declining"), None)
        .await
        .expect("decline is a result, not an error");
    assert!(!declined.success);
    assert!(declined.auth_code.is_none());
    assert!(
        declined.message.contains("insufficient"),
        "decline reason must reach the operator: {}",
        declined.message
    );

    // A timeout is a typed Hardware error — the outcome is UNKNOWN,
    // which is exactly what distinguishes it from a decline.
    let timed_out = edc_sale(&ctx, &cashier, 50_000, "IDR", Some("quiet"), None).await;
    assert!(
        matches!(
            timed_out,
            Err(BridgeError::Hardware {
                sub_kind: HalErrorKind::Timeout,
                ..
            })
        ),
        "timeout must map to Hardware/Timeout: {timed_out:?}"
    );
    let settle_timeout = edc_settle(&ctx, &settler, Some("quiet")).await;
    assert!(matches!(
        settle_timeout,
        Err(BridgeError::Hardware {
            sub_kind: HalErrorKind::Timeout,
            ..
        })
    ));
}

#[tokio::test]
async fn edc_money_commands_refuse_without_their_own_permission() {
    let tb = TestBridge::new();
    // Cashier can sell but not refund/void; guest can do none of it.
    let cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let guest = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry.register_terminal("edc-1", driver).await;

    assert!(matches!(
        edc_sale(&ctx, &guest, 1000, "IDR", Some("edc-1"), None).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        edc_refund(&ctx, &cashier, "txn-1", 1000, "IDR", Some("edc-1")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        edc_void(&ctx, &cashier, "txn-1", Some("edc-1")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // Terminal administration is SETTINGS_EDIT, not a cashier right.
    assert!(matches!(
        create_edc_terminal_scoped(
            &ctx,
            &cashier,
            CreateEdcTerminalArgs {
                name: "X".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "COM1".into(),
                vendor: None,
                model: None,
                is_active: None,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_edc_terminal_scoped(&ctx, &cashier, "edc-1").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        edc_terminal_status_scoped(&ctx, "bad-token", Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn edc_bad_currency_and_refund_amount_refuse_before_terminal() {
    let tb = TestBridge::new();
    let cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let refunder = tb
        .token_granting(kasirmu_core::permissions::SALES_REFUND)
        .await;
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry
        .register_terminal("edc-1", driver.clone())
        .await;

    assert!(matches!(
        edc_sale(&ctx, &cashier, 1000, "ID", Some("edc-1"), None).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        edc_refund(&ctx, &refunder, "txn-1", 0, "IDR", Some("edc-1")).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        edc_refund(&ctx, &refunder, "txn-1", -500, "IDR", Some("edc-1")).await,
        Err(BridgeError::Invalid(_))
    ));
    assert_eq!(
        driver.sale_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "refused amounts must never reach the terminal"
    );
    assert_eq!(
        driver
            .refund_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[test]
fn simulator_terminal_registration_is_refused_when_simulation_disabled() {
    // Release builds pass allow_simulator=false: every spelling of a
    // simulator row must be refused, real hardware rows unaffected.
    let mut row = EdcTerminalConfig {
        id: "sim-1".into(),
        name: "Simulator".into(),
        connection_type: "wired".into(),
        transport: "serial".into(),
        address: "loopback://approve".into(),
        vendor: Some("simulator".into()),
        model: None,
        is_active: true,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    };
    assert!(is_simulator_terminal(&row));
    assert!(!simulator_registration_allowed(&row, false));
    assert!(simulator_registration_allowed(&row, true));
    row.address = "COM3".into();
    row.vendor = Some("ingenico".into());
    assert!(!is_simulator_terminal(&row));
    assert!(simulator_registration_allowed(&row, false));
}

// ── Slice 26d: default-alias / simulator-spelling bugs + uncovered doors ──

fn s26d_row(id: &str, connection_type: &str, transport: &str, address: &str) -> EdcTerminalConfig {
    EdcTerminalConfig {
        id: id.into(),
        name: format!("Terminal {id}"),
        connection_type: connection_type.into(),
        transport: transport.into(),
        address: address.into(),
        vendor: None,
        model: None,
        is_active: true,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

/// The startup bootstrap binds `default` to the earliest *registrable*
/// row, so a dead row earlier in the table cannot leave the register
/// with no terminal. The bridge re-sync after create/update/delete
/// must keep the same invariant: an active row with no registered
/// driver (a simulator row refused in a release build is the real
/// case) must not shadow a later real terminal.
#[tokio::test]
async fn s26d_default_alias_skips_unregistered_earliest_active_row() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    let real = Arc::new(MockEdcTerminal::new());
    real.set_status(Some(TerminalStatus::Ready));
    let later = Arc::new(MockEdcTerminal::new());
    later.set_status(Some(TerminalStatus::Busy));
    let stale = Arc::new(MockEdcTerminal::new());
    stale.set_status(Some(TerminalStatus::PaperError));
    ctx.registry.register_terminal("real-2", real).await;
    ctx.registry.register_terminal("real-3", later).await;
    ctx.registry.register_terminal("default", stale).await;

    let rows = vec![
        s26d_row("dead-1", "wired", "serial", "loopback://approve"),
        s26d_row("real-2", "wired", "serial", "COM3"),
        s26d_row("real-3", "wireless", "tcp", "192.168.1.50:9000"),
    ];
    sync_default_alias(&ctx, &rows).await;
    let status = edc_terminal_status(&ctx, None)
        .await
        .expect("default must alias the earliest registered active row");
    assert_eq!(
        status.status,
        TerminalStatus::Ready,
        "default is real-2, not the stale alias and not real-3"
    );

    // No registered active row at all: the alias is removed, never
    // left pointing at a terminal that is no longer configured.
    sync_default_alias(&ctx, &rows[..1]).await;
    assert!(ctx.registry.terminal("default").await.is_none());
}

/// The HAL loopback parser lowercases the address before matching, so
/// `Loopback://approve` IS a simulator URI to the driver. The bridge
/// classifier must agree in every field, or a capitalised spelling
/// registers as wired/wireless hardware in a release build instead of
/// being refused as a simulator.
#[test]
fn s26d_simulator_spelling_is_case_and_padding_insensitive() {
    for (connection, transport, address, vendor) in [
        ("wired", "serial", "Loopback://approve", None),
        ("wired", "serial", "  LOOPBACK  ", None),
        ("wireless", "tcp", "LoopBack:9000", None),
        ("wired", "serial", "COM3", Some("Simulator")),
        ("wired", "serial", "COM3", Some(" loopback ")),
        ("wired", "Loopback", "COM3", None),
        ("LOOPBACK", "serial", "COM3", None),
    ] {
        let mut row = s26d_row("sim", connection, transport, address);
        row.vendor = vendor.map(str::to_owned);
        assert!(
            is_simulator_terminal(&row),
            "{connection}/{transport}/{address}/{vendor:?} names the simulator"
        );
        assert!(
            !simulator_registration_allowed(&row, false),
            "a simulator spelling must be refused when simulation is disabled"
        );
    }

    // Near-misses stay hardware: the marker must lead the address and
    // match the vendor/transport exactly, not merely appear inside.
    let mut row = s26d_row("real", "wired", "serial", "myloopback-port");
    row.vendor = Some("simulator-x".into());
    assert!(!is_simulator_terminal(&row));
    assert!(simulator_registration_allowed(&row, false));
}

#[tokio::test]
async fn s26d_edc_refund_and_void_success_doors() {
    let tb = TestBridge::new();
    let refunder = tb
        .token_granting(kasirmu_core::permissions::SALES_REFUND)
        .await;
    let voider = tb
        .token_granting(kasirmu_core::permissions::SALES_VOID)
        .await;
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry
        .register_terminal("edc-1", driver.clone())
        .await;

    let refund = edc_refund(&ctx, &refunder, "txn-9", 12_500, "IDR", Some("edc-1"))
        .await
        .expect("refund door runs for SALES_REFUND");
    assert!(refund.success);
    assert_eq!(refund.transaction_id.as_deref(), Some("mock-refund-001"));
    assert_eq!(refund.auth_code.as_deref(), Some("MOCKREF"));
    assert_eq!(refund.message, "refund approved");

    let void = edc_void(&ctx, &voider, "txn-9", Some("edc-1"))
        .await
        .expect("void door runs for SALES_VOID");
    assert!(void.success);
    assert_eq!(void.transaction_id.as_deref(), Some("mock-void-001"));
    assert_eq!(void.message, "void approved");

    assert_eq!(
        driver
            .refund_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
    assert_eq!(
        driver.void_calls.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

/// Every scoped EDC door resolves the session before permission,
/// amount, DB, or driver work: a bogus token is InvalidSession on
/// all of them and the terminal is never touched.
#[tokio::test]
async fn s26d_every_scoped_edc_door_rejects_a_bogus_session_first() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry
        .register_terminal("edc-1", driver.clone())
        .await;
    let bad = "bogus-token";

    assert!(matches!(
        edc_terminal_status_scoped(&ctx, bad, Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        edc_sale(&ctx, bad, 1000, "IDR", Some("edc-1"), None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        edc_settle(&ctx, bad, Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        edc_inquiry(&ctx, bad, "INV-1", Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        edc_refund(&ctx, bad, "txn-1", 1000, "IDR", Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        edc_void(&ctx, bad, "txn-1", Some("edc-1")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_edc_terminals_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_edc_terminal_scoped(
            &ctx,
            bad,
            CreateEdcTerminalArgs {
                name: "X".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "COM1".into(),
                vendor: None,
                model: None,
                is_active: None,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_edc_terminal_scoped(
            &ctx,
            bad,
            UpdateEdcTerminalArgs {
                id: "edc-1".into(),
                name: "X".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "COM1".into(),
                vendor: None,
                model: None,
                is_active: true,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        delete_edc_terminal_scoped(&ctx, bad, "edc-1").await,
        Err(BridgeError::InvalidSession)
    ));

    let calls = driver.sale_calls.load(std::sync::atomic::Ordering::SeqCst)
        + driver
            .settle_calls
            .load(std::sync::atomic::Ordering::SeqCst)
        + driver
            .inquiry_calls
            .load(std::sync::atomic::Ordering::SeqCst)
        + driver
            .refund_calls
            .load(std::sync::atomic::Ordering::SeqCst)
        + driver.void_calls.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(calls, 0, "a refused session must never reach the driver");
}

/// The either/or permission legs: settle is PAYMENTS_SETTLE alone
/// (SETTINGS_EDIT without it is denied), list succeeds on its primary
/// SETTINGS_READ leg, and a token with neither list right is denied.
/// Terminal update is SETTINGS_EDIT, like create/delete.
#[tokio::test]
async fn s26d_edc_either_or_permission_legs() {
    let tb = TestBridge::new();
    let manager = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let reader = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let refunder = tb
        .token_granting(kasirmu_core::permissions::SALES_REFUND)
        .await;
    let settler = tb
        .token_granting(kasirmu_core::permissions::PAYMENTS_SETTLE)
        .await;
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_success();
    ctx.registry.register_terminal("edc-1", driver).await;

    assert!(matches!(
        edc_settle(&ctx, &manager, Some("edc-1")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let settle = edc_settle(&ctx, &settler, Some("edc-1"))
        .await
        .expect("PAYMENTS_SETTLE alone may settle");
    assert!(settle.success);

    let listed = list_edc_terminals_scoped(&ctx, &reader)
        .await
        .expect("SETTINGS_READ alone may list");
    assert!(listed.is_empty());
    assert!(matches!(
        list_edc_terminals_scoped(&ctx, &refunder).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_edc_terminal_scoped(
            &ctx,
            &reader,
            UpdateEdcTerminalArgs {
                id: "edc-1".into(),
                name: "X".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "COM1".into(),
                vendor: None,
                model: None,
                is_active: true,
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

/// CRUD refusals (invalid pairing, ghost update/delete) surface as
/// typed Core errors and leave both the stored rows and the driver
/// registry exactly as they were — a refused edit must not
/// unregister the working default terminal.
#[tokio::test]
async fn s26d_edc_crud_refusals_leave_rows_and_registry_untouched() {
    let tb = TestBridge::new();
    let settings = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let created = create_edc_terminal_scoped(
        &ctx,
        &settings,
        CreateEdcTerminalArgs {
            name: "Counter EDC".into(),
            connection_type: "wired".into(),
            transport: "usb".into(),
            address: "/dev/ttyUSB0".into(),
            vendor: None,
            model: None,
            is_active: None,
        },
    )
    .await
    .expect("usb create registers");
    assert!(created.is_active, "omitted is_active defaults to active");
    assert!(ctx.registry.terminal(&created.id).await.is_some());
    assert!(ctx.registry.terminal("default").await.is_some());

    // wired+tcp is not a registrable pairing.
    let refused = create_edc_terminal_scoped(
        &ctx,
        &settings,
        CreateEdcTerminalArgs {
            name: "Bad pairing".into(),
            connection_type: "wired".into(),
            transport: "tcp".into(),
            address: "192.168.1.50:9000".into(),
            vendor: None,
            model: None,
            is_active: Some(true),
        },
    )
    .await;
    assert!(
        matches!(
            refused,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Validation,
                ..
            })
        ),
        "invalid pairing is a Core validation refusal: {refused:?}"
    );

    // Ghost update/delete are NotFound, and an invalid replacement
    // for the real row is Validation — none may disturb the driver.
    assert!(matches!(
        update_edc_terminal_scoped(
            &ctx,
            &settings,
            UpdateEdcTerminalArgs {
                id: "ghost".into(),
                name: "Ghost".into(),
                connection_type: "wired".into(),
                transport: "serial".into(),
                address: "COM9".into(),
                vendor: None,
                model: None,
                is_active: true,
            },
        )
        .await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    assert!(matches!(
        delete_edc_terminal_scoped(&ctx, &settings, "ghost").await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::NotFound,
            ..
        })
    ));
    assert!(matches!(
        update_edc_terminal_scoped(
            &ctx,
            &settings,
            UpdateEdcTerminalArgs {
                id: created.id.clone(),
                name: "Counter EDC".into(),
                connection_type: "wireless".into(),
                transport: "serial".into(),
                address: "COM3".into(),
                vendor: None,
                model: None,
                is_active: true,
            },
        )
        .await,
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::Validation,
            ..
        })
    ));

    assert!(ctx.registry.terminal(&created.id).await.is_some());
    assert!(ctx.registry.terminal("default").await.is_some());
    // Listing is settings:read (or sales:process), not settings:edit.
    let reader = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let listed = list_edc_terminals_scoped(&ctx, &reader).await.unwrap();
    assert_eq!(listed.len(), 1, "refused creates stored nothing");
    assert_eq!(listed[0].transport, "usb", "refused update changed nothing");
}

/// Sync branches the CRUD suite had not driven: an inactive create
/// registers nothing and does not steal `default`, a bluetooth
/// create registers, and deleting the earliest active row moves
/// `default` to the next registered terminal (same Arc).
#[tokio::test]
async fn s26d_edc_sync_inactive_bluetooth_and_delete_shifts_default() {
    let tb = TestBridge::new();
    let settings = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let first = create_edc_terminal_scoped(
        &ctx,
        &settings,
        CreateEdcTerminalArgs {
            name: "First".into(),
            connection_type: "wired".into(),
            transport: "serial".into(),
            address: "COM3".into(),
            vendor: None,
            model: None,
            is_active: Some(true),
        },
    )
    .await
    .unwrap();

    let inactive = create_edc_terminal_scoped(
        &ctx,
        &settings,
        CreateEdcTerminalArgs {
            name: "Spare (off)".into(),
            connection_type: "wireless".into(),
            transport: "tcp".into(),
            address: "192.168.1.60:9000".into(),
            vendor: None,
            model: None,
            is_active: Some(false),
        },
    )
    .await
    .unwrap();
    assert!(
        ctx.registry.terminal(&inactive.id).await.is_none(),
        "an inactive row never becomes a driver"
    );

    let bluetooth = create_edc_terminal_scoped(
        &ctx,
        &settings,
        CreateEdcTerminalArgs {
            name: "Mobile".into(),
            connection_type: "wireless".into(),
            transport: "bluetooth".into(),
            address: "AA:BB:CC:DD:EE:FF".into(),
            vendor: None,
            model: None,
            is_active: Some(true),
        },
    )
    .await
    .unwrap();
    let bluetooth_driver = ctx
        .registry
        .terminal(&bluetooth.id)
        .await
        .expect("bluetooth create registers a driver");

    delete_edc_terminal_scoped(&ctx, &settings, &first.id)
        .await
        .unwrap();
    let default_driver = ctx
        .registry
        .terminal("default")
        .await
        .expect("default survives deleting the earliest row");
    assert!(
        Arc::ptr_eq(&default_driver, &bluetooth_driver),
        "default shifts to the next registered active terminal"
    );
}

/// Whitespace is not identity for a terminal id either: a padded id
/// resolves its terminal and a whitespace-only id falls back to
/// `default`, matching the blank-id rule. A driver error (unarmed
/// mock) maps to typed Hardware/Unsupported, not NotFound.
#[tokio::test]
async fn s26d_edc_terminal_id_padding_and_driver_error_mapping() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let ready = Arc::new(MockEdcTerminal::new());
    ready.set_status(Some(TerminalStatus::Ready));
    let busy = Arc::new(MockEdcTerminal::new());
    busy.set_status(Some(TerminalStatus::Busy));
    ctx.registry.register_terminal("default", ready).await;
    ctx.registry.register_terminal("term-b", busy).await;
    ctx.registry
        .register_terminal("unarmed", Arc::new(MockEdcTerminal::new()))
        .await;

    assert_eq!(
        edc_terminal_status(&ctx, Some("  term-b  "))
            .await
            .unwrap()
            .status,
        TerminalStatus::Busy
    );
    assert_eq!(
        edc_terminal_status(&ctx, Some("   ")).await.unwrap().status,
        TerminalStatus::Ready
    );
    assert!(matches!(
        edc_terminal_status(&ctx, Some("unarmed")).await,
        Err(BridgeError::Hardware {
            sub_kind: HalErrorKind::Unsupported,
            ..
        })
    ));
}

/// The settlement DTO carries the terminal's total verbatim when one
/// is reported (the mock settle reports none): minor units and
/// currency split from the same Money, never a float.
#[test]
fn s26d_settlement_dto_carries_reported_total() {
    let dto: EdcSettlementDto = EdcSettlementResult {
        success: true,
        batch_number: Some("000042".into()),
        transaction_count: 7,
        total_amount: Some(foundation::Money {
            minor_units: 1_250_000,
            currency: "IDR".parse().unwrap(),
        }),
        message: "settlement approved".into(),
    }
    .into();
    assert_eq!(dto.total_amount, Some(1_250_000));
    assert_eq!(dto.currency.as_deref(), Some("IDR"));
    assert_eq!(dto.transaction_count, 7);
    assert_eq!(dto.batch_number.as_deref(), Some("000042"));
}

// ── Slice 33a: sync refusals for unregistrable rows ───────────────

/// Rows the core writer would never store (blank address, an
/// unpairable connection/transport) and a simulator row where
/// simulation is not allowed must all fail closed at driver sync:
/// any driver already registered under the row id is removed, so a
/// card tender can never reach a stale or approving-without-an-
/// acquirer terminal. The same simulator row registers where
/// simulation IS allowed, proving the refusal is the gate.
#[tokio::test]
async fn s33a_edc_sync_refuses_blank_invalid_and_simulator_rows() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    for (id, connection, transport, address) in [
        ("blank-1", "wired", "serial", "   "),
        ("bad-pair", "wired", "tcp", "192.168.1.50:9000"),
    ] {
        let stale = Arc::new(MockEdcTerminal::new());
        stale.set_status(Some(TerminalStatus::Ready));
        ctx.registry.register_terminal(id, stale).await;
        assert!(ctx.registry.terminal(id).await.is_some());

        sync_terminal_driver(&ctx, &s26d_row(id, connection, transport, address)).await;
        assert!(
            ctx.registry.terminal(id).await.is_none(),
            "{id}: an unregistrable row must unregister its stale driver"
        );
        assert!(matches!(
            edc_terminal_status(&ctx, Some(id)).await,
            Err(BridgeError::Hardware {
                sub_kind: HalErrorKind::NotFound,
                ..
            })
        ));
    }

    // Simulator row: registers where simulation is allowed…
    let sim = s26d_row("sim-1", "wired", "serial", "loopback://approve");
    sync_terminal_driver_with_simulation(&ctx, &sim, true).await;
    assert_eq!(
        edc_terminal_status(&ctx, Some("sim-1"))
            .await
            .unwrap()
            .status,
        TerminalStatus::Ready,
        "an allowed simulator row registers its driver"
    );

    // …and is refused (driver removed) where it is not, which is
    // the release-build posture the production wrapper selects.
    sync_terminal_driver_with_simulation(&ctx, &sim, false).await;
    assert!(
        ctx.registry.terminal("sim-1").await.is_none(),
        "a refused simulator row must unregister its driver"
    );
    assert!(matches!(
        edc_terminal_status(&ctx, Some("sim-1")).await,
        Err(BridgeError::Hardware {
            sub_kind: HalErrorKind::NotFound,
            ..
        })
    ));
}

/// BRIDGE-7: terminal status is SALES_PROCESS or SETTINGS_READ — a
/// session with neither is refused before the terminal is touched,
/// and each leg alone passes.
#[tokio::test]
async fn edc_terminal_status_requires_sales_process_or_settings_read() {
    let tb = TestBridge::new();
    let cashier = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let reader = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let refunder = tb
        .token_granting(kasirmu_core::permissions::SALES_REFUND)
        .await;
    let ctx = tb.ctx();
    let driver = Arc::new(MockEdcTerminal::new());
    driver.set_status(Some(TerminalStatus::Ready));
    ctx.registry.register_terminal("edc-1", driver).await;

    assert!(matches!(
        edc_terminal_status_scoped(&ctx, &refunder, Some("edc-1")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    for token in [&cashier, &reader] {
        let status = edc_terminal_status_scoped(&ctx, token, Some("edc-1"))
            .await
            .expect("either leg alone may read terminal status");
        assert_eq!(status.status, TerminalStatus::Ready);
    }
}

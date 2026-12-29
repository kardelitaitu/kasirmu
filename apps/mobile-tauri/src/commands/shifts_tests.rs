//! Door tests for the generated shifts shims (round 38).
//!
//! Nine doors measured 0/95 lines: the bridge module has its own suite, but no
//! shell had ever resolved a session against it. The generated signatures agree
//! door for door, so this file serves desktop and tablet unchanged.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-shifts-owner";
const VIEWER: &str = "tok-shifts-viewer";
const STORE: &str = "store-a";
const TERMINAL: &str = "term-shift";

fn shifts_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-shifts-viewer', 'Shifts Viewer', '[\"reports:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-shift', 'shift-owner', 'hash', 'Shift Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-shift-viewer', 'shift-viewer', 'hash', 'Viewer', 'role-shifts-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        // resolve_scope opens the SESSION's store database, and open_shift
        // validates the cashier against the STORE's users table.
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let guard = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&guard);
        guard
            .execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-owner', 'Owner', '[\"*\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('role-shifts-viewer', 'Shifts Viewer', '[\"reports:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-shift', 'shift-owner', 'hash', 'Shift Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('user-shift-viewer', 'shift-viewer', 'hash', 'Viewer', 'role-shifts-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OWNER, "user-shift", "role-owner"),
            (VIEWER, "user-shift-viewer", "role-shifts-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    TERMINAL.to_string(),
                    STORE.to_string(),
                    "inst-shift".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn open_args(opening_balance_minor: i64) -> OpenShiftScopedArgs {
    OpenShiftScopedArgs {
        terminal_id: Some("caller-claimed-terminal".into()),
        opening_balance_minor,
    }
}

fn close_args(id: &str, closing_balance_minor: i64) -> CloseShiftScopedArgs {
    CloseShiftScopedArgs {
        id: id.to_string(),
        closing_balance_minor,
        notes: Some("round 38 close".into()),
    }
}

fn ok<T>(door: &str, result: Result<T, AppError>) -> T {
    result.unwrap_or_else(|e| panic!("{door} must answer Ok, got {e:?}"))
}

#[tokio::test]
async fn a_shift_opens_reads_back_and_closes() {
    let (app, _dir) = shifts_state();
    let state = app.state::<AppState>();

    assert!(
        ok(
            "get_active_shift_scoped",
            get_active_shift_scoped(OWNER.to_string(), state.clone()).await,
        )
        .is_none(),
        "a fresh store has no active shift"
    );

    let opened = ok(
        "open_shift_scoped",
        open_shift_scoped(OWNER.to_string(), open_args(50_000), state.clone()).await,
    );
    assert_eq!(opened.status, "open");
    assert_eq!(opened.opening_balance_minor, 50_000);
    assert_eq!(
        opened.user_id, "user-shift",
        "the cashier is the session user"
    );
    assert_eq!(
        opened.terminal_id.as_deref(),
        Some(TERMINAL),
        "the terminal is the session's, never the caller-claimed one"
    );

    let active = ok(
        "get_active_shift_scoped",
        get_active_shift_scoped(OWNER.to_string(), state.clone()).await,
    )
    .expect("the shift is active");
    assert_eq!(active.id, opened.id);

    let second = open_shift_scoped(OWNER.to_string(), open_args(1_000), state.clone()).await;
    assert!(
        matches!(second, Err(AppError::Core { .. })),
        "one cashier cannot hold two open shifts: {second:?}"
    );

    let fetched = ok(
        "get_shift_scoped",
        get_shift_scoped(opened.id.clone(), OWNER.to_string(), state.clone()).await,
    )
    .expect("the shift exists");
    assert_eq!(fetched.id, opened.id);

    let closed = ok(
        "close_shift_scoped",
        close_shift_scoped(
            OWNER.to_string(),
            close_args(&opened.id, 55_000),
            state.clone(),
        )
        .await,
    );
    assert_eq!(closed.status, "closed");
    assert_eq!(closed.closing_balance_minor, Some(55_000));
    assert_eq!(
        closed.cash_difference_minor,
        Some(5_000),
        "an over drawer is a positive difference"
    );
    assert_eq!(closed.notes, "round 38 close");
    assert!(closed.closed_at.is_some());

    assert!(
        ok(
            "get_active_shift_scoped",
            get_active_shift_scoped(OWNER.to_string(), state.clone()).await,
        )
        .is_none(),
        "a closed shift is no longer active"
    );

    let twice =
        close_shift_scoped(OWNER.to_string(), close_args(&opened.id, 1), state.clone()).await;
    assert!(
        matches!(twice, Err(AppError::Core { .. })),
        "a shift cannot be closed twice: {twice:?}"
    );
}

#[tokio::test]
async fn the_list_and_report_doors_answer_after_a_close() {
    let (app, _dir) = shifts_state();
    let state = app.state::<AppState>();

    let opened = ok(
        "open_shift_scoped",
        open_shift_scoped(OWNER.to_string(), open_args(20_000), state.clone()).await,
    );
    ok(
        "close_shift_scoped",
        close_shift_scoped(
            OWNER.to_string(),
            close_args(&opened.id, 18_000),
            state.clone(),
        )
        .await,
    );

    let listed = ok(
        "list_shifts_scoped",
        list_shifts_scoped(OWNER.to_string(), state.clone()).await,
    );
    assert_eq!(listed.len(), 1, "the store has exactly one shift");
    assert_eq!(listed[0].id, opened.id);

    let report = ok(
        "get_shift_report_scoped",
        get_shift_report_scoped(opened.id.clone(), OWNER.to_string(), state.clone()).await,
    );
    assert_eq!(report.shift.id, opened.id);
    assert_eq!(report.sale_count, 0, "no sale was rung up");
    assert!(report.payment_breakdown.is_empty());
    assert!(report.hourly_breakdown.is_empty());
    assert!(report.cash_payouts.is_empty());
    assert_eq!(report.cogs_minor, 0);

    // The drawer expectation is a CLOSE figure: on a closed shift the stored
    // number is final, so the door refuses instead of re-deriving it.
    let settled = get_shift_expected_cash_scoped(
        OWNER.to_string(),
        GetShiftExpectedCashArgs {
            id: opened.id.clone(),
        },
        state.clone(),
    )
    .await;
    assert!(
        settled.is_err(),
        "a closed shift has no live drawer expectation: {settled:?}"
    );

    let ghost = ok(
        "get_shift_scoped",
        get_shift_scoped("shift-ghost".into(), OWNER.to_string(), state.clone()).await,
    );
    assert!(ghost.is_none(), "an unknown shift reads as absent");
}

#[tokio::test]
async fn a_cash_payout_lowers_the_drawer_expectation() {
    let (app, _dir) = shifts_state();
    let state = app.state::<AppState>();

    let opened = ok(
        "open_shift_scoped",
        open_shift_scoped(OWNER.to_string(), open_args(100_000), state.clone()).await,
    );

    let before = ok(
        "get_shift_expected_cash_scoped",
        get_shift_expected_cash_scoped(
            OWNER.to_string(),
            GetShiftExpectedCashArgs {
                id: opened.id.clone(),
            },
            state.clone(),
        )
        .await,
    );
    assert_eq!(before.expected_cash_minor, 100_000);
    assert_eq!(before.total_payouts_minor, 0);

    let payout = ok(
        "create_cash_payout_scoped",
        create_cash_payout_scoped(
            CreateCashPayoutArgs {
                shift_id: opened.id.clone(),
                amount_minor: 25_000,
                reason: "safe drop".into(),
            },
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(payout.amount_minor, 25_000);
    assert_eq!(payout.reason, "safe drop");

    let after = ok(
        "get_shift_expected_cash_scoped",
        get_shift_expected_cash_scoped(
            OWNER.to_string(),
            GetShiftExpectedCashArgs {
                id: opened.id.clone(),
            },
            state.clone(),
        )
        .await,
    );
    assert_eq!(after.total_payouts_minor, 25_000);
    assert_eq!(
        after.expected_cash_minor, 75_000,
        "a payout is money taken out of the drawer"
    );

    let report = ok(
        "get_shift_report_scoped",
        get_shift_report_scoped(opened.id.clone(), OWNER.to_string(), state.clone()).await,
    );
    assert_eq!(report.cash_payouts.len(), 1);

    let zero = create_cash_payout_scoped(
        CreateCashPayoutArgs {
            shift_id: opened.id.clone(),
            amount_minor: 0,
            reason: "nothing".into(),
        },
        OWNER.to_string(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(zero, Err(AppError::Invalid(_))),
        "a zero payout is refused before the store: {zero:?}"
    );

    let ghost = create_cash_payout_scoped(
        CreateCashPayoutArgs {
            shift_id: "shift-ghost".into(),
            amount_minor: 1_000,
            reason: "nowhere".into(),
        },
        OWNER.to_string(),
        state.clone(),
    )
    .await;
    assert!(ghost.is_err(), "an unknown shift cannot take a payout");
}

#[tokio::test]
async fn the_shift_gates_deny_a_viewer_and_the_active_read_is_ungated() {
    let (app, _dir) = shifts_state();
    let state = app.state::<AppState>();

    // The active-shift read carries no permission gate by design: the session
    // identity scopes the row, so a cashier can always ask about their own.
    assert!(
        ok(
            "get_active_shift_scoped",
            get_active_shift_scoped(VIEWER.to_string(), state.clone()).await,
        )
        .is_none()
    );

    let opened = ok(
        "open_shift_scoped",
        open_shift_scoped(OWNER.to_string(), open_args(10_000), state.clone()).await,
    );

    let refused = [
        open_shift_scoped(VIEWER.to_string(), open_args(1_000), state.clone())
            .await
            .map(|_| "open"),
        close_shift_scoped(
            VIEWER.to_string(),
            close_args(&opened.id, 1_000),
            state.clone(),
        )
        .await
        .map(|_| "close"),
        list_shifts_scoped(VIEWER.to_string(), state.clone())
            .await
            .map(|_| "list"),
        get_shift_scoped(opened.id.clone(), VIEWER.to_string(), state.clone())
            .await
            .map(|_| "get"),
        get_shift_report_scoped(opened.id.clone(), VIEWER.to_string(), state.clone())
            .await
            .map(|_| "report"),
        get_shift_expected_cash_scoped(
            VIEWER.to_string(),
            GetShiftExpectedCashArgs {
                id: opened.id.clone(),
            },
            state.clone(),
        )
        .await
        .map(|_| "expected"),
        create_cash_payout_scoped(
            CreateCashPayoutArgs {
                shift_id: opened.id.clone(),
                amount_minor: 1_000,
                reason: "nope".into(),
            },
            VIEWER.to_string(),
            state.clone(),
        )
        .await
        .map(|_| "payout"),
    ];
    for outcome in refused {
        assert!(
            matches!(outcome, Err(AppError::PermissionDenied(_))),
            "a reports:view session must be refused: {outcome:?}"
        );
    }

    let ghost = get_active_shift_scoped("tok-not-a-session".into(), state.clone()).await;
    assert!(
        matches!(ghost, Err(AppError::InvalidSession)),
        "an unknown token refuses"
    );
}

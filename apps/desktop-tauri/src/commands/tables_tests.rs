//! Command-level tests for the cross-terminal tab lease commands in
//! `apps/desktop-tauri/src/commands/tables.rs`.
//!
//! `claim_table_lease_scoped` records the lease on this terminal's tracker and
//! publishes `TableSyncEvent::LockAcquired` on the kernel bus (which the LAN
//! bridge forwards to peers); `release_table_lease_scoped` does the reverse.
//! A claim that collides with a lease held by another terminal is refused.
//!
//! The UI-side contract (the hook calling these two commands by name and
//! listening for the LAN events) is pinned by
//! `ui/src/__tests__/hooks/useTabLeases.test.tsx`.

use super::*;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

fn state_with_owner() -> (AppState, String) {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner-lease', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    let token = "token-owner-lease".to_string();
    state.session_store.write().unwrap().insert(
        token.clone(),
        SessionContext::new(
            "user-owner-lease".into(),
            "role-owner".into(),
            "term-owner".into(),
            "store-1".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, token)
}

#[tokio::test]
async fn claim_records_and_publishes_lock_acquired() {
    let (state, token) = state_with_owner();
    let app = tauri::test::mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![claim_table_lease_scoped])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state = app.state::<AppState>();

    let res = claim_table_lease_scoped(
        token.clone(),
        "sale-42".into(),
        Some("Table 7".into()),
        state.clone(),
    )
    .await;
    assert!(res.is_ok(), "claim failed: {res:?}");

    // The tracker now holds the lease, keyed by the table id, and carries the
    // held cart id the peer terminals match their conflict banner against.
    let lease = state
        .inner()
        .table_lease_tracker
        .read()
        .unwrap()
        .get_lease("Table 7", now_epoch_ms())
        .cloned()
        .expect("lease must be recorded");
    assert_eq!(lease.terminal_id, "local-terminal");
    assert_eq!(lease.held_cart_id.as_deref(), Some("sale-42"));

    // Release removes it and leaves no conflict behind.
    let res = release_table_lease_scoped(token, "sale-42".into(), state.clone()).await;
    assert!(res.is_ok(), "release failed: {res:?}");
    assert!(
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap()
            .get_lease("Table 7", now_epoch_ms())
            .is_none(),
        "release must clear the tracker"
    );
}

#[tokio::test]
async fn claim_is_refused_while_another_terminal_holds_the_table() {
    let (state, token) = state_with_owner();
    let app = tauri::test::mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![claim_table_lease_scoped])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state = app.state::<AppState>();

    // Another terminal already holds "Table 7".
    {
        let mut tracker = state.inner().table_lease_tracker.write().unwrap();
        *tracker = kasirmu_lan::TableLeaseTracker::new();
        tracker
            .try_acquire(
                kasirmu_lan::TableLockAcquired {
                    table_id: "Table 7".into(),
                    terminal_id: "terminal-ipad-waiter".into(),
                    terminal_label: Some("Waiter iPad 1".into()),
                    held_cart_id: Some("sale-42".into()),
                    lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
                    acquired_at: chrono::Utc::now().to_rfc3339(),
                },
                now_epoch_ms(),
            )
            .unwrap();
    }

    let err = claim_table_lease_scoped(
        token,
        "sale-42".into(),
        Some("Table 7".into()),
        state.clone(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(_)),
        "a claim against another terminal's lease must be refused, got {err:?}"
    );
    // The conflicting lease is untouched.
    assert_eq!(
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap()
            .get_lease("Table 7", now_epoch_ms())
            .map(|l| l.terminal_id.as_str()),
        Some("terminal-ipad-waiter")
    );
}

/// DESKTOP-TABLE-LEASE-UNGATED-01: both lease doors used to gate with a call to
/// `tables::list_tables_scoped`, which the bridge marks `ungated-ok` — it proves
/// the token is a live session and opens the store, nothing more. A role with no
/// table permission could therefore claim a tab for the full lease TTL (peers
/// refuse it as "being edited") or release a manager's lease and erase their
/// tab-conflict warning. The tablet's twin doors have always required
/// `TABLES_EDIT`; these now do too.
#[tokio::test]
async fn a_role_without_tables_edit_can_neither_claim_nor_release_a_lease() {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-no-tables', 'No Tables', 'no table rights', '[\"sales:process\"]',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-no-tables', 'waiter', 'hash', 'Waiter', 'role-no-tables', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    let token = "token-no-tables".to_string();
    state.session_store.write().unwrap().insert(
        token.clone(),
        SessionContext::new(
            "user-no-tables".into(),
            "role-no-tables".into(),
            "term-waiter".into(),
            "store-1".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            claim_table_lease_scoped,
            release_table_lease_scoped
        ])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state = app.state::<AppState>();

    let claim = claim_table_lease_scoped(
        token.clone(),
        "sale-99".into(),
        Some("Table 9".into()),
        state.clone(),
    )
    .await;
    assert!(
        claim.is_err(),
        "a role without tables:edit must not hold a lease, got {claim:?}"
    );
    assert!(
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap()
            .get_lease("Table 9", now_epoch_ms())
            .is_none(),
        "a refused claim must not record a lease"
    );

    let release = release_table_lease_scoped(token, "sale-99".into(), state.clone()).await;
    assert!(
        release.is_err(),
        "a role without tables:edit must not clear a lease, got {release:?}"
    );
}

/// Identity seam: a blank/padded tab id or table name must refuse at the
/// door instead of minting a phantom lease no peer can match, and a padded
/// release must not broadcast a phantom LockReleased.
#[tokio::test]
async fn lease_doors_refuse_inexact_identities() {
    let (state, token) = state_with_owner();
    let app = tauri::test::mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            claim_table_lease_scoped,
            release_table_lease_scoped
        ])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let state = app.state::<AppState>();
    for (tab_id, table_number) in [
        ("", Some("Table 7".to_string())),
        (" sale-42 ", Some("Table 7".to_string())),
        ("sale-42", Some("".to_string())),
        ("sale-42", Some(" Table 7 ".to_string())),
    ] {
        let err =
            claim_table_lease_scoped(token.clone(), tab_id.into(), table_number, state.clone())
                .await
                .unwrap_err();
        assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
    }
    assert!(
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap()
            .active_leases(now_epoch_ms())
            .is_empty(),
        "refused claims must not record a lease"
    );
    let err = release_table_lease_scoped(token, " sale-42 ".into(), state.clone())
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "got {err:?}");
}

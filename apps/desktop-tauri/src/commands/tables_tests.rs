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
use kasirmu_bridge::tables::now_epoch_ms;
use kasirmu_core::db::Store;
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
// ── The floor-plan doors (round 15) ─────────────────────────────────
//
// The four cases above drive the two lease doors and their gates. The seven
// CRUD / status / assign / release doors - the ones that also publish a
// TableSyncEvent on the kernel bus - had never run here, so a broken delegation
// or a dropped gate in that half of the file would still have left this suite
// green.
mod floor {
    use super::super::*;

    use crate::error::AppError;
    use crate::state::AppState;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_core::{Store, Table};
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;

    const FLOOR_TOKEN: &str = "tok-floor-owner";
    const FLOOR_VIEWER_TOKEN: &str = "tok-floor-viewer";
    const STORE: &str = "store-1";

    fn floor_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
        let dir = tempdir();
        let conn = migrations::fresh_db();
        {
            let store = Store::new(&conn);
            store.seed_default_roles().unwrap();
            conn.execute_batch(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-floor-owner', 'floor', 'hash', 'Floor Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
            conn.execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-floor-viewer', 'Floor Viewer', '[\"sales:view\",\"sales:process\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-floor-viewer', 'floor-viewer', 'hash', 'Viewer', 'role-floor-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        }
        let mut state = AppState::for_test_with_conn(conn);
        state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
        state.db_manager.open_store(STORE).unwrap();
        {
            // assign_table_order writes tables.active_sale_id, which carries a FK
            // to sales(id) - the row has to exist before a table can be seated.
            let conn = state.db_manager.open_store(STORE).unwrap();
            let db = conn.lock().unwrap();
            db.execute_batch(
                "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES
                    ('sale-floor-1', 'active', 1000, 'IDR', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('sale-floor-2', 'active', 1000, 'IDR', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        }
        {
            let mut sessions = state.session_store.write().unwrap();
            for (token, user, role) in [
                (FLOOR_TOKEN, "user-floor-owner", "role-owner"),
                (FLOOR_VIEWER_TOKEN, "user-floor-viewer", "role-floor-viewer"),
            ] {
                sessions.insert(
                    token.to_string(),
                    SessionContext::new(
                        user.to_string(),
                        role.to_string(),
                        "term-floor".to_string(),
                        STORE.to_string(),
                        "inst-floor".to_string(),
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

    fn floor_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
        match result {
            Ok(value) => value,
            Err(error) => panic!("{door} failed: {error:?}"),
        }
    }

    fn table(name: &str, section: &str, capacity: i64) -> Table {
        Table {
            id: String::default(),
            name: name.into(),
            capacity,
            pos_x: 10.0,
            pos_y: 20.0,
            shape: "circle".into(),
            width: 12.0,
            height: 12.0,
            status: "available".into(),
            active_sale_id: None,
            section: section.into(),
            active: true,
            sort_order: 0,
            created_at: String::default(),
            updated_at: String::default(),
        }
    }

    #[tokio::test]
    async fn the_catalogue_doors_create_read_and_list_by_section() {
        let (app, _dir) = floor_state();
        let state = app.state::<AppState>();
        let token = FLOOR_TOKEN.to_string();

        let created = floor_ok(
            "create_table_scoped",
            create_table_scoped(token.clone(), table("Table 1", "Indoor", 4), state.clone()).await,
        );
        assert!(!created.id.is_empty());
        assert_eq!(created.name, "Table 1");
        assert_eq!(created.status, "available");
        assert!(created.active);

        floor_ok(
            "create second section",
            create_table_scoped(token.clone(), table("Patio A", "Patio", 6), state.clone()).await,
        );

        let all = floor_ok(
            "list_tables_scoped",
            list_tables_scoped(token.clone(), None, state.clone()).await,
        );
        assert_eq!(all.len(), 2);

        let indoor = floor_ok(
            "list_tables_scoped section",
            list_tables_scoped(token.clone(), Some("Indoor".into()), state.clone()).await,
        );
        assert_eq!(indoor.len(), 1);
        assert_eq!(indoor[0].name, "Table 1");

        let one = floor_ok(
            "get_table_scoped",
            get_table_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert_eq!(one.expect("the table just created").name, "Table 1");
        let ghost = floor_ok(
            "get_table_scoped ghost",
            get_table_scoped(token.clone(), "ghost-table".into(), state.clone()).await,
        );
        assert!(ghost.is_none());

        let mut sections = floor_ok(
            "list_sections_scoped",
            list_sections_scoped(token.clone(), state.clone()).await,
        );
        sections.sort();
        assert_eq!(sections, vec!["Indoor".to_string(), "Patio".to_string()]);
    }

    #[tokio::test]
    async fn the_write_doors_move_a_table_through_its_lifecycle() {
        let (app, _dir) = floor_state();
        let state = app.state::<AppState>();
        let token = FLOOR_TOKEN.to_string();

        let created = floor_ok(
            "create",
            create_table_scoped(token.clone(), table("Table 2", "Indoor", 4), state.clone()).await,
        );

        let mut edit = created.clone();
        edit.name = "Table 2 (window)".into();
        edit.capacity = 8;
        edit.sort_order = 5;
        let updated = floor_ok(
            "update_table_scoped",
            update_table_scoped(token.clone(), edit, state.clone()).await,
        );
        assert_eq!(updated.name, "Table 2 (window)");
        assert_eq!(updated.capacity, 8);
        assert_eq!(updated.sort_order, 5);

        let seated = floor_ok(
            "assign_table_order_scoped",
            assign_table_order_scoped(
                token.clone(),
                created.id.clone(),
                "sale-floor-1".into(),
                state.clone(),
            )
            .await,
        );
        assert_eq!(seated.status, "occupied");
        assert_eq!(seated.active_sale_id.as_deref(), Some("sale-floor-1"));

        // A second sale cannot steal an occupied table.
        let stolen = assign_table_order_scoped(
            token.clone(),
            created.id.clone(),
            "sale-floor-2".into(),
            state.clone(),
        )
        .await;
        assert!(
            stolen.is_err(),
            "an occupied table must refuse another sale"
        );

        let released = floor_ok(
            "release_table_scoped",
            release_table_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert_eq!(released.status, "cleaning");
        assert!(released.active_sale_id.is_none());

        let reserved = floor_ok(
            "update_table_status_scoped",
            update_table_status_scoped(
                token.clone(),
                created.id.clone(),
                "reserved".into(),
                state.clone(),
            )
            .await,
        );
        assert_eq!(reserved.status, "reserved");

        // A reserved table is not deletable (the core refuses occupied/reserved
        // rows), so free it first - which is also the documented UI path.
        floor_ok(
            "free before delete",
            update_table_status_scoped(
                token.clone(),
                created.id.clone(),
                "available".into(),
                state.clone(),
            )
            .await,
        );
        floor_ok(
            "delete_table_scoped",
            delete_table_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        let after = floor_ok(
            "list after delete",
            list_tables_scoped(token.clone(), None, state.clone()).await,
        );
        assert!(after.iter().all(|t| t.id != created.id));
    }

    #[tokio::test]
    async fn the_write_doors_name_what_they_cannot_find() {
        let (app, _dir) = floor_state();
        let state = app.state::<AppState>();
        let token = FLOOR_TOKEN.to_string();

        let ghost_assign = assign_table_order_scoped(
            token.clone(),
            "ghost".into(),
            "sale-1".into(),
            state.clone(),
        )
        .await;
        assert!(ghost_assign.is_err(), "assigning a ghost table must refuse");
        let ghost_release =
            release_table_scoped(token.clone(), "ghost".into(), state.clone()).await;
        assert!(
            ghost_release.is_err(),
            "releasing a ghost table must refuse"
        );
        let ghost_status = update_table_status_scoped(
            token.clone(),
            "ghost".into(),
            "available".into(),
            state.clone(),
        )
        .await;
        assert!(ghost_status.is_err(), "a ghost status write must refuse");
        let ghost_delete = delete_table_scoped(token.clone(), "ghost".into(), state.clone()).await;
        assert!(ghost_delete.is_err(), "deleting a ghost table must refuse");

        let bad_status = update_table_status_scoped(
            token.clone(),
            "ghost".into(),
            "underwater".into(),
            state.clone(),
        )
        .await;
        assert!(bad_status.is_err(), "an unknown status must refuse");
    }

    #[tokio::test]
    async fn the_reads_are_open_to_a_viewer_and_the_writes_are_not() {
        let (app, _dir) = floor_state();
        let state = app.state::<AppState>();
        let owner = FLOOR_TOKEN.to_string();
        let viewer = FLOOR_VIEWER_TOKEN.to_string();

        let created = floor_ok(
            "create",
            create_table_scoped(owner.clone(), table("Table 3", "Bar", 2), state.clone()).await,
        );

        // The three read doors are gate-free by design.
        floor_ok(
            "viewer list",
            list_tables_scoped(viewer.clone(), None, state.clone()).await,
        );
        floor_ok(
            "viewer get",
            get_table_scoped(viewer.clone(), created.id.clone(), state.clone()).await,
        );
        floor_ok(
            "viewer sections",
            list_sections_scoped(viewer.clone(), state.clone()).await,
        );

        let mut refused = Vec::new();
        refused.push(
            create_table_scoped(viewer.clone(), table("Table 4", "Bar", 2), state.clone())
                .await
                .map(|_| ()),
        );
        refused.push(
            update_table_scoped(viewer.clone(), created.clone(), state.clone())
                .await
                .map(|_| ()),
        );
        refused.push(
            update_table_status_scoped(
                viewer.clone(),
                created.id.clone(),
                "reserved".into(),
                state.clone(),
            )
            .await
            .map(|_| ()),
        );
        refused.push(
            assign_table_order_scoped(
                viewer.clone(),
                created.id.clone(),
                "sale-bar-1".into(),
                state.clone(),
            )
            .await
            .map(|_| ()),
        );
        refused.push(
            release_table_scoped(viewer.clone(), created.id.clone(), state.clone())
                .await
                .map(|_| ()),
        );
        refused.push(
            delete_table_scoped(viewer, created.id.clone(), state.clone())
                .await
                .map(|_| ()),
        );
        for (index, result) in refused.into_iter().enumerate() {
            assert!(
                matches!(result, Err(AppError::PermissionDenied(_))),
                "write door {index} must refuse a viewer without a tables grant"
            );
        }
    }
}

/// A poisoned tracker must not wedge either lease door for the rest of
/// the session. The tracker is a plain map of whole leases (single
/// insert/remove steps), so recovering the guard cannot expose a
/// half-written lease -- the same rationale as the setup_lan arms.
/// Before the fix the claim returned Internal forever after one panic
/// under the guard, while the release silently skipped the tracker yet
/// still published LockReleased keyed by the cart id, leaving the real
/// lease in place until TTL. Recovery must preserve holders: a foreign
/// lease still conflicts and still cannot be released by this terminal.
#[tokio::test]
async fn both_lease_doors_recover_a_poisoned_tracker_lock() {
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
    // Seed a foreign hold and this terminal's own hold, then poison.
    {
        let mut tracker = state.inner().table_lease_tracker.write().unwrap();
        for (table_id, terminal_id, cart) in [
            ("Table 9", "terminal-ipad-waiter", "sale-99"),
            ("Table 7", "local-terminal", "sale-42"),
        ] {
            tracker
                .try_acquire(
                    kasirmu_lan::TableLockAcquired {
                        table_id: table_id.into(),
                        terminal_id: terminal_id.into(),
                        terminal_label: None,
                        held_cart_id: Some(cart.into()),
                        lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
                        acquired_at: chrono::Utc::now().to_rfc3339(),
                    },
                    now_epoch_ms(),
                )
                .unwrap();
        }
    }
    let tracker = state.inner().table_lease_tracker.clone();
    std::thread::spawn(move || {
        let _guard = tracker.write().unwrap();
        panic!("poison the lease tracker on purpose");
    })
    .join()
    .ok();
    let holder = |table: &str| {
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_lease(table, now_epoch_ms())
            .map(|l| l.terminal_id.clone())
    };

    // The foreign holder is preserved and still conflicts (not Internal).
    let err = claim_table_lease_scoped(
        token.clone(),
        "sale-9".into(),
        Some("Table 9".into()),
        state.clone(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(_)),
        "a claim against a foreign lease after poison must conflict, got {err:?}"
    );
    assert_eq!(holder("Table 9").as_deref(), Some("terminal-ipad-waiter"));

    // A free table can still be claimed after poison.
    claim_table_lease_scoped(
        token.clone(),
        "sale-8".into(),
        Some("Table 8".into()),
        state.clone(),
    )
    .await
    .expect("claim must recover a poisoned tracker, not wedge forever");
    assert_eq!(holder("Table 8").as_deref(), Some("local-terminal"));

    // Releasing by cart id resolves and clears this terminal's lease,
    // and cannot clear the foreign lease.
    release_table_lease_scoped(token.clone(), "sale-42".into(), state.clone())
        .await
        .expect("release must recover a poisoned tracker");
    assert_eq!(holder("Table 7"), None, "release must clear the tracker");
    release_table_lease_scoped(token, "sale-99".into(), state.clone())
        .await
        .expect("foreign release attempt must not error");
    assert_eq!(
        holder("Table 9").as_deref(),
        Some("terminal-ipad-waiter"),
        "a foreign lease must survive this terminal's release"
    );
}

/// Desktop twin of the mobile lease-identity bug: the cached terminal
/// identity can hold a legacy provisioning row verbatim (padded or
/// blank), while the lease tracker refuses a blank/padded `terminal_id`
/// outright and every peer does the same. Publishing the cache as-is
/// therefore refuses the claim as a phantom conflict (or broadcasts a
/// release no tracker matches) instead of holding the lease. The doors
/// must normalise the cache, falling back when it is blank.
#[tokio::test]
async fn lease_doors_normalise_cached_terminal_identity() {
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
    let holder = |table: &str| {
        state
            .inner()
            .table_lease_tracker
            .read()
            .unwrap()
            .get_lease(table, now_epoch_ms())
            .map(|l| (l.terminal_id.clone(), l.terminal_label.clone()))
    };

    *state.inner().terminal_id.lock().await = Some("  desktop-7  ".to_string());
    claim_table_lease_scoped(
        token.clone(),
        "sale-lease-norm-1".into(),
        Some("Table 12".into()),
        state.clone(),
    )
    .await
    .expect("claim with padded cached identity must hold the lease");
    assert_eq!(
        holder("Table 12"),
        Some(("desktop-7".to_string(), Some("desktop-7".to_string()))),
        "claim must be recorded under the trimmed identity peers accept"
    );
    release_table_lease_scoped(token.clone(), "sale-lease-norm-1".into(), state.clone())
        .await
        .expect("release with padded cached identity");
    assert_eq!(holder("Table 12"), None, "release must clear the lease");

    *state.inner().terminal_id.lock().await = Some("   ".to_string());
    claim_table_lease_scoped(
        token,
        "sale-lease-norm-2".into(),
        Some("Table 13".into()),
        state.clone(),
    )
    .await
    .expect("claim with blank cached identity must hold the lease");
    assert_eq!(
        holder("Table 13"),
        Some(("local-terminal".to_string(), Some("terminal".to_string()))),
        "a blank cached identity is absent, so the fallback identity must publish"
    );
}

/// Desktop twin of the mobile ambiguous-release fix (ca75d38c0): the
/// release door resolved `tab_id` by FIRST tracker match on table-or-cart
/// with no holder check, then published `LockReleased` unconditionally.
/// One cart held against two tables therefore freed an arbitrary table
/// (hash order) and announced a release while the other lease still
/// refused the next holder; and a release naming a FOREIGN lease's cart
/// resolved to that table and broadcast a release for it under this
/// terminal's id, clearing peers' conflict warnings while the foreign
/// lease stayed live. Resolution must name exactly one lease held by
/// THIS terminal; ambiguous or foreign matches clear and publish
/// nothing (the leases linger to a table-keyed release or TTL, the
/// safe side).
struct LeaseEventCapture(std::sync::Arc<std::sync::Mutex<Vec<kasirmu_lan::TableSyncEvent>>>);

impl foundation::contracts::EventHandler<kasirmu_lan::TableSyncEvent> for LeaseEventCapture {
    fn handle(&self, event: &kasirmu_lan::TableSyncEvent) -> foundation::contracts::ModuleResult {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

async fn lease_app_with_capture() -> (
    tauri::App<tauri::test::MockRuntime>,
    String,
    std::sync::Arc<std::sync::Mutex<Vec<kasirmu_lan::TableSyncEvent>>>,
) {
    let (state, token) = state_with_owner();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    state
        .kernel
        .lock()
        .await
        .event_bus()
        .subscribe("table.sync", Box::new(LeaseEventCapture(captured.clone())));
    let app = tauri::test::mock_builder()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            claim_table_lease_scoped,
            release_table_lease_scoped
        ])
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, token, captured)
}

fn seed_lease(state: &AppState, table_id: &str, terminal_id: &str, cart: &str) {
    state
        .table_lease_tracker
        .write()
        .unwrap()
        .try_acquire(
            kasirmu_lan::TableLockAcquired {
                table_id: table_id.into(),
                terminal_id: terminal_id.into(),
                terminal_label: None,
                held_cart_id: Some(cart.into()),
                lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
                acquired_at: chrono::Utc::now().to_rfc3339(),
            },
            now_epoch_ms(),
        )
        .unwrap();
}

fn released_table_ids(
    captured: &std::sync::Arc<std::sync::Mutex<Vec<kasirmu_lan::TableSyncEvent>>>,
) -> Vec<String> {
    captured
        .lock()
        .unwrap()
        .iter()
        .filter_map(|event| match event {
            kasirmu_lan::TableSyncEvent::LockReleased(released) => Some(released.table_id.clone()),
            _ => None,
        })
        .collect()
}

fn lease_holder(state: &AppState, table: &str) -> Option<String> {
    state
        .table_lease_tracker
        .read()
        .unwrap()
        .get_lease(table, now_epoch_ms())
        .map(|lease| lease.terminal_id.clone())
}

#[tokio::test]
async fn ambiguous_cart_release_clears_and_publishes_nothing() {
    let (app, token, captured) = lease_app_with_capture().await;
    let state = app.state::<AppState>();
    // This terminal holds the same cart against two tables (claimed
    // again under a second table key without releasing the first).
    seed_lease(state.inner(), "table-7", "local-terminal", "sale-42");
    seed_lease(state.inner(), "table-8", "local-terminal", "sale-42");

    release_table_lease_scoped(token.clone(), "sale-42".into(), state.clone())
        .await
        .expect("ambiguous release must not error");
    assert_eq!(
        lease_holder(state.inner(), "table-7").as_deref(),
        Some("local-terminal"),
        "an ambiguous cart release must not free an arbitrary table"
    );
    assert_eq!(
        lease_holder(state.inner(), "table-8").as_deref(),
        Some("local-terminal"),
        "an ambiguous cart release clears neither lease"
    );
    assert!(
        released_table_ids(&captured).is_empty(),
        "an ambiguous cart release must not be announced to peers"
    );

    // Naming one table exactly still releases that lease alone
    // (space-free ids: tab_id validation refuses whitespace).
    release_table_lease_scoped(token, "table-7".into(), state.clone())
        .await
        .expect("table-keyed release");
    assert_eq!(lease_holder(state.inner(), "table-7"), None);
    assert_eq!(
        lease_holder(state.inner(), "table-8").as_deref(),
        Some("local-terminal")
    );
    assert_eq!(released_table_ids(&captured), vec!["table-7".to_string()]);
}

#[tokio::test]
async fn release_naming_a_foreign_cart_publishes_no_foreign_release() {
    let (app, token, captured) = lease_app_with_capture().await;
    let state = app.state::<AppState>();
    seed_lease(state.inner(), "Table 9", "terminal-ipad-waiter", "sale-99");
    seed_lease(state.inner(), "Table 7", "local-terminal", "sale-42");

    release_table_lease_scoped(token.clone(), "sale-99".into(), state.clone())
        .await
        .expect("foreign release attempt must not error");
    assert_eq!(
        lease_holder(state.inner(), "Table 9").as_deref(),
        Some("terminal-ipad-waiter"),
        "a foreign lease must survive this terminal's release"
    );
    assert!(
        released_table_ids(&captured).is_empty(),
        "no LockReleased may be broadcast for a foreign table"
    );

    // This terminal's own cart still releases and announces its table.
    release_table_lease_scoped(token, "sale-42".into(), state.clone())
        .await
        .expect("own release");
    assert_eq!(lease_holder(state.inner(), "Table 7"), None);
    assert_eq!(released_table_ids(&captured), vec!["Table 7".to_string()]);
}

fn sync_table() -> Table {
    Table {
        id: "table-1".into(),
        name: "Table 1".into(),
        capacity: 4,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "circle".into(),
        width: 12.0,
        height: 12.0,
        status: "occupied".into(),
        active_sale_id: Some("sale-42".into()),
        section: "Indoor".into(),
        active: true,
        sort_order: 0,
        created_at: String::default(),
        updated_at: String::default(),
    }
}

fn published_table(table: &Table) -> Option<Table> {
    match table_status_event(table, "2027-01-01T01:46:00.000Z".into())? {
        kasirmu_lan::TableSyncEvent::StatusChanged(changed) => Some(changed.table),
        other => panic!("expected StatusChanged, got {other:?}"),
    }
}

/// A legacy row holding padded identities publishes them trimmed:
/// peers apply the frame by exact `table.id` lookup and store
/// `active_sale_id` verbatim, so the padded spellings matched no peer
/// row -- or wedged the peer row to a sale no peer holds -- while the
/// local transition answered Ok.
#[test]
fn table_status_normalises_padded_carried_identities() {
    let mut table = sync_table();
    table.id = "  table-1\n".into();
    table.active_sale_id = Some("\tsale-42 ".into());
    let published = published_table(&table).expect("padded identities still publish, trimmed");
    assert_eq!(published.id, "table-1");
    assert_eq!(published.active_sale_id.as_deref(), Some("sale-42"));
}

/// A blank or garbled carried identity names no row or sale a peer
/// holds, so nothing publishes. A present-but-blank sale link must
/// not publish as absent either: that would hand peers an occupied
/// row with no sale.
#[test]
fn table_status_with_blank_or_garbled_identity_publishes_nothing() {
    for id in ["", "   ", "table-\u{7}1"] {
        let mut table = sync_table();
        table.id = id.into();
        assert!(
            published_table(&table).is_none(),
            "table id {id:?} must publish nothing"
        );
    }
    for sale in ["", "   ", "sale-\u{7}42"] {
        let mut table = sync_table();
        table.active_sale_id = Some(sale.into());
        assert!(
            published_table(&table).is_none(),
            "active_sale_id {sale:?} must publish nothing"
        );
    }
}

/// No sale link is legitimate for a free table and publishes as
/// absent -- the identity gate must not refuse the unlinked row.
#[test]
fn table_status_without_sale_link_publishes_absent_link() {
    let mut table = sync_table();
    table.status = "available".into();
    table.active_sale_id = None;
    let published = published_table(&table).expect("unlinked table still publishes");
    assert_eq!(published.status, "available");
    assert_eq!(published.active_sale_id, None);
}

/// A (status, active_sale_id) pair no producer can mint publishes
/// nothing: core's update door carries a legacy row's pair through
/// unchanged (renaming a seated table stays valid), so this publish
/// seam is where an occupied-with-no-sale or free-with-a-link row
/// would otherwise leave as a frame every gated peer refuses whole
/// -- and an ungated peer wedges on, occupied-yet-unopenable or
/// free-yet-owned -- while the local edit answered Ok. An unknown
/// status spelling is refused the same way, matching the receive
/// and discovery gates. Consistent reserved/cleaning rows (no link)
/// still publish.
#[test]
fn table_status_with_inconsistent_sale_pair_publishes_nothing() {
    for (status, sale) in [
        ("occupied", None),
        ("available", Some("sale-42")),
        ("reserved", Some("sale-42")),
        ("cleaning", Some("sale-42")),
        ("seated", Some("sale-42")),
        ("seated", None),
        (" occupied ", Some("sale-42")),
    ] {
        let mut table = sync_table();
        table.status = status.into();
        table.active_sale_id = sale.map(str::to_owned);
        assert!(
            published_table(&table).is_none(),
            "status {status:?} with sale {sale:?} must publish nothing"
        );
    }
    for status in ["reserved", "cleaning"] {
        let mut table = sync_table();
        table.status = status.into();
        table.active_sale_id = None;
        let published =
            published_table(&table).expect("consistent unlinked status still publishes");
        assert_eq!(published.status, status);
        assert_eq!(published.active_sale_id, None);
    }
}

/// The whole row rides the status frame, and its geometry is the one
/// carried field that can break the frame itself: JSON has no
/// non-finite number, so `serde_json` spells a NaN or infinite
/// `pos_x`/`pos_y`/`width`/`height` as `null`, and every peer's
/// `Table` deserialisation then refuses the frame whole -- the
/// transition never lands while the local door answered Ok. Core's
/// create/update/discovery doors refuse non-finite geometry
/// (TBL-08), but the status/assign/release doors carry a legacy
/// row's geometry through unjudged, so the producer withholds the
/// frame like the inconsistent pair above rather than inventing
/// geometry no edit committed. Finite geometry outside the
/// discovery bounds still publishes verbatim, as do a blank name
/// and a negative capacity: the status receivers judge only the
/// stamp and the (status, sale link) pair and core writes only
/// those fields, so those shapes are discovery's judgement, not
/// this frame's -- withholding them would lose a transition every
/// peer would have applied.
#[test]
fn table_status_with_non_finite_geometry_publishes_nothing() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for field in 0..4 {
            let mut table = sync_table();
            match field {
                0 => table.pos_x = bad,
                1 => table.pos_y = bad,
                2 => table.width = bad,
                _ => table.height = bad,
            }
            assert!(
                published_table(&table).is_none(),
                "geometry field {field} = {bad} must publish nothing"
            );
        }
    }
    let mut table = sync_table();
    table.pos_x = 150.0;
    table.pos_y = -5.0;
    table.width = 1.0;
    table.height = 0.0;
    table.capacity = -1;
    table.name = String::new();
    let published = published_table(&table).expect("finite out-of-bounds geometry still publishes");
    assert_eq!(published.pos_x, 150.0);
    assert_eq!(published.pos_y, -5.0);
    assert_eq!(published.width, 1.0);
    assert_eq!(published.height, 0.0);
    assert_eq!(published.capacity, -1);
    assert_eq!(published.name, "");
    assert_eq!(published.status, "occupied");
}

/// The status builder judges `occurred_at` itself, like the KDS
/// builders: it is a required stamp with no absent spelling, and
/// peers store it as the row `updated_at` under a freshness rule
/// that orders stamps as text (core clamps only a parseable
/// near-future stamp), so a blank, padded, garbled, pre-floor, or
/// far-future stamp must publish nothing rather than a frame
/// discarded as stale there -- or, far-future, one that wedges
/// the peer floor plan against every later legitimate transition
/// -- while the local transition answers Ok. A believable stamp
/// publishes in the canonical spelling, not an offset spelling
/// that sorts on the wrong side. The producer minting
/// `Utc::now` first does not excuse the seam.
#[test]
fn table_status_occurred_at_is_judged_in_the_builder() {
    match table_status_event(&sync_table(), "2027-01-02T13:46:00+07:00".to_string()) {
        Some(kasirmu_lan::TableSyncEvent::StatusChanged(changed)) => {
            assert_eq!(changed.occurred_at, "2027-01-02T06:46:00.000Z")
        }
        other => panic!("table status with a believable stamp still publishes: {other:?}"),
    }
    for occurred_at in [
        "",
        "   ",
        "not-a-timestamp",
        " 2027-01-02T06:46:00Z ",
        "2027-01-02T06:46:00Z\u{7}",
        "1970-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    ] {
        assert!(
            table_status_event(&sync_table(), occurred_at.to_string()).is_none(),
            "table status occurred_at {occurred_at:?} must publish no frame"
        );
    }
}

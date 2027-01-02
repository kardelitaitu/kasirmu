//! Door tests for the generated locations shims (round 37).
//!
//! The nine doors were measured 0/107 in both shells: the bridge suite beside
//! them covers the Store calls, and nothing had ever resolved a session. The
//! same file serves desktop and tablet because the generated signatures agree
//! door for door.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-locations-owner";
const VIEWER: &str = "tok-locations-viewer";
const STORE: &str = "store-a";

fn locations_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-locations-viewer', 'Locations Viewer', '[\"settings:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-loc', 'loc-owner', 'hash', 'Locations Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-loc-viewer', 'loc-viewer', 'hash', 'Viewer', 'role-locations-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        // resolve_scope opens the SESSION's store database, so the store has to
        // exist and carry the provisioned baseline: the location rows and the
        // signed tenant subscription the create door reads.
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let guard = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&guard);
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OWNER, "user-loc", "role-owner"),
            (VIEWER, "user-loc-viewer", "role-locations-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-loc".to_string(),
                    STORE.to_string(),
                    "inst-loc".to_string(),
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

fn create_args(id: &str, name: &str) -> CreateLocationArgs {
    CreateLocationArgs {
        id: id.to_string(),
        name: name.to_string(),
        address: None,
        tax_id: None,
        currency: None,
        timezone: None,
    }
}

fn ok<T>(door: &str, result: Result<T, AppError>) -> T {
    result.unwrap_or_else(|e| panic!("{door} must answer Ok, got {e:?}"))
}

#[tokio::test]
async fn the_read_doors_answer_for_the_provisioned_location() {
    let (app, _dir) = locations_state();
    let state = app.state::<AppState>();

    let listed = ok(
        "list_locations_scoped",
        list_locations_scoped(OWNER.to_string(), state.clone()).await,
    );
    assert!(
        listed.iter().any(|l| l.id == "default"),
        "the provisioned location is listed: {listed:?}"
    );

    let primary = ok(
        "get_primary_location_scoped",
        get_primary_location_scoped(OWNER.to_string(), state.clone()).await,
    )
    .expect("a provisioned install has a primary location");
    assert_eq!(primary.id, "default");

    let fetched = ok(
        "get_location_profile_scoped",
        get_location_profile_scoped("default".into(), OWNER.to_string(), state.clone()).await,
    )
    .expect("the default profile exists");
    assert!(fetched.is_primary);

    let ghost = ok(
        "get_location_profile_scoped",
        get_location_profile_scoped("loc-ghost".into(), OWNER.to_string(), state.clone()).await,
    );
    assert!(ghost.is_none(), "an unknown location reads as absent");
}

#[tokio::test]
async fn a_created_location_gets_a_code_and_an_update_sticks() {
    let (app, _dir) = locations_state();
    let state = app.state::<AppState>();

    let created = ok(
        "create_location_profile_scoped",
        create_location_profile_scoped(
            create_args("loc-shim-1", "Branch One"),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(created.id, "loc-shim-1");
    assert_eq!(created.name, "Branch One");
    assert_eq!(created.currency, "USD", "an omitted currency defaults");
    assert_eq!(created.timezone, "UTC", "an omitted timezone defaults");
    assert!(!created.is_primary);

    let listed = ok(
        "list_locations_scoped",
        list_locations_scoped(OWNER.to_string(), state.clone()).await,
    );
    assert!(
        listed.iter().any(|l| l.id == "loc-shim-1"),
        "the new branch is listed: {listed:?}"
    );

    let updated = ok(
        "update_location_profile_scoped",
        update_location_profile_scoped(
            UpdateLocationArgs {
                id: "loc-shim-1".into(),
                name: "Branch One Renamed".into(),
                address: "1 High Street".into(),
                tax_id: "tax-11".into(),
                currency: "IDR".into(),
                timezone: "Asia/Jakarta".into(),
            },
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(updated.name, "Branch One Renamed");
    assert_eq!(updated.currency, "IDR");
    assert_eq!(updated.timezone, "Asia/Jakarta");

    let reread = ok(
        "get_location_profile_scoped",
        get_location_profile_scoped("loc-shim-1".into(), OWNER.to_string(), state.clone()).await,
    )
    .expect("the branch exists");
    assert_eq!(reread.address, "1 High Street");

    let ghost = update_location_profile_scoped(
        UpdateLocationArgs {
            id: "loc-ghost".into(),
            name: "Nowhere".into(),
            address: String::default(),
            tax_id: String::default(),
            currency: "IDR".into(),
            timezone: "UTC".into(),
        },
        OWNER.to_string(),
        state.clone(),
    )
    .await;
    assert!(ghost.is_err(), "an unknown location cannot be updated");
}

#[tokio::test]
async fn promoting_and_deleting_a_location_moves_the_primary_flag() {
    let (app, _dir) = locations_state();
    let state = app.state::<AppState>();

    let second = ok(
        "create_location_profile_scoped",
        create_location_profile_scoped(
            create_args("loc-shim-2", "Branch Two"),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert!(!second.is_primary);

    let promoted = ok(
        "set_primary_location_scoped",
        set_primary_location_scoped("loc-shim-2".into(), OWNER.to_string(), state.clone()).await,
    );
    assert!(promoted.is_primary, "the promoted branch is primary");

    let primary = ok(
        "get_primary_location_scoped",
        get_primary_location_scoped(OWNER.to_string(), state.clone()).await,
    )
    .expect("a primary location exists");
    assert_eq!(primary.id, "loc-shim-2", "only one location is primary");

    // The primary location is protected even when it is a fresh branch.
    let protected =
        delete_location_profile_scoped("loc-shim-2".into(), OWNER.to_string(), state.clone()).await;
    assert!(
        matches!(protected, Err(AppError::Core { .. })),
        "the primary location cannot be deleted: {protected:?}"
    );

    // The provisioned location is pinned by baseline rows (workspace
    // instances and grants), so a deletable branch has to be a fresh one.
    ok(
        "create_location_profile_scoped",
        create_location_profile_scoped(
            create_args("loc-shim-3", "Branch Three"),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    ok(
        "delete_location_profile_scoped",
        delete_location_profile_scoped("loc-shim-3".into(), OWNER.to_string(), state.clone()).await,
    );
    let gone = ok(
        "get_location_profile_scoped",
        get_location_profile_scoped("loc-shim-3".into(), OWNER.to_string(), state.clone()).await,
    );
    assert!(gone.is_none(), "a deleted branch reads as absent");

    let ghost =
        delete_location_profile_scoped("loc-shim-3".into(), OWNER.to_string(), state.clone()).await;
    assert!(ghost.is_err(), "deleting twice refuses");
}

#[tokio::test]
async fn the_ticket_prefix_round_trips_and_each_write_needs_the_edit_grant() {
    let (app, _dir) = locations_state();
    let state = app.state::<AppState>();

    // Create the branch through the door: the provisioned baseline owns no
    // location row a prefix could attach to, and the create door is the only
    // writer of one (it also opens the branch's own store database).
    ok(
        "create_location_profile_scoped",
        create_location_profile_scoped(
            create_args("loc-ticket-1", "Ticket Branch"),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );

    let empty = ok(
        "get_location_ticket_prefix_scoped",
        get_location_ticket_prefix_scoped("loc-ticket-1".into(), OWNER.to_string(), state.clone())
            .await,
    );
    assert!(empty.is_none(), "a fresh location has no prefix");

    let stored = ok(
        "set_location_ticket_prefix_scoped",
        set_location_ticket_prefix_scoped(
            "loc-ticket-1".into(),
            " kds-a ".into(),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        stored.as_deref(),
        Some("KDS-A"),
        "the door echoes what the core stored (trimmed, uppercased)"
    );

    let read = ok(
        "get_location_ticket_prefix_scoped",
        get_location_ticket_prefix_scoped("loc-ticket-1".into(), OWNER.to_string(), state.clone())
            .await,
    );
    assert_eq!(read.as_deref(), Some("KDS-A"));

    let cleared = ok(
        "set_location_ticket_prefix_scoped",
        set_location_ticket_prefix_scoped(
            "loc-ticket-1".into(),
            "   ".into(),
            OWNER.to_string(),
            state.clone(),
        )
        .await,
    );
    assert!(cleared.is_none(), "a whitespace prefix clears the column");

    let ghost = set_location_ticket_prefix_scoped(
        "loc-ghost".into(),
        "KDS-B".into(),
        OWNER.to_string(),
        state.clone(),
    )
    .await;
    assert!(ghost.is_err(), "an unknown location cannot take a prefix");

    // A settings:read session may read (list is gated on settings:read) and
    // every write door refuses it.
    ok(
        "get_location_ticket_prefix_scoped",
        get_location_ticket_prefix_scoped("loc-ticket-1".into(), VIEWER.to_string(), state.clone())
            .await,
    );
    let refused = [
        create_location_profile_scoped(
            create_args("loc-shim-3", "Branch Three"),
            VIEWER.to_string(),
            state.clone(),
        )
        .await
        .map(|_| "create"),
        update_location_profile_scoped(
            UpdateLocationArgs {
                id: "default".into(),
                name: "Nope".into(),
                address: String::default(),
                tax_id: String::default(),
                currency: "IDR".into(),
                timezone: "UTC".into(),
            },
            VIEWER.to_string(),
            state.clone(),
        )
        .await
        .map(|_| "update"),
        set_primary_location_scoped("default".into(), VIEWER.to_string(), state.clone())
            .await
            .map(|_| "set_primary"),
        delete_location_profile_scoped("default".into(), VIEWER.to_string(), state.clone())
            .await
            .map(|_| "delete"),
        set_location_ticket_prefix_scoped(
            "default".into(),
            "KDS-C".into(),
            VIEWER.to_string(),
            state.clone(),
        )
        .await
        .map(|_| "set_prefix"),
    ];
    for outcome in refused {
        assert!(
            matches!(outcome, Err(AppError::PermissionDenied(_))),
            "a settings:read session must be refused: {outcome:?}"
        );
    }
}

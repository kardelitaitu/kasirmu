//! The workspace doors, driven through a real mock app.
//!
//! workspaces.rs keeps eighteen #[tauri::command] shims over
//! kasirmu_bridge::workspaces, plus cfg(test) seams this file calls
//! directly: a remediation_target adapter and the two legacy unscoped
//! assignment symbols, which refuse by design and have no production
//! caller. Every one of them sat at 0 / 231 lines in the pair-256
//! report: the bridge suite owns the behaviour, but nothing entered the shell.
//!
//! Invariants pinned here:
//! * the store is the SESSION's store ("default"), never a wire parameter,
//! * the pre-session picker is reachable only with a ticket minted from the
//!   state's own secret, and a forged one is refused,
//! * the Free tier allows ONE active POS register, so archiving the two
//!   provisioned ones is what makes the create door succeed -- and the second
//!   create is refused by quota, not by a hidden check,
//! * the legacy unscoped symbols refuse by design (they are not registered).

use super::test_seams::{
    get_user_workspace_instances, remediation_target, set_user_workspace_instances,
};
use super::*;
use chrono::Utc;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const WS_TOKEN: &str = "tok-workspaces-shim";
/// The provisioned baseline's store id. The session, the store DB and the
/// seeded instances all agree on it, which is exactly what these doors resolve
/// from the token rather than from the wire.
const WS_STORE: &str = "default";
const WS_INSTANCE: &str = "default-store-pos";

fn ws_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-ws', 'ws', 'hash-not-a-real-pin', 'Workspaces',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(WS_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        WS_TOKEN.into(),
        SessionContext::new(
            "user-ws".into(),
            "role-owner".into(),
            "terminal-1".into(),
            WS_STORE.into(),
            WS_INSTANCE.into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn ws_mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn ws_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn ids(rows: &[WorkspaceDto]) -> Vec<String> {
    rows.iter().map(|row| row.instance_id.clone()).collect()
}

#[tokio::test]
async fn pre_session_picker_doors_answer_only_under_a_minted_ticket() {
    let (state, _temp_dir) = ws_state();
    let app = ws_mock_app(state);
    let st = app.state::<AppState>();
    assert_eq!(
        st.picker_ticket_secret, b"test-picker-ticket-secret",
        "the fixture relies on the test secret AppState installs"
    );
    let ticket = kasirmu_bridge::picker::sign_picker_ticket(
        &st.picker_ticket_secret,
        "user-ws",
        Utc::now().timestamp() + kasirmu_bridge::picker::PICKER_TICKET_TTL_SECS,
    );

    let listed = ws_ok(
        "list_workspaces",
        list_workspaces(app.state(), ticket.clone(), WS_STORE.into()).await,
    );
    // The baseline seeds FIVE instances (store-pos, restaurant-pos,
    // warehouse, admin, kds) under a Free subscription whose
    // allowed_types_json is [store-pos, restaurant-pos, admin]. The
    // picker applies that entitlement, so warehouse/kds must NOT list
    // here even though they exist in the store: pin the exact id set,
    // not just the count, so a same-size wrong set (e.g. warehouse in,
    // restaurant-pos out) also fails.
    let mut listed_ids = ids(&listed);
    listed_ids.sort();
    assert_eq!(
        listed_ids,
        vec![
            "default-admin".to_string(),
            "default-restaurant-pos".to_string(),
            "default-store-pos".to_string(),
        ],
        "the picker applies the Free entitlement, so only store-pos / restaurant-pos / admin list"
    );
    assert!(ids(&listed).contains(&WS_INSTANCE.to_string()));

    let screens = ws_ok(
        "list_workspace_screens",
        list_workspace_screens(
            app.state(),
            ticket.clone(),
            "store-pos".into(),
            WS_STORE.into(),
        )
        .await,
    );
    assert!(
        !screens.is_empty(),
        "the migration seeds the store-pos screen list"
    );

    let forged = list_workspaces(
        app.state(),
        "user-ws.9999999999.deadbeef".into(),
        WS_STORE.into(),
    )
    .await;
    assert!(
        matches!(forged, Err(AppError::PermissionDenied(_))),
        "a forged ticket must be refused, got {forged:?}"
    );
}

#[tokio::test]
async fn scoped_reads_answer_from_the_session_store() {
    let (state, _temp_dir) = ws_state();
    let app = ws_mock_app(state);
    let t = WS_TOKEN.to_string();

    let listed = ws_ok(
        "list_workspaces_scoped",
        list_workspaces_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(
        listed.len(),
        3,
        "the Free entitlement lists only store-pos / restaurant-pos / admin: {:?}",
        ids(&listed)
    );
    assert!(listed.iter().all(|row| row.store_id == WS_STORE));

    let one = ws_ok(
        "get_workspace_instance_scoped",
        get_workspace_instance_scoped(t.clone(), WS_INSTANCE.into(), app.state()).await,
    );
    assert_eq!(one.instance_id, WS_INSTANCE);
    assert_eq!(one.type_key, "store-pos");

    let for_store = ws_ok(
        "list_workspaces_for_store_scoped",
        list_workspaces_for_store_scoped(t.clone(), WS_STORE.into(), app.state()).await,
    );
    assert!(
        ids(&for_store).len() >= ids(&listed).len(),
        "the named-store read is not entitlement-filtered: {:?} vs {:?}",
        ids(&for_store),
        ids(&listed)
    );
    assert!(ids(&for_store).contains(&WS_INSTANCE.to_string()));

    let types = ws_ok(
        "list_all_workspaces_scoped",
        list_all_workspaces_scoped(t.clone(), app.state()).await,
    );
    assert!(
        types.iter().any(|item| item.key == "store-pos"),
        "the Free entitlement must list store-pos: {:?}",
        types
            .iter()
            .map(|item| item.key.clone())
            .collect::<Vec<_>>()
    );

    let screens = ws_ok(
        "list_workspace_screens_scoped",
        list_workspace_screens_scoped(t.clone(), "store-pos".into(), app.state()).await,
    );
    assert!(!screens.is_empty());

    let boot = ws_ok(
        "resolve_boot_store",
        resolve_boot_store(app.state(), None).await,
    );
    assert!(!boot.is_bound, "no device binding was written");
    assert_eq!(boot.store_id, WS_STORE);
}

#[tokio::test]
async fn instance_lifecycle_archives_the_registers_then_creates_within_quota() {
    let (state, _temp_dir) = ws_state();
    let app = ws_mock_app(state);
    let t = WS_TOKEN.to_string();

    // Free allows one active POS register and the baseline ships two, so the
    // create door only succeeds after both are archived.
    let before = create_workspace_instance_scoped(
        t.clone(),
        CreateInstanceRequest {
            id: "ws-blocked".into(),
            type_key: "store-pos".into(),
            store_id: WS_STORE.into(),
            name: "Blocked Register".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
        app.state(),
    )
    .await;
    assert!(
        before.is_err(),
        "two active registers already exceed the Free tier: {before:?}"
    );

    for instance in ["default-store-pos", "default-restaurant-pos"] {
        ws_ok(
            "archive_workspace_instance_scoped",
            archive_workspace_instance_scoped(t.clone(), instance.into(), app.state()).await,
        );
    }
    let remaining = ws_ok(
        "list_workspaces_scoped (after archive)",
        list_workspaces_scoped(t.clone(), app.state()).await,
    );
    assert!(!ids(&remaining).contains(&WS_INSTANCE.to_string()));

    let created = ws_ok(
        "create_workspace_instance_scoped",
        create_workspace_instance_scoped(
            t.clone(),
            CreateInstanceRequest {
                id: "ws-new".into(),
                type_key: "store-pos".into(),
                store_id: WS_STORE.into(),
                name: "Register One".into(),
                purpose_key: Some("general".into()),
                description: Some("opened by the shim test".into()),
                colour: Some("#123456".into()),
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(created.instance_id, "ws-new");
    assert_eq!(created.colour.as_deref(), Some("#123456"));

    ws_ok(
        "update_workspace_instance_scoped",
        update_workspace_instance_scoped(
            t.clone(),
            "ws-new".into(),
            "Register One (renamed)".into(),
            Some("edited by the shim test".into()),
            Some("#654321".into()),
            app.state(),
        )
        .await,
    );
    let reread = ws_ok(
        "get_workspace_instance_scoped (after update)",
        get_workspace_instance_scoped(t.clone(), "ws-new".into(), app.state()).await,
    );
    assert_eq!(reread.name, "Register One (renamed)");
    // The DTO's description comes from the workspace TYPE, not the instance,
    // so the editable field to assert after an update is the colour.
    assert_eq!(reread.colour.as_deref(), Some("#654321"));

    // The quota is now exactly full, so the next create is refused again.
    let full = create_workspace_instance_scoped(
        t.clone(),
        CreateInstanceRequest {
            id: "ws-over".into(),
            type_key: "store-pos".into(),
            store_id: WS_STORE.into(),
            name: "Over Quota".into(),
            purpose_key: None,
            description: None,
            colour: None,
        },
        app.state(),
    )
    .await;
    assert!(
        full.is_err(),
        "the tier holds exactly one register: {full:?}"
    );

    // The Free tier also parks the types it does not entitle (warehouse, kds),
    // so the surplus count is not just the POS registers.
    let suspended = ws_ok(
        "suspend_surplus_workspace_instances_scoped",
        suspend_surplus_workspace_instances_scoped(t.clone(), None, app.state()).await,
    );
    assert!(
        suspended > 0,
        "the provisioned warehouse/kds instances exceed the Free tier"
    );
    let restored = ws_ok(
        "recover_workspace_instances_scoped",
        recover_workspace_instances_scoped(t.clone(), None, app.state()).await,
    );
    // auto_recover_instances counts EVERY active instance against the Free
    // register limit, and the new register plus default-admin already exceed
    // it, so no suspended row gets a slot back.
    assert_eq!(
        restored, 0,
        "the store already holds more active instances than the Free limit"
    );

    assert!(
        recover_workspace_instances_scoped(t.clone(), Some("ghost-store".into()), app.state())
            .await
            .is_err(),
        "an unknown remediation target must be refused before a store db is opened"
    );

    // The shell adapter the module doc keeps for this file.
    let st = app.state::<AppState>();
    let global = st.db.lock().await;
    assert_eq!(
        ws_ok(
            "remediation_target (session store)",
            remediation_target(&global, WS_STORE, Some(WS_STORE.into())),
        ),
        WS_STORE
    );
    assert!(
        remediation_target(&global, WS_STORE, Some("ghost-store".into())).is_err(),
        "the adapter validates the requested id against locations"
    );
}

#[tokio::test]
async fn user_assignments_round_trip_and_the_legacy_symbols_refuse() {
    let (state, _temp_dir) = ws_state();
    let app = ws_mock_app(state);
    let t = WS_TOKEN.to_string();

    ws_ok(
        "set_user_workspace_instances_scoped",
        set_user_workspace_instances_scoped(
            t.clone(),
            "user-ws".into(),
            vec!["default-admin".into(), "default-warehouse".into()],
            Some("default-admin".into()),
            app.state(),
        )
        .await,
    );
    let assigned = ws_ok(
        "get_user_workspace_instances_scoped",
        get_user_workspace_instances_scoped(t.clone(), "user-ws".into(), app.state()).await,
    );
    assert_eq!(
        assigned,
        vec!["default-admin".to_string(), "default-warehouse".to_string()]
    );

    // The default instance drives is_default on the listing.
    let listed = ws_ok(
        "list_workspaces_scoped (after assignment)",
        list_workspaces_scoped(t.clone(), app.state()).await,
    );
    let admin = listed
        .iter()
        .find(|row| row.instance_id == "default-admin")
        .expect("default-admin must still be listed");
    assert!(admin.is_default, "the assignment names it the default");

    let legacy_set = set_user_workspace_instances(
        app.state(),
        "user-ws".into(),
        Vec::new(),
        None,
        "user-ws".into(),
    )
    .await;
    assert!(
        matches!(legacy_set, Err(AppError::PermissionDenied(_))),
        "the legacy unscoped setter must refuse, got {legacy_set:?}"
    );
    let legacy_get = get_user_workspace_instances(app.state(), "user-ws".into()).await;
    assert!(
        matches!(legacy_get, Err(AppError::PermissionDenied(_))),
        "the legacy unscoped getter must refuse, got {legacy_get:?}"
    );
}

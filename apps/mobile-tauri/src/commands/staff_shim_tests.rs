//! Desktop staff shim tests — the sixteen doors of `staff.rs`.
//!
//! `staff.rs` is generated from `scripts/shell-shims/manifest.json`; every body
//! is a one-line delegation to `kasirmu_bridge::staff` (or, for the two role
//! authoring doors, a `serde_json` grant encoding the bridge cannot do itself).
//! The bridge suite covers the behaviour; nothing entered the shell surface, so
//! the module measured 0 / 192 lines. These cases drive the REAL commands
//! through a mock Tauri app against a provisioned global db and exercise the
//! wiring each shim owns: session-token resolution, permission gate, argument
//! order, and the grant encoding.
//!
//! Four cases: the roster reads, role authoring (create/update/delete/restore),
//! the staff lifecycle including the trash, and bootstrap-owner on a fresh
//! installation.

use super::*;
use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const STAFF_TOKEN: &str = "tok-staff-shim";
const STORE: &str = "store-a";
const ADMIN: &str = "user-staff-admin";

/// A provisioned global db whose admin role holds every staff permission the
/// doors gate on, plus the sale keys an authored role will grant, and a
/// provisioned store db.
fn staff_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    // The caller is an OWNER, not a narrow admin: the staff scope policy
    // (modules/staff/src/policy.rs:700) treats an org-global caller as
    // unrestricted and refuses a restricted caller with no assignment row
    // (deny-by-default, H3). A custom role with the staff keys but no reach is
    // exactly the caller that policy exists to stop.
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-staff-admin', 'staffadmin', 'hash-not-a-real-pin', 'Staff Admin',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        STAFF_TOKEN.into(),
        SessionContext::new(
            ADMIN.into(),
            "role-owner".into(),
            "terminal-1".into(),
            STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn complete_profile() -> ProfileArgs {
    ProfileArgs {
        date_of_birth: Some("1990-05-14".into()),
        phone: Some("+14155550123".into()),
        national_id_type: Some("ssn".into()),
        national_id: Some("123456789".into()),
        email: Some("fixture@example.com".into()),
        monthly_take_home_minor: Some(5_000_000),
        emergency_contact_name: Some("Bob".into()),
        emergency_contact_phone: Some("+14155550987".into()),
        ..ProfileArgs::default()
    }
}

#[tokio::test]
async fn roster_and_role_reads_delegate() {
    let (state, _temp_dir) = staff_state();
    let app = mock_app(state);
    let t = STAFF_TOKEN.to_string();

    let roster = ok(
        "list_staff_scoped",
        list_staff_scoped(t.clone(), app.state()).await,
    );
    assert!(
        roster.iter().any(|member| member.id == ADMIN),
        "the provisioned admin must be on the roster: {roster:?}"
    );

    let roles = ok(
        "list_roles_scoped",
        list_roles_scoped(t.clone(), app.state()).await,
    );
    assert!(
        roles.iter().any(|role| role.id == "role-owner"),
        "the seeded preset roles must be listed: {} rows",
        roles.len()
    );

    let keys = ok(
        "list_permission_keys_scoped",
        list_permission_keys_scoped(t.clone(), app.state()).await,
    );
    assert!(
        keys.iter()
            .any(|key| key.key == "sales:void" && key.sensitive),
        "the registry read must expose a registered sensitive key"
    );

    let holders = ok(
        "list_role_holders_scoped",
        list_role_holders_scoped("role-owner".into(), t.clone(), app.state()).await,
    );
    assert!(
        holders.total >= 0 && holders.cap > 0,
        "the holders read answers a capped page: {holders:?}"
    );
}

#[tokio::test]
async fn role_authoring_doors_delegate() {
    let (state, _temp_dir) = staff_state();
    let app = mock_app(state);
    let t = STAFF_TOKEN.to_string();

    let created = ok(
        "create_role_scoped",
        create_role_scoped(
            t.clone(),
            CreateRoleArgs {
                name: "Shift Lead".into(),
                description: "authored by the shim test".into(),
                permissions: vec!["sales:view".into()],
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(created.name, "Shift Lead");

    let updated = ok(
        "update_role_scoped",
        update_role_scoped(
            t.clone(),
            UpdateRoleArgs {
                id: created.id.clone(),
                name: "Shift Lead II".into(),
                description: "renamed by the shim test".into(),
                permissions: vec!["sales:view".into(), "sales:discount".into()],
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(updated.name, "Shift Lead II");

    let live = ok(
        "list_roles_scoped",
        list_roles_scoped(t.clone(), app.state()).await,
    );
    assert!(
        live.iter().any(|role| role.id == created.id),
        "the authored role must be listed"
    );

    ok(
        "delete_role_scoped",
        delete_role_scoped(created.id.clone(), t.clone(), app.state()).await,
    );
    let trash = ok(
        "list_role_trash_scoped",
        list_role_trash_scoped(t.clone(), app.state()).await,
    );
    assert!(
        trash.iter().any(|role| role.id == created.id),
        "the deleted role must move to the trash"
    );

    let restored = ok(
        "restore_role_scoped",
        restore_role_scoped(created.id.clone(), t.clone(), app.state()).await,
    );
    assert_eq!(restored.id, created.id);
    let live = ok(
        "list_roles_scoped (after restore)",
        list_roles_scoped(t.clone(), app.state()).await,
    );
    assert!(
        live.iter().any(|role| role.id == created.id),
        "the restored role must be live again"
    );
}

#[tokio::test]
async fn staff_lifecycle_and_trash_doors_delegate() {
    let (state, _temp_dir) = staff_state();
    let app = mock_app(state);
    let t = STAFF_TOKEN.to_string();

    let created = ok(
        "create_staff_scoped",
        create_staff_scoped(
            t.clone(),
            CreateStaffScopedArgs {
                username: "jdoe".into(),
                pin: "1234".into(),
                display_name: "John Doe".into(),
                role_id: "role-staff".into(),
                profile: complete_profile(),
                assignment: None,
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(created.username, "jdoe");

    let profile = ok(
        "get_staff_profile_scoped",
        get_staff_profile_scoped(t.clone(), created.id.clone(), app.state()).await,
    );
    assert_eq!(
        profile.national_id.as_deref(),
        Some("123456789"),
        "staff:read_identity must reveal the full document"
    );
    assert!(
        profile.national_id_masked.ends_with("6789"),
        "the mask always renders the last four: {}",
        profile.national_id_masked
    );
    assert!(
        profile.is_complete,
        "the fixture profile carries every required field"
    );

    let renamed = ok(
        "update_staff_scoped",
        update_staff_scoped(
            t.clone(),
            UpdateStaffScopedArgs {
                id: created.id.clone(),
                username: "jdoe".into(),
                display_name: "John D.".into(),
                role_id: "role-staff".into(),
                is_active: true,
                pin: None,
                profile: None,
                assignment: None,
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(renamed.display_name, "John D.");

    // The trash refuses a still-active member by name: deactivation is a
    // separate, audited act ("deactivate this member before deleting them").
    let deactivated = ok(
        "update_staff_scoped (deactivate)",
        update_staff_scoped(
            t.clone(),
            UpdateStaffScopedArgs {
                id: created.id.clone(),
                username: "jdoe".into(),
                display_name: "John D.".into(),
                role_id: "role-staff".into(),
                is_active: false,
                pin: None,
                profile: None,
                assignment: None,
            },
            app.state(),
        )
        .await,
    );
    assert!(
        !deactivated.is_active,
        "the update must write is_active = 0"
    );
    ok(
        "delete_staff_scoped",
        delete_staff_scoped(created.id.clone(), t.clone(), app.state()).await,
    );
    let roster = ok(
        "list_staff_scoped (after delete)",
        list_staff_scoped(t.clone(), app.state()).await,
    );
    assert!(
        !roster.iter().any(|member| member.id == created.id),
        "a trashed member must leave the live roster"
    );
    let trash = ok(
        "list_staff_trash_scoped",
        list_staff_trash_scoped(t.clone(), app.state()).await,
    );
    let trashed = trash
        .iter()
        .find(|member| member.id == created.id)
        .expect("the trashed member must appear in the trash");
    assert!(
        trashed.deleted_at.is_some(),
        "trash rows carry the deletion stamp"
    );

    ok(
        "restore_staff_scoped",
        restore_staff_scoped(created.id.clone(), t.clone(), app.state()).await,
    );
    let roster = ok(
        "list_staff_scoped (after restore)",
        list_staff_scoped(t, app.state()).await,
    );
    assert!(
        roster.iter().any(|member| member.id == created.id),
        "the restored member must be live again"
    );
}

#[tokio::test]
async fn bootstrap_owner_door_delegates() {
    // A fresh installation is one with schema and no accounts: bootstrap is the
    // only door that can run there (it takes no session token at all).
    let fresh = migrations::fresh_db();
    let app = mock_app(AppState::for_test_with_conn(fresh));
    let created = ok(
        "bootstrap_owner",
        bootstrap_owner(
            BootstrapOwnerArgs {
                username: "owner".into(),
                pin: "1234".into(),
                display_name: "The Owner".into(),
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(
        created.session.role_id, "role-owner",
        "bootstrap answers a session on the owner role: {created:?}"
    );
    assert!(
        !created.picker_ticket.is_empty(),
        "the workspace picker ticket accompanies the session"
    );
    let refused = bootstrap_owner(
        BootstrapOwnerArgs {
            username: "second".into(),
            pin: "1234".into(),
            display_name: "Second Owner".into(),
        },
        app.state(),
    )
    .await;
    assert!(
        refused.is_err(),
        "bootstrap must refuse once an account exists"
    );

    // The same door on the provisioned fixture (accounts already present).
    let (state, _temp_dir) = staff_state();
    let app = mock_app(state);
    assert!(
        bootstrap_owner(
            BootstrapOwnerArgs {
                username: "another".into(),
                pin: "1234".into(),
                display_name: "Another".into(),
            },
            app.state(),
        )
        .await
        .is_err(),
        "bootstrap must refuse on a provisioned installation"
    );
}

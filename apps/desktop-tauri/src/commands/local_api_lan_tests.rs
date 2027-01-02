//! Desktop LAN door tests (ADR-88 Slice 6): permission/branch
//! gates, status without identity generation, tier-gated enable,
//! validation refusals persisting nothing, enable/disable
//! lifecycle with the `lan_disabled` audit row, rotate/export
//! pinned behaviour, boot decision application.

use super::*;
use tauri::Manager as _;

/// File-backed global DB (identity/key/provider seams open it by
/// path) inside a scratch dir the test owns; store DBs ride the
/// state's own scratch manager. Served store resolves to the
/// primary `store-1`.
async fn lan_app() -> (
    tauri::App<tauri::test::MockRuntime>,
    kasirmu_test_support::ScratchDir,
) {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-desktop-lan");
    let global_path = scratch.path().join("global.db");
    let mut conn = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute_batch(
        "INSERT OR REPLACE INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
            ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
            ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x');
         INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-editor', 'Editor', 'Settings grant', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('role-reader', 'Reader', 'Read only', '[\"settings:read\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('role-noperm', 'None', 'No grants', '[]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('role-branch', 'Branch', 'Branch settings', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('role-other', 'Other', 'Other branch', '[\"settings:read\",\"settings:edit\"]', '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
         INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-editor', 'editor', 'hash', 'Editor', 'role-editor', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-reader', 'reader', 'hash', 'Reader', 'role-reader', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-noperm', 'noperm', 'hash', 'No Perm', 'role-noperm', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-branch', 'branch', 'hash', 'Branch', 'role-branch', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
            ('user-other', 'other', 'hash', 'Other', 'role-other', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();
    kasirmu_core::Settings::set(&conn, "local_api.store_id", "store-1").unwrap();
    for (user, role, branch) in [
        ("user-branch", "role-branch", "store-1"),
        ("user-other", "role-other", "store-b"),
    ] {
        kasirmu_core::db::Store::new(&conn)
            .set_assignment(
                user,
                role,
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec![branch.into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    }
    let mut state = crate::state::AppState::for_test();
    state.db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));
    state.db_path = global_path;
    state.local_api_image_dir = Ok(scratch.path().join("images"));
    {
        let mut guard = state.session_store.write().unwrap();
        for (token, user, role) in [
            ("editor-token", "user-editor", "role-editor"),
            ("reader-token", "user-reader", "role-reader"),
            ("noperm-token", "user-noperm", "role-noperm"),
            ("branch-token", "user-branch", "role-branch"),
            ("other-token", "user-other", "role-other"),
        ] {
            guard.insert(
                token.into(),
                kasirmu_core::session::SessionContext::new(
                    user.into(),
                    role.into(),
                    "term-1".into(),
                    "store-1".into(),
                    "inst-1".into(),
                    "admin".into(),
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
    (app, scratch)
}

async fn audit_kinds(state: &AppState, store_id: &str, expected: &str) -> Vec<String> {
    // Security rows land via the sink's async writer; poll briefly.
    for _ in 0..250 {
        let kinds = {
            let (conn, _path) =
                local_api::open_api_store_connection(&state.db_manager, store_id).unwrap();
            let conn = conn.lock().await;
            let mut stmt = conn
                .prepare(
                    "SELECT details FROM audit_log WHERE action = 'local_api.lan_security' ORDER BY rowid",
                )
                .unwrap();
            let rows: Vec<String> = stmt
                .query_map([], |r| r.get(0))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            rows
        };
        if kinds.iter().any(|d| d.contains(expected)) {
            return kinds;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    Vec::new()
}

/// An assigned private bind + free port on this machine, when one
/// exists (CI sandboxes may have no LAN interface at all).
fn assigned_bind_and_port() -> Option<(String, u16)> {
    let bind = local_api::lan::suggested_bind()?;
    let listener = std::net::TcpListener::bind((bind, 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    drop(listener);
    Some((bind.to_string(), port))
}

#[tokio::test]
async fn lan_doors_permission_and_branch_matrix() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    // Reader + served-branch user read status; other-branch and
    // noperm refuse; ghost session is invalid.
    assert!(status_door(&state, "reader-token").await.is_ok());
    assert!(status_door(&state, "branch-token").await.is_ok());
    assert!(matches!(
        status_door(&state, "other-token").await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        status_door(&state, "noperm-token").await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        status_door(&state, "ghost").await,
        Err(AppError::InvalidSession)
    ));
    // Reader cannot mutate through any door.
    for result in [
        update_config_door(&state, "reader-token", false, None, 3100, None, None)
            .await
            .map(|_| ()),
        rotate_identity_door(&state, "reader-token")
            .await
            .map(|_| ()),
        export_cert_door(&state, "reader-token").await.map(|_| ()),
        update_config_door(&state, "other-token", false, None, 3100, None, None)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn status_fresh_install_generates_no_identity() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.enabled && !status.running);
    assert_eq!(status.bind, None);
    assert_eq!(status.port, 3100);
    assert_eq!(status.fingerprint, None);
    assert_eq!(status.cert_expiry_state, "none");
    assert_eq!(status.store_id, "store-1");
    let db = state.db.lock().await;
    assert!(
        local_api::tls_identity::peek_identity(&db)
            .unwrap()
            .is_none(),
        "status read minted an identity"
    );
}

#[tokio::test]
async fn free_tier_enable_refused_and_nothing_persists() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some("192.168.1.50".into()),
        3100,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("paid plan"), "{err}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.enabled && !status.running);
    assert_eq!(status.bind, None, "refusal persisted the bind");
}

#[tokio::test]
async fn invalid_and_unassigned_binds_refuse_without_persisting() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    for bind in ["8.8.8.8", "kasirmu.local", "0.0.0.0"] {
        let err = update_config_door(
            &state,
            "editor-token",
            true,
            Some(bind.into()),
            3100,
            None,
            Some(LanTierAccess::ReadWrite),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::Invalid(_)), "{bind}: {err:?}");
    }
    // Unassigned private address: honest not-assigned refusal.
    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some("10.255.255.1".into()),
        3100,
        None,
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("not assigned") || err.to_string().contains("cannot assign"),
        "{err}"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.enabled && status.bind.is_none() && !status.running);

    // Saving the same address DISABLED persists intent only.
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        Some("10.255.255.1".into()),
        3200,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running);
    assert_eq!(status.bind.as_deref(), Some("10.255.255.1"));
    assert_eq!(status.port, 3200);
}

#[tokio::test]
async fn enable_disable_lifecycle_and_lan_disabled_event() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping lifecycle arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let status = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    assert!(status.enabled && status.running, "{status:?}");
    assert_eq!(status.bind.as_deref(), Some(bind.as_str()));
    assert!(status.fingerprint.is_some(), "identity minted at enable");
    assert_eq!(status.cert_expiry_state, "ok");
    assert!(status.base_url.is_some());

    // Same-config re-save: no restart, still running.
    let status = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    assert!(status.running);

    // Disable: stops, persists off, emits lan_disabled.
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running);
    let kinds = audit_kinds(&state, "store-1", "lan_disabled").await;
    assert!(
        kinds.iter().any(|d| d.contains("lan_disabled")),
        "lan_disabled row missing: {kinds:?}"
    );
    assert!(
        kinds.iter().any(|d| d.contains("lan_enabled")),
        "lan_enabled row missing: {kinds:?}"
    );
}

#[tokio::test]
async fn rotate_and_export_pinned_behaviour() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    // No bind stored: both refuse naming the remedy.
    let err = export_cert_door(&state, "editor-token").await.unwrap_err();
    assert!(err.to_string().contains("bind"), "{err}");
    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("bind"), "{err}");

    // Save a disabled config; export generates, second export is
    // the same identity.
    update_config_door(
        &state,
        "editor-token",
        false,
        Some("192.168.1.50".into()),
        3100,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    let cert = export_cert_door(&state, "editor-token").await.unwrap();
    assert!(cert.cert_pem.contains("BEGIN CERTIFICATE"));
    assert_eq!(cert.fingerprint_sha256.len(), 64);
    let again = export_cert_door(&state, "editor-token").await.unwrap();
    assert_eq!(again.fingerprint_sha256, cert.fingerprint_sha256);

    // Rotate while disabled: fingerprint changes, event emitted.
    let status = rotate_identity_door(&state, "editor-token").await.unwrap();
    assert!(!status.running);
    assert_ne!(
        status.fingerprint_sha256.as_deref(),
        Some(cert.fingerprint_sha256.as_str())
    );
    let kinds = audit_kinds(&state, "store-1", "cert_rotated").await;
    assert!(
        kinds.iter().any(|d| d.contains("cert_generated")),
        "{kinds:?}"
    );
    assert!(
        kinds.iter().any(|d| d.contains("cert_rotated")),
        "{kinds:?}"
    );
}

#[tokio::test]
async fn boot_start_lan_applies_decision_without_blocking() {
    let (app, scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let image_dir = scratch.path().join("images");

    // Disabled: skip, no error recorded.
    {
        let _op = state.local_api_op.lock().await;
        boot_start_lan(&state, image_dir.clone()).await;
    }
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running && status.last_error.is_none());

    // Enabled with an unbindable config: refused, surfaced in
    // status, boot unblocked (this returns at all).
    {
        let db = state.db.lock().await;
        lan_doors::persist_lan_settings(&db, true, Some("10.255.255.1"), 3100, false).unwrap();
    }
    {
        let _op = state.local_api_op.lock().await;
        boot_start_lan(&state, image_dir.clone()).await;
    }
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running);
    assert!(
        status.last_error.is_some(),
        "boot failure must surface in status"
    );

    // Enabled with a real bind: starts independent of loopback.
    // (Clear the identity the refused arm minted for the other
    // bind — SAN mismatch would rightly refuse this start.)
    if let Some((bind, port)) = assigned_bind_and_port() {
        {
            let db = state.db.lock().await;
            kasirmu_core::Settings::remove(&db, local_api::tls_identity::SETTINGS_LAN_TLS_CERT)
                .unwrap();
            kasirmu_core::Settings::remove(&db, local_api::tls_identity::SETTINGS_LAN_TLS_KEY)
                .unwrap();
            lan_doors::persist_lan_settings(&db, true, Some(&bind), port, false).unwrap();
        }
        {
            let _op = state.local_api_op.lock().await;
            boot_start_lan(&state, image_dir).await;
        }
        let status = status_door(&state, "editor-token").await.unwrap();
        assert!(status.running, "{status:?}");
        assert!(status.last_error.is_none());
        let _op = state.local_api_op.lock().await;
        stop_lan(&state, false).await;
    }
}

#[tokio::test]
async fn registered_wrappers_refuse_before_the_door_on_every_token_class() {
    // The four registered doors carry a VISIBLE gate in the wrapper
    // (the registration sweep reads it) and then re-gate inside the
    // door. The suite above drives the doors only, so before this case
    // nothing proved the wrapper's own gate exists — a wrapper with the
    // gate deleted would still pass every door test.
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let ghost = "ghost-token";

    for result in [
        local_api_lan_status_scoped(ghost.into(), state.clone())
            .await
            .map(|_| ()),
        local_api_lan_update_config_scoped(ghost.into(), false, None, 3100, None, state.clone())
            .await
            .map(|_| ()),
        local_api_lan_rotate_identity_scoped(ghost.into(), state.clone())
            .await
            .map(|_| ()),
        local_api_lan_export_cert_scoped(ghost.into(), state.clone())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{result:?}"
        );
    }

    // A session with no grants: refused on all four, including the read.
    for result in [
        local_api_lan_status_scoped("noperm-token".into(), state.clone())
            .await
            .map(|_| ()),
        local_api_lan_update_config_scoped(
            "noperm-token".into(),
            false,
            None,
            3100,
            None,
            state.clone(),
        )
        .await
        .map(|_| ()),
        local_api_lan_rotate_identity_scoped("noperm-token".into(), state.clone())
            .await
            .map(|_| ()),
        local_api_lan_export_cert_scoped("noperm-token".into(), state.clone())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{result:?}"
        );
    }
}

#[tokio::test]
async fn registered_wrappers_read_with_settings_read_and_mutate_with_settings_edit() {
    // The split between the two grants is the wrapper's whole contract:
    // settings:read answers status, and the three mutating doors must
    // refuse that same session rather than reach the door.
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();

    let status = local_api_lan_status_scoped("reader-token".into(), state.clone())
        .await
        .unwrap();
    let door = status_door(&state, "reader-token").await.unwrap();
    assert_eq!(
        status, door,
        "the wrapper must answer exactly the door's DTO"
    );

    for result in [
        local_api_lan_update_config_scoped(
            "reader-token".into(),
            false,
            None,
            3100,
            None,
            state.clone(),
        )
        .await
        .map(|_| ()),
        local_api_lan_rotate_identity_scoped("reader-token".into(), state.clone())
            .await
            .map(|_| ()),
        local_api_lan_export_cert_scoped("reader-token".into(), state.clone())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "settings:read must not reach a mutating door: {result:?}"
        );
    }

    // The editor holds settings:edit: the wrapper delegates, so the
    // answer is whatever the door answers — here the Free-tier refusal
    // for enabling LAN, identical through both paths.
    let via_wrapper = local_api_lan_update_config_scoped(
        "editor-token".into(),
        true,
        Some("0.0.0.0".into()),
        3100,
        None,
        state.clone(),
    )
    .await;
    let via_door = update_config_door(
        &state,
        "editor-token",
        true,
        Some("0.0.0.0".into()),
        3100,
        None,
        None,
    )
    .await;
    match (via_wrapper, via_door) {
        (Err(wrapper), Err(door)) => assert_eq!(wrapper.to_string(), door.to_string()),
        other => panic!("both paths must refuse identically, got {other:?}"),
    }
}

#[tokio::test]
async fn boot_refuses_an_enabled_config_with_no_stored_bind() {
    // RefuseConfig: enabled intent persisted with no bind address. Boot must
    // surface the refusal (which names Settings) instead of attempting a
    // listener. NOTE the tier-refusal sibling arm is NOT reachable here: the
    // debug build's entitlement shim promotes the seeded Free row to a tier
    // with LAN access (testing::seeded_row_reaches_a_paid_tier), so a
    // NoAccess boot decision only happens in release.
    let (app, scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        lan_doors::persist_lan_settings(&db, true, None, 3100, false).unwrap();
    }
    {
        let _op = state.local_api_op.lock().await;
        boot_start_lan(&state, scratch.path().join("images")).await;
    }
    let recorded = state.local_api_lan_last_error.lock().await.clone();
    let recorded = recorded.expect("a config refusal must be surfaced, not swallowed");
    assert!(
        recorded.to_lowercase().contains("bind") && recorded.contains("Settings"),
        "refusal should name the missing bind and where to fix it: {recorded}"
    );
    assert!(
        state.local_api_lan.lock().await.is_none(),
        "nothing started"
    );
}

#[tokio::test]
async fn boot_turns_an_unreadable_settings_row_into_a_surfaced_error() {
    // read_lan_settings parses stored strings; a corrupt value must not take
    // boot down. It lands in last_error and returns.
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        // read_lan_settings parses defensively (a bad bool is simply off, a
        // bad port falls back), so the only way it fails is a DB error: drop
        // the table Settings::get reads.
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let _op = state.local_api_op.lock().await;
    boot_start_lan(&state, std::path::PathBuf::from("/nonexistent")).await;
    let recorded = state.local_api_lan_last_error.lock().await.clone();
    assert!(recorded.is_some(), "an unreadable row must be surfaced");
    assert!(state.local_api_lan.lock().await.is_none());
}

/// Blocks writes to the three persisted LAN config keys only, so a
/// door's post-start persist step fails while its listener is up.
/// (The TLS identity keys are deliberately left writable: start
/// mints and stores those before persist runs.)
async fn block_lan_config_persist(state: &crate::state::AppState) {
    let db = state.db.lock().await;
    db.execute_batch(
        "CREATE TRIGGER block_lan_cfg_ins BEFORE INSERT ON settings
         WHEN NEW.key IN ('local_api.lan_enabled','local_api.lan_bind','local_api.lan_port')
         BEGIN SELECT RAISE(ABORT, 'settings write blocked for test'); END;
         CREATE TRIGGER block_lan_cfg_upd BEFORE UPDATE ON settings
         WHEN NEW.key IN ('local_api.lan_enabled','local_api.lan_bind','local_api.lan_port')
         BEGIN SELECT RAISE(ABORT, 'settings write blocked for test'); END;",
    )
    .unwrap();
}

/// A first enable whose settings write fails must not leave a
/// listener running: the door stops what it started and surfaces
/// the persist error, so boot never inherits a phantom config.
#[tokio::test]
async fn a_failed_first_enable_persist_stops_the_listener_it_just_started() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping persist-failure arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    block_lan_config_persist(&state).await;
    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("persisting local_api.lan_enabled"),
        "{err}"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
}

/// The restart branch rolls back to the stored config when the new
/// one cannot be persisted: the listener serving the OLD port must
/// be back up, because the settings still name it.
#[tokio::test]
async fn a_failed_restart_persist_puts_the_previous_listener_back() {
    let Some((bind, port_a)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping restart-rollback arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let first = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port_a,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    assert!(first.running, "{first:?}");

    let mut port_b = 0u16;
    for _ in 0..8 {
        let l = std::net::TcpListener::bind((bind.as_str(), 0)).unwrap();
        let p = l.local_addr().unwrap().port();
        drop(l);
        if p != port_a {
            port_b = p;
            break;
        }
    }
    assert_ne!(port_b, port_a, "could not pick a second free port");

    block_lan_config_persist(&state).await;
    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port_b,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("persisting local_api.lan_enabled"),
        "{err}"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        status.running,
        "the rolled-back listener must be up: {status:?}"
    );
    assert_eq!(
        status.port, port_a,
        "settings still name the old port; a listener on {port_b} would be a phantom"
    );
    let base = status.base_url.expect("a running door carries a base url");
    assert!(base.contains(&port_a.to_string()), "{base}");
}

/// An identity write the rotation cannot complete restores the
/// listener it stopped and leaves the pinned certificate in place:
/// no half-rotated state, and status still reports the old
/// fingerprint.
#[tokio::test]
async fn a_refused_rotation_restores_the_listener_and_keeps_the_certificate() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping rotation arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let enabled = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    let fingerprint = enabled
        .fingerprint
        .clone()
        .expect("identity minted at enable");

    {
        let db = state.db.lock().await;
        db.execute_batch(
            "CREATE TRIGGER block_lan_tls_ins BEFORE INSERT ON settings
             WHEN NEW.key IN ('local_api.lan_tls_cert','local_api.lan_tls_key')
             BEGIN SELECT RAISE(ABORT, 'tls write blocked for test'); END;
             CREATE TRIGGER block_lan_tls_upd BEFORE UPDATE ON settings
             WHEN NEW.key IN ('local_api.lan_tls_cert','local_api.lan_tls_key')
             BEGIN SELECT RAISE(ABORT, 'tls write blocked for test'); END;",
        )
        .unwrap();
    }

    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Invalid(_)), "{err:?}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        status.running,
        "the stopped listener must be restored: {status:?}"
    );
    assert_eq!(status.fingerprint, Some(fingerprint), "certificate moved");
}

/// The served-change restart is a no-op while LAN is stopped: a
/// store switch or secret rotation on an install that never enabled
/// LAN must not conjure a listener.
#[tokio::test]
async fn restart_is_a_noop_when_lan_is_stopped() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    restart_lan_for_served_change(&state, None).await.unwrap();
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "{status:?}");
    assert!(status.last_error.is_none(), "{status:?}");
}

/// With a listener up, the restart helper stops it and brings it
/// back on the SAME bind/port (the served store changed, not the
/// address): callers rely on clients finding it where it was.
#[tokio::test]
async fn restart_puts_the_listener_back_on_the_same_bind() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping restart arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let enabled = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    let before = enabled
        .base_url
        .clone()
        .expect("enabled listener has a url");

    {
        let _op = state.local_api_op.lock().await;
        restart_lan_for_served_change(&state, None).await.unwrap();
    }
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        status.running,
        "the restart must leave a listener up: {status:?}"
    );
    assert_eq!(status.base_url, Some(before), "the bind/port moved");
    assert_eq!(status.port, port);
    assert!(status.last_error.is_none(), "{status:?}");
    let _op = state.local_api_op.lock().await;
    stop_lan(&state, false).await;
}

/// A restart that cannot re-open the signing secret leaves LAN DOWN
/// and records why: never a listener silently serving the old store.
#[tokio::test]
async fn a_failed_restart_leaves_lan_down_and_records_the_reason() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping failed-restart arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();

    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::remove(&db, local_api::SETTINGS_SECRET).unwrap();
        db.execute_batch(
            "CREATE TRIGGER block_secret_ins BEFORE INSERT ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;
             CREATE TRIGGER block_secret_upd BEFORE UPDATE ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;",
        )
        .unwrap();
    }

    let err = {
        let _op = state.local_api_op.lock().await;
        restart_lan_for_served_change(&state, None)
            .await
            .unwrap_err()
    };
    assert!(err.to_string().contains("local_api.secret"), "{err}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        !status.running,
        "a failed restart must not leave the old listener: {status:?}"
    );
    let last = status.last_error.expect("the refusal must be surfaced");
    assert!(last.contains("local_api.secret"), "{last}");
}

/// A start that fails for the NEW config, and then also fails when
/// the old config is retried (a certificate that covers neither),
/// leaves LAN stopped and records BOTH failures: the operator must
/// see that nothing is serving, not a bare first error.
#[tokio::test]
async fn a_double_start_failure_stops_lan_and_records_both_errors() {
    let Some((bind, port_a)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping double-failure arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port_a,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();

    // Mint an identity for a DIFFERENT private address: the stored
    // certificate no longer covers this bind, so every start on it
    // refuses with a SAN mismatch — the new config AND the rollback.
    {
        let db = state.db.lock().await;
        local_api::tls_identity::rotate_identity(&db, "10.0.0.7".parse().unwrap()).unwrap();
    }

    let mut port_b = 0u16;
    for _ in 0..8 {
        let probe = std::net::TcpListener::bind((bind.as_str(), 0)).unwrap();
        let p = probe.local_addr().unwrap().port();
        drop(probe);
        if p != port_a {
            port_b = p;
            break;
        }
    }
    assert_ne!(port_b, port_a, "could not pick a second free port");

    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port_b,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("rollback also failed"), "{err}");
    assert!(err.to_string().contains("LAN is stopped"), "{err}");

    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "nothing may be serving: {status:?}");
    let last = status.last_error.expect("the refusal must be surfaced");
    assert!(last.contains("rollback also failed"), "{last}");
}

/// A first enable whose START fails (the signing secret cannot be
/// created) refuses, records the reason and persists nothing: the
/// install is left exactly as it was.
#[tokio::test]
async fn a_first_enable_whose_start_fails_persists_nothing() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping start-failure arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "DELETE FROM settings WHERE key = 'local_api.secret';
             CREATE TRIGGER block_secret_ins BEFORE INSERT ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;",
        )
        .unwrap();
    }
    let err = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap_err();
    assert!(err.to_string().contains("local_api.secret"), "{err}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
    let last = status.last_error.expect("the failure must be surfaced");
    assert!(last.contains("local_api.secret"), "{last}");
}

/// A rotation whose restart cannot re-open the signing secret rolls
/// the CERTIFICATE ROWS back too: the next boot must find the pair
/// that was pinned before the attempt, not a rotated cert with a
/// listener that never came up.
#[tokio::test]
async fn a_rotation_that_cannot_restart_the_listener_restores_the_certificate() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping rotate-rollback arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let enabled = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    let pinned = enabled
        .fingerprint
        .clone()
        .expect("identity minted at enable");

    {
        let db = state.db.lock().await;
        db.execute_batch(
            "DELETE FROM settings WHERE key = 'local_api.secret';
             CREATE TRIGGER block_secret_ins BEFORE INSERT ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;",
        )
        .unwrap();
    }

    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback restart also failed"),
        "{err}"
    );
    assert!(err.to_string().contains("LAN is stopped"), "{err}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "{status:?}");
    assert_eq!(
        status.fingerprint,
        Some(pinned),
        "the certificate rows must be the pre-attempt pair"
    );
    let last = status.last_error.expect("the failure must be surfaced");
    assert!(last.contains("rollback restart also failed"), "{last}");
}

/// A served store that cannot be re-opened during the rotate's
/// security emit is LOGGED, not fatal to the rotation (best-effort
/// row, webhook precedent) — but the restart that follows fails on
/// the same store, so the door rolls the certificate back and
/// reports that LAN is stopped.
#[tokio::test]
async fn an_unopenable_store_during_the_security_emit_still_rolls_back_cleanly() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping emit-failure arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let enabled = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    let pinned = enabled
        .fingerprint
        .clone()
        .expect("identity minted at enable");

    // Replace the served store's database file with a DIRECTORY:
    // open_wal_connection cannot open it (CANTOPEN), so the emit's
    // sink cannot be built and the restart fails on the same path.
    let store_path = state.db_manager.checked_store_db_path("store-1").unwrap();
    std::fs::remove_file(&store_path).unwrap();
    std::fs::create_dir(&store_path).unwrap();

    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback restart also failed"),
        "{err}"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "{status:?}");
    assert_eq!(
        status.fingerprint,
        Some(pinned),
        "certificate rows must be restored"
    );
    let _ = std::fs::remove_dir(&store_path);
}

/// A save onto a NEW port restarts the listener and persists the new
/// port: the restart branch that keeps settings and listener in step
/// (the failure of which is covered above) has to work when nothing
/// refuses.
#[tokio::test]
async fn a_new_port_restarts_and_persists_the_listener() {
    let Some((bind, port_a)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping port-change arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port_a,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();

    let mut port_b = 0u16;
    for _ in 0..8 {
        let probe = std::net::TcpListener::bind((bind.as_str(), 0)).unwrap();
        let p = probe.local_addr().unwrap().port();
        drop(probe);
        if p != port_a {
            port_b = p;
            break;
        }
    }
    assert_ne!(port_b, port_a, "could not pick a second free port");

    let status = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port_b,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    assert!(status.running, "{status:?}");
    assert_eq!(status.port, port_b);
    assert!(status.last_error.is_none(), "{status:?}");
    let base = status.base_url.expect("a running door carries a base url");
    assert!(base.contains(&port_b.to_string()), "{base}");
    let _op = state.local_api_op.lock().await;
    stop_lan(&state, false).await;
}

/// A successful rotation while the listener is UP restarts it on the
/// same bind and leaves no last_error: the normal remedy path, which
/// no earlier case drove end-to-end (the failure twin is above).
#[tokio::test]
async fn a_successful_rotation_while_running_restarts_the_listener() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping successful-rotate arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    let enabled = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    let pinned = enabled
        .fingerprint
        .clone()
        .expect("identity minted at enable");

    let status = rotate_identity_door(&state, "editor-token").await.unwrap();
    assert!(status.running, "the listener must come back: {status:?}");
    assert_ne!(
        status.fingerprint,
        Some(pinned),
        "the rotation must mint a new pair"
    );
    assert!(status.last_error.is_none(), "{status:?}");
    let _op = state.local_api_op.lock().await;
    stop_lan(&state, false).await;
}

/// Rotation is the remedy for an enabled-but-down LAN (expired cert
/// refused boot): the door attempts the start and, when it fails,
/// records the reason and returns it — not a silent down state.
#[tokio::test]
async fn a_rotation_of_an_enabled_but_stopped_lan_that_cannot_start_reports_why() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping enabled-but-down arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    {
        let _op = state.local_api_op.lock().await;
        stop_lan(&state, false).await;
    }
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "DELETE FROM settings WHERE key = 'local_api.secret';
             CREATE TRIGGER block_secret_ins BEFORE INSERT ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;",
        )
        .unwrap();
    }

    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("local_api.secret"), "{err}");
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "{status:?}");
    let last = status.last_error.expect("the failure must be surfaced");
    assert!(last.contains("local_api.secret"), "{last}");
}

/// A status read against an unreadable settings table is an ERROR,
/// never a fabricated "disabled" answer: the caller must be able to
/// tell a broken profile from a switched-off one.
#[tokio::test]
async fn status_against_an_unreadable_settings_table_errors() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        db.execute_batch("DROP TABLE settings;").unwrap();
    }
    let err = status_door(&state, "editor-token").await.unwrap_err();
    assert!(matches!(err, AppError::Internal(_)), "{err:?}");
}

/// ADR-88 D8 toggle independence at the door, without ever
/// broadcasting in a test: discovery-on + LAN-off persists intent
/// and advertises nothing; LAN-on + discovery-off runs with no
/// advertiser; `None` keeps the persisted toggle; a persisted
/// toggle change audits `discovery_toggled`. (Discovery-on while
/// running is covered by the fake-registrar controller tests in
/// kasirmu-local-api — a real advertiser must not broadcast from
/// a test.)
#[tokio::test]
async fn discovery_toggle_is_independent_and_audited() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();

    // Fresh install: both off.
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.discovery_enabled && !status.discovery_running);
    assert_eq!(status.discovery_error, None);

    // Discovery on, LAN off: intent persists, nothing advertises,
    // the listener does not start.
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        None,
        3100,
        Some(true),
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
    assert!(status.discovery_enabled, "{status:?}");
    assert!(!status.discovery_running);
    assert_eq!(status.discovery_error, None);
    let kinds = audit_kinds(&state, "store-1", "discovery_toggled").await;
    assert!(
        kinds.iter().any(|d| d.contains("discovery_toggled")),
        "discovery_toggled row missing: {kinds:?}"
    );

    // `None` keeps the persisted toggle across an unrelated save.
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        None,
        3200,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(
        status.discovery_enabled,
        "None must keep intent: {status:?}"
    );
    assert_eq!(status.port, 3200);

    // Toggle back off: persisted, audited again.
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        None,
        3200,
        Some(false),
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(!status.discovery_enabled && !status.discovery_running);

    // LAN on + discovery off: listener runs, no advertiser.
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping LAN-on arm");
        return;
    };
    let status = update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind.clone()),
        port,
        Some(false),
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    assert!(status.enabled && status.running, "{status:?}");
    assert!(!status.discovery_enabled && !status.discovery_running);
    assert_eq!(status.discovery_error, None);

    // Disable LAN: discovery intent untouched (still off here).
    let status = update_config_door(
        &state,
        "editor-token",
        false,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();
    assert!(!status.running && !status.discovery_running);
}

/// A no-change enabling save must be recognised as same-as-running
/// in every valid spelling of the running bind, or it falls into
/// the bind test and collides with our own listener: an IPv6 ULA
/// re-saved expanded or upper-case is the same address the
/// listener already holds, not a new config to probe. A different
/// address, a different port, a disabling save, and an
/// unparseable bind are never same-as-running.
#[test]
fn same_as_running_compares_the_parsed_bind_not_its_spelling() {
    let running = Some(LanConfig {
        bind: "fd07:b51a:cc66::1".parse().unwrap(),
        port: 3101,
    });
    for spelling in [
        "fd07:b51a:cc66::1",
        "fd07:b51a:cc66:0:0:0:0:1",
        "FD07:B51A:CC66::1",
        " fd07:b51a:cc66::1 ",
    ] {
        assert!(
            same_as_running(true, Some(spelling), 3101, running),
            "{spelling:?} is the running bind and must skip the bind test"
        );
    }
    assert!(!same_as_running(
        true,
        Some("fd07:b51a:cc66::2"),
        3101,
        running
    ));
    assert!(!same_as_running(
        true,
        Some("fd07:b51a:cc66::1"),
        3102,
        running
    ));
    assert!(!same_as_running(
        false,
        Some("fd07:b51a:cc66::1"),
        3101,
        running
    ));
    assert!(!same_as_running(true, Some("not-an-ip"), 3101, running));
    assert!(!same_as_running(true, None, 3101, running));
    assert!(!same_as_running(
        true,
        Some("fd07:b51a:cc66::1"),
        3101,
        None
    ));
}

/// Rotation is also the remedy when the LAN is enabled but down: the door
/// attempts the start, and a successful start clears the recorded error.
#[tokio::test]
async fn a_rotation_of_an_enabled_but_stopped_lan_that_can_start_clears_the_error() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping enabled-but-down success arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();
    {
        let _op = state.local_api_op.lock().await;
        stop_lan(&state, false).await;
    }
    // A stale reason from an earlier failure must not survive a recovery.
    set_last_error(
        &state,
        Some("stale reason from an earlier boot".to_string()),
    )
    .await;

    let status = rotate_identity_door(&state, "editor-token").await.unwrap();
    assert!(
        status.running,
        "the rotation must bring the LAN back up: {status:?}"
    );
    assert!(
        status.last_error.is_none(),
        "a successful start clears the recorded reason: {status:?}"
    );
    let _op = state.local_api_op.lock().await;
    stop_lan(&state, false).await;
}

/// The registered rotate and export wrappers carry their own gate and then
/// delegate: driving them proves the command surface (not only the doors)
/// behaves, including the permission refusal in front of each.
#[tokio::test]
async fn registered_rotate_and_export_wrappers_gate_then_delegate() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping wrapper arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();

    // A reader lacks settings:edit and must be refused BEFORE the door runs.
    let refused_rotate =
        local_api_lan_rotate_identity_scoped("reader-token".to_string(), state.clone())
            .await
            .unwrap_err();
    assert!(
        refused_rotate.to_string().contains("permission"),
        "{refused_rotate}"
    );
    let refused_export =
        local_api_lan_export_cert_scoped("reader-token".to_string(), state.clone())
            .await
            .unwrap_err();
    assert!(
        refused_export.to_string().contains("permission"),
        "{refused_export}"
    );

    // The editor may export the certificate the enable minted.
    let cert = local_api_lan_export_cert_scoped("editor-token".to_string(), state.clone())
        .await
        .unwrap();
    assert!(
        !cert.cert_pem.is_empty(),
        "the wrapper must answer the certificate"
    );
    assert!(!cert.fingerprint.is_empty(), "and its fingerprint");

    // And may rotate it.
    let status = local_api_lan_rotate_identity_scoped("editor-token".to_string(), state.clone())
        .await
        .unwrap();
    assert!(status.running, "{status:?}");

    let _op = state.local_api_op.lock().await;
    stop_lan(&state, false).await;
}

/// A rotation whose restart fails AND whose certificate restore is also
/// refused must say so — and leave LAN stopped, with the reason surfaced.
#[tokio::test]
async fn a_rotation_whose_certificate_restore_is_refused_reports_both_failures() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping restore-failure arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    update_config_door(
        &state,
        "editor-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::Read),
    )
    .await
    .unwrap();

    // Remember the pinned identity rows so a trigger can recognise exactly
    // THOSE values: the rotation's fresh pair passes, the restore does not.
    let (old_cert, old_key) = {
        let db = state.db.lock().await;
        let cert = kasirmu_core::Settings::get(&db, "local_api.lan_tls_cert")
            .unwrap()
            .expect("cert row at enable");
        let key = kasirmu_core::Settings::get(&db, "local_api.lan_tls_key")
            .unwrap()
            .expect("key row at enable");
        (cert, key)
    };
    let quoted = |v: &str| v.replace('\'', "''");

    {
        let db = state.db.lock().await;
        db.execute_batch(&format!(
            "DELETE FROM settings WHERE key = 'local_api.secret';
             CREATE TRIGGER block_secret_ins BEFORE INSERT ON settings
             WHEN NEW.key = 'local_api.secret'
             BEGIN SELECT RAISE(ABORT, 'secret write blocked for test'); END;
             CREATE TRIGGER block_old_identity_ins BEFORE INSERT ON settings
             WHEN NEW.key IN ('local_api.lan_tls_cert','local_api.lan_tls_key')
              AND NEW.value IN ('{}','{}')
             BEGIN SELECT RAISE(ABORT, 'restore blocked for test'); END;
             CREATE TRIGGER block_old_identity_upd BEFORE UPDATE ON settings
             WHEN NEW.key IN ('local_api.lan_tls_cert','local_api.lan_tls_key')
              AND NEW.value IN ('{}','{}')
             BEGIN SELECT RAISE(ABORT, 'restore blocked for test'); END;",
            quoted(&old_cert),
            quoted(&old_key),
            quoted(&old_cert),
            quoted(&old_key),
        ))
        .unwrap();
    }

    let err = rotate_identity_door(&state, "editor-token")
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("restoring the previous certificate also failed"),
        "{err}"
    );
    assert!(
        err.to_string().contains("restore blocked for test"),
        "{err}"
    );

    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(!status.running, "{status:?}");
    let last = status.last_error.expect("the failure must be surfaced");
    assert!(
        last.contains("restoring the previous certificate also failed"),
        "{last}"
    );
}

/// A LAN mutation that waits on the lifecycle op lock must be
/// branch-gated against the store served when it ACTS, not the
/// store served when it was called: a store switch landing while
/// the door waits (the switch holds the same op lock) must not let
/// a branch-scoped editor mutate the LAN config now serving a
/// branch outside their assignment.
#[tokio::test]
async fn lan_mutation_regates_against_served_store_after_op_lock_wait() {
    use std::future::Future as _;
    use std::task::{Context, Poll, Wake};

    struct NoopWaker;
    impl Wake for NoopWaker {
        fn wake(self: Arc<Self>) {}
    }

    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    // branch-token is scoped to store-1, which is served initially.
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(update_config_door(
        &state,
        "branch-token",
        false,
        None,
        3199,
        None,
        None,
    ));
    let waker = std::task::Waker::from(Arc::new(NoopWaker));
    assert!(
        matches!(
            door.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Pending
        ),
        "door did not wait on the op lock"
    );
    // The store switch lands while the door waits: store-b is now
    // the served store, outside branch-token's assignment.
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "store-b").unwrap();
    }
    drop(op);
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "mutation gated against the pre-switch store landed on store-b: {result:?}"
    );
    // Nothing persisted: the refused save's port never landed.
    let status = status_door(&state, "editor-token").await.unwrap();
    assert_eq!(status.store_id, "store-b");
    assert_eq!(status.port, 3100, "refused save persisted its port");
}

/// LAN status names the served store, so its read gate must judge
/// the store served when it reads, not when it was called: a store
/// switch landing while the status door waits on the op lock must
/// not let a branch-scoped reader learn the foreign branch now
/// served (the mutation doors already gate inside the lock).
#[tokio::test]
async fn lan_status_regates_against_served_store_after_op_lock_wait() {
    use std::future::Future as _;
    use std::task::{Context, Poll, Wake};

    struct NoopWaker;
    impl Wake for NoopWaker {
        fn wake(self: Arc<Self>) {}
    }

    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    // branch-token is scoped to store-1, which is served initially.
    let op = state.local_api_op.lock().await;
    let mut door = Box::pin(status_door(&state, "branch-token"));
    let waker = std::task::Waker::from(Arc::new(NoopWaker));
    assert!(
        matches!(
            door.as_mut().poll(&mut Context::from_waker(&waker)),
            Poll::Pending
        ),
        "status door did not wait on the op lock"
    );
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "store-b").unwrap();
    }
    drop(op);
    let result = door.await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "status gated against the pre-switch store read store-b: {result:?}"
    );
}

/// A stopped LAN enable is gated on the store it will serve (the
/// primary, when no selection is persisted), but the start
/// re-resolves that store when it acts: a primary reassignment
/// landing between gate and start (the locations door takes no
/// lifecycle op lock) must not let a branch-scoped editor expose
/// the foreign branch that became primary after their gate judged
/// their own — on the network listener, not just loopback. The
/// image-dir closure runs in exactly that gate-to-act gap, so it
/// flips the primary there.
#[tokio::test]
async fn stopped_lan_enable_refuses_when_primary_moves_after_gate() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping primary-move arm");
        return;
    };
    let (app, scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    // Control: primary is store-1, the branch editor's own branch,
    // so enabling the stopped LAN listener is legitimate.
    let images = scratch.path().join("images");
    let dir = {
        let images = images.clone();
        move || -> Result<PathBuf, AppError> { Ok(images) }
    };
    let status = update_config_door_with_image_dir(
        &state,
        "branch-token",
        true,
        Some(bind.clone()),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
        dir,
    )
    .await
    .unwrap();
    assert!(status.running, "{status:?}");
    assert_eq!(status.store_id, "store-1");
    update_config_door(
        &state,
        "branch-token",
        false,
        Some(bind.clone()),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();

    // Same enable, but the primary moves to store-b after the gate
    // judged store-1: the start must refuse whole, leaving LAN
    // stopped and the enabled intent off.
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(images)
    };
    let result = update_config_door_with_image_dir(
        &state,
        "branch-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
        flip_primary,
    )
    .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "stopped LAN enable gated on store-1 exposed the new primary store-b: {result:?}"
    );
    assert!(
        state.local_api_lan.lock().await.is_none(),
        "a refused enable must not leave a LAN listener running"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        !status.enabled && !status.running,
        "a refused enable must not persist the enabled intent: {status:?}"
    );
}

/// An enabled-but-stopped LAN rotation is gated on the store its
/// restart will serve (the primary, when no selection is
/// persisted), but the restart re-resolves that store when it
/// acts: a primary reassignment landing between gate and restart
/// (the locations door takes no lifecycle op lock) must not let a
/// branch-scoped editor rotate the certificate and expose the
/// foreign branch that became primary after their gate judged
/// their own — the stopped-enable twin, on the rotation door.
/// The image-dir closure runs in exactly that gate-to-act gap,
/// so it flips the primary there.
#[tokio::test]
async fn enabled_but_stopped_rotation_refuses_when_primary_moves_after_gate() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping rotate primary-move arm");
        return;
    };
    let (app, scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    update_config_door(
        &state,
        "branch-token",
        true,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();
    {
        let _op = state.local_api_op.lock().await;
        stop_lan(&state, false).await;
    }
    // Control: primary is store-1, the branch editor's own branch,
    // so rotating the enabled-but-stopped LAN is legitimate and
    // the restart serves store-1.
    let images = scratch.path().join("images");
    let dir = {
        let images = images.clone();
        move || -> Result<PathBuf, AppError> { Ok(images) }
    };
    let status = rotate_identity_door_with_image_dir(&state, "branch-token", dir)
        .await
        .unwrap();
    assert!(status.running, "{status:?}");
    assert_eq!(status.store_id, "store-1");
    let fingerprint = status.fingerprint.clone();
    {
        let _op = state.local_api_op.lock().await;
        stop_lan(&state, false).await;
    }

    // Same rotation, but the primary moves to store-b after the
    // gate judged store-1: the door must refuse whole, leaving
    // LAN stopped and the certificate unrotated.
    let db = state.db.clone();
    let flip_primary = move || -> Result<PathBuf, AppError> {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
        Ok(images)
    };
    let result = rotate_identity_door_with_image_dir(&state, "branch-token", flip_primary).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "rotation gated on store-1 exposed the new primary store-b: {result:?}"
    );
    assert!(
        state.local_api_lan.lock().await.is_none(),
        "a refused rotation must not leave a LAN listener running"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert!(
        status.enabled && !status.running,
        "a refused rotation keeps the enabled intent, stopped: {status:?}"
    );
    assert_eq!(
        status.fingerprint, fingerprint,
        "a refused rotation must not rotate the certificate"
    );
}

/// The non-exposing LAN save (disable / saving a disabled config)
/// is gated on the store the listener serves or will serve next
/// (the primary, when no selection is persisted), but only the
/// exposing transitions re-judged it: a stopped disable persisted
/// bind/port/discovery intent and returned a status naming
/// whichever branch was primary when it finished. A primary
/// reassignment landing between gate and act (the locations door
/// takes no lifecycle op lock) must refuse whole, before the
/// intent persists — the loopback disable twin. Disabling a
/// listener still serving the authorized store stays legitimate
/// after the primary moves, but its returned status is bound to
/// that store instead of naming the foreign branch now primary.
/// The image-dir closure runs in exactly that gate-to-act gap, so
/// it flips the primary there.
#[tokio::test]
async fn lan_disable_refuses_or_binds_status_when_primary_moves_after_gate() {
    let (app, scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    let images = scratch.path().join("images");
    let dir = {
        let images = images.clone();
        move || -> Result<PathBuf, AppError> { Ok(images) }
    };

    // Control: primary is store-1, the branch editor's own branch,
    // so a stopped disable save is legitimate.
    let status = update_config_door_with_image_dir(
        &state,
        "branch-token",
        false,
        None,
        3199,
        None,
        None,
        dir,
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
    assert_eq!(status.store_id, "store-1");
    assert_eq!(status.port, 3199);

    // Same save, but the primary moves to store-b after the gate
    // judged store-1: refuse whole, persisted port untouched.
    let db = state.db.clone();
    let flip_primary = {
        let images = images.clone();
        move || -> Result<PathBuf, AppError> {
            std::thread::spawn(move || {
                let conn = db.blocking_lock();
                conn.execute_batch(
                    "UPDATE locations SET is_primary = 0;
                     UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
                )
                .unwrap();
            })
            .join()
            .unwrap();
            Ok(images)
        }
    };
    let result = update_config_door_with_image_dir(
        &state,
        "branch-token",
        false,
        None,
        3200,
        None,
        None,
        flip_primary,
    )
    .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "stopped LAN disable gated on store-1 persisted for the new primary store-b: {result:?}"
    );
    let status = status_door(&state, "editor-token").await.unwrap();
    assert_eq!(status.store_id, "store-b");
    assert_eq!(
        status.port, 3199,
        "a refused disable must not persist the new port"
    );

    // Running arm: restore store-1 as primary, enable on the
    // branch editor's own branch, then move the primary while the
    // listener still serves store-1. Disabling that listener is
    // legitimate — the gate judges the store actually served —
    // but the returned snapshot must stay bound to store-1, not
    // name the foreign branch that became primary.
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping running-disable arm");
        return;
    };
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-1';",
        )
        .unwrap();
    }
    let status = update_config_door(
        &state,
        "branch-token",
        true,
        Some(bind.clone()),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();
    assert!(status.running, "{status:?}");
    assert_eq!(status.store_id, "store-1");
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let status = update_config_door(
        &state,
        "branch-token",
        false,
        Some(bind),
        port,
        None,
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
    assert_eq!(
        status.store_id, "store-1",
        "disable of the store-1 listener named the foreign primary in its status"
    );
    // A later status read re-judges from scratch: an unscoped
    // reader sees the new primary the bound snapshot withheld.
    let status = status_door(&state, "editor-token").await.unwrap();
    assert_eq!(status.store_id, "store-b");
}

/// After-gate seam closure flipping the primary to store-b, the
/// reassignment that takes no lifecycle op lock.
fn flip_primary_to_store_b(state: &AppState) -> impl FnOnce() {
    let db = state.db.clone();
    move || {
        std::thread::spawn(move || {
            let conn = db.blocking_lock();
            conn.execute_batch(
                "UPDATE locations SET is_primary = 0;
                 UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
            )
            .unwrap();
        })
        .join()
        .unwrap();
    }
}

/// LAN status is gated on the served store (the primary, when no
/// selection is persisted and nothing runs), but the snapshot
/// re-resolves that store when it is built: a primary
/// reassignment landing between gate and snapshot must not let a
/// branch-scoped reader learn the foreign branch now served —
/// its id beside the persisted bind/port and fingerprint. The
/// read persists nothing, so it refuses whole rather than
/// returning a bound snapshot; a later read re-judges.
#[tokio::test]
async fn lan_status_refuses_when_primary_moves_after_gate() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    // Control: primary is store-1, the branch reader's own branch.
    let status = status_door(&state, "branch-token").await.unwrap();
    assert_eq!(status.store_id, "store-1");

    let result =
        status_door_with_after_gate(&state, "branch-token", flip_primary_to_store_b(&state)).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "status gated on store-1 named the new primary store-b: {result:?}"
    );
    // A later read re-judges from scratch: an unscoped reader
    // sees the new primary the refused read withheld.
    let status = status_door(&state, "editor-token").await.unwrap();
    assert_eq!(status.store_id, "store-b");
}

/// Certificate export is gated on the served store (the primary,
/// when no selection is persisted and nothing runs), but the
/// door discarded that judgement: a primary reassignment landing
/// between gate and act let a branch-scoped editor generate the
/// pairing identity for — and audit the generation into — the
/// foreign branch that became primary, or export the existing
/// identity while that branch is the one served. The door must
/// refuse whole before generating or disclosing anything.
#[tokio::test]
async fn lan_export_cert_refuses_when_primary_moves_after_gate() {
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    // A stored bind makes generation possible; the branch editor
    // saving it while store-1 is primary is legitimate.
    update_config_door(
        &state,
        "branch-token",
        false,
        Some("192.168.1.50".into()),
        3100,
        None,
        Some(LanTierAccess::NoAccess),
    )
    .await
    .unwrap();

    // Primary moves after the gate judged store-1: refuse whole,
    // and no identity is generated for the foreign branch.
    let result =
        export_cert_door_with_after_gate(&state, "branch-token", flip_primary_to_store_b(&state))
            .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "export gated on store-1 acted for the new primary store-b: {result:?}"
    );
    {
        let db = state.db.lock().await;
        assert!(
            local_api::tls_identity::peek_identity(&db)
                .unwrap()
                .is_none(),
            "a refused export generated the pairing identity"
        );
    }

    // Control: store-1 primary again, the same export generates
    // and audits into the authorized store.
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-1';",
        )
        .unwrap();
    }
    let cert = export_cert_door(&state, "branch-token").await.unwrap();
    assert!(cert.cert_pem.contains("BEGIN CERTIFICATE"));
    let kinds = audit_kinds(&state, "store-1", "cert_generated").await;
    assert!(
        kinds.iter().any(|d| d.contains("cert_generated")),
        "cert_generated row missing from the authorized store: {kinds:?}"
    );

    // Existing-identity arm: the primary moves after the gate
    // again, and the already-generated identity is not disclosed
    // to the holder the gate judged on the previous branch.
    let result =
        export_cert_door_with_after_gate(&state, "branch-token", flip_primary_to_store_b(&state))
            .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "export gated on store-1 disclosed the identity while store-b is served: {result:?}"
    );
    let again = export_cert_door(&state, "editor-token").await.unwrap();
    assert_eq!(again.fingerprint_sha256, cert.fingerprint_sha256);
}

/// The `discovery_toggled` audit is the last unbound security
/// emit on the LAN doors: `persist_lan` re-resolved the served
/// store instead of naming the store the save's gate judged.
/// Disabling a listener still serving the authorized store stays
/// legitimate after the primary moves (the gate judges the store
/// actually served, and the returned status is bound), but the
/// toggle audit must land in that store — not in the foreign
/// branch that became primary, whose trail would claim a
/// discovery change its operators never made while the acting
/// branch's trail shows nothing.
#[tokio::test]
async fn discovery_toggle_audit_binds_to_authorized_store() {
    let Some((bind, port)) = assigned_bind_and_port() else {
        eprintln!("no assigned private interface; skipping discovery-audit arm");
        return;
    };
    let (app, _scratch) = lan_app().await;
    let state = app.state::<crate::state::AppState>();
    {
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "local_api.store_id", "").unwrap();
    }
    // Listener serving store-1, discovery off.
    let status = update_config_door(
        &state,
        "branch-token",
        true,
        Some(bind.clone()),
        port,
        Some(false),
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();
    assert!(status.running && !status.discovery_enabled, "{status:?}");
    assert_eq!(status.store_id, "store-1");
    // Settle the handle sink's lan_enabled row first: two audit
    // writers racing one store DB can lose a row to a snapshot
    // busy error, which is the best-effort emit's known limit,
    // not what this test judges.
    let kinds = audit_kinds(&state, "store-1", "lan_enabled").await;
    assert!(
        kinds.iter().any(|d| d.contains("lan_enabled")),
        "lan_enabled row missing: {kinds:?}"
    );

    // Primary moves to store-b while the listener still serves
    // store-1; the branch editor disables their own listener and
    // toggles discovery intent on in the same save (LAN off, so
    // nothing advertises).
    {
        let db = state.db.lock().await;
        db.execute_batch(
            "UPDATE locations SET is_primary = 0;
             UPDATE locations SET is_primary = 1 WHERE id = 'store-b';",
        )
        .unwrap();
    }
    let status = update_config_door(
        &state,
        "branch-token",
        false,
        Some(bind),
        port,
        Some(true),
        Some(LanTierAccess::ReadWrite),
    )
    .await
    .unwrap();
    assert!(!status.enabled && !status.running, "{status:?}");
    assert!(status.discovery_enabled, "{status:?}");
    assert_eq!(status.store_id, "store-1");

    let kinds = audit_kinds(&state, "store-1", "discovery_toggled").await;
    assert!(
        kinds.iter().any(|d| d.contains("discovery_toggled")),
        "discovery_toggled row missing from the authorized store: {kinds:?}"
    );
    // The emit flushes before the door returns, so a row in the
    // foreign branch would already be visible here.
    let foreign = {
        let (conn, _path) =
            local_api::open_api_store_connection(&state.db_manager, "store-b").unwrap();
        let conn = conn.lock().await;
        let mut stmt = conn
            .prepare(
                "SELECT details FROM audit_log WHERE action = 'local_api.lan_security' ORDER BY rowid",
            )
            .unwrap();
        let rows: Vec<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        rows
    };
    assert!(
        !foreign.iter().any(|d| d.contains("discovery_toggled")),
        "discovery_toggled audited into the foreign primary: {foreign:?}"
    );
}

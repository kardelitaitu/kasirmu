use std::time::{SystemTime, UNIX_EPOCH};

use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::session::SessionContext;

use crate::commands::picker_ticket;

use super::*;

use crate::commands::testing::{assert_refused_by_the_seeded_row, seeded_row_reaches_a_paid_tier};

// ── Session-mint authorization gate (audit-open-findings residual) ───────────
//
// Parity with the desktop client: `create_session` must fail closed
// when the caller claims an identity it has not authenticated. The
// gate matrix itself (forged role, unknown user, tier, tampered
// signature, DTO shapes) is pinned once in the bridge suite now that
// every body is a shim; this file keeps the tablet legs: store-DB
// replication, the ADR-58 revocation refusals, the debug_upgrade
// policy, and the L194 org suite. The
// gate itself is `kasirmu_core::Store::verify_instance_access` (shared with
// the desktop client); these tests pin the command-level behavior on
// the tablet too.

use kasirmu_core::migrations;
use tauri::Manager as _;

/// Seed the built-in roles plus one owner user in the GLOBAL identity DB.
fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// Sign a picker ticket valid under the AppState::for_test secret
/// (`b"test-picker-ticket-secret"`), bound to `user_id` — the same mint
/// staff_login performs. create_session's H-3 gate (restored in Phase 3.3
/// T5) verifies this ticket before any session is minted.
fn test_ticket(user_id: &str) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    picker_ticket::sign_picker_ticket(b"test-picker-ticket-secret", user_id, now + 300)
}

#[tokio::test]
async fn staff_login_mints_verifiable_picker_ticket() {
    // audit-open-findings (parity with the desktop client): the picker ticket
    // returned by a successful login must verify against the process
    // secret and bind the authenticated user.
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    let state = app.state::<AppState>();
    assert_eq!(
        picker_ticket::verify_picker_ticket(
            &state.picker_ticket_secret,
            &result.picker_ticket,
            now
        )
        .as_deref(),
        Some("user-owner"),
        "login must mint a ticket bound to the authenticated user"
    );
}

#[tokio::test]
async fn staff_login_returns_granted_permission_keys() {
    // Parity with the desktop client: the session carries the role's
    // granted keys verbatim (Owner's preset grants the global `"*"`
    // wildcard) so UI gates can mirror the backend registry.
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();

    assert_eq!(
        result.session.permissions,
        vec!["*".to_string()],
        "owner login must carry the role's granted keys (global wildcard)"
    );
}

#[tokio::test]
async fn create_session_replicates_the_user_into_the_store_db() {
    // MEASURED on the tablet 2026-10-07 (walk-diag): staff_login authenticates
    // against the GLOBAL identity DB, but scoped commands authorize the user
    // in the STORE DB that `open_store(&session.store_id)` opens — and a
    // store DB created by provisioning has an EMPTY users table. Every
    // `require_permission_for_user` then failed with
    // `PermissionDenied("user not found")` (currencies, exchange rates...).
    // The session mint must uphold the invariant: the session user exists in
    // the store DB it binds to.
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = create_session(
        CreateSessionArgs {
            user_id: "user-owner".into(),
            picker_ticket: test_ticket("user-owner"),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .expect("owner session must mint");

    let _ = result;
    // The invariant the tablet broke: the store DB now authorizes the
    // session user for a settings read — the exact gate
    // `list_currencies_scoped` failed on the device.
    let store_conn = app
        .state::<AppState>()
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let store = Store::new(&guard);
    store
        .require_permission("user-owner", kasirmu_core::permissions::SETTINGS_READ)
        .expect("the session user must be authorized in the store DB after mint");
}

#[tokio::test]
async fn create_session_allows_real_owner() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = create_session(
        CreateSessionArgs {
            user_id: "user-owner".into(),
            picker_ticket: test_ticket("user-owner"),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(result.context.role_id, "role-owner");
    assert_eq!(result.context.user_id, "user-owner");
    let state = app.state::<AppState>();
    assert_eq!(state.session_store.read().unwrap().len(), 1);
}

#[tokio::test]
async fn create_session_denies_a_revoked_device() {
    // ADR #58 section 2.4a.2, tablet leg: the cached device-revocation
    // verdict (written only by check_license_status from a server
    // response) must refuse a new session on this shell too. The
    // tablet-native body never read it, so a revoked tablet kept
    // minting sessions; the bridge twin has always refused.
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "true")
        .expect("seed the cached revocation verdict");
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = create_session(
        CreateSessionArgs {
            user_id: "user-owner".into(),
            picker_ticket: test_ticket("user-owner"),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await;

    match result.expect_err("a revoked device must not open a session") {
        AppError::Invalid(msg) => assert!(
            msg.contains("revoked"),
            "error must name the revocation, got: {msg}"
        ),
        other => panic!("expected AppError::Invalid, got {other:?}"),
    }
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        0,
        "no session token may be minted for a revoked device"
    );
}

#[tokio::test]
async fn create_session_denies_a_revoked_tenant() {
    // ADR #58 section 2.5, tablet leg: a revoked tenant gets no new
    // session on any terminal. The row signature covers signed_payload
    // only, never status, so rewriting status keeps the row loadable
    // and isolates the lifecycle gate.
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    conn.execute(
        "UPDATE tenant_subscription SET status = 'revoked' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = create_session(
        CreateSessionArgs {
            user_id: "user-owner".into(),
            picker_ticket: test_ticket("user-owner"),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await;

    match result.expect_err("a revoked tenant must not open a session") {
        AppError::Invalid(msg) => assert!(
            msg.contains("revoked"),
            "error must name the revocation, got: {msg}"
        ),
        other => panic!("expected AppError::Invalid, got {other:?}"),
    }
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        0,
        "no session token may be minted for a revoked tenant"
    );
}

// ── Basic security events on the auth paths (todo-global-saas-2.md P1) ─
//
// Pins that staff_login and destroy_session actually WRITE audit rows. The
// core recorder has its own suite in kasirmu-core; what matters here is the
// wiring and the tablet half of the per-client divergence: the tablet passes
// debug_upgrade: false, so unlike the desktop it records NOTHING on a Free
// row even in a debug build.

/// Move the seeded subscription onto another tier. The signature covers
/// `signed_payload` only, never `tier_key`, so this keeps the row loaded and
/// changes only the projected tier.
fn set_tier(conn: &rusqlite::Connection, tier_key: &str) {
    // ADR #56 §2.6 moved the baseline out of the migration chain, so a `fresh_db()` has NO
    // tenant_subscription row and this UPDATE would silently stamp nothing — leaving the
    // fixture testing "no subscription" while its name says pro / premium / free.
    if kasirmu_core::subscription::TenantSubscription::load(conn, "default")
        .unwrap()
        .is_none()
    {
        kasirmu_core::migrations::seed_provisioned_baseline(conn);
    }
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = ?1 WHERE tenant_id = 'default'",
        [tier_key],
    )
    .unwrap();
}

/// A global DB with built-in roles, one PIN-able owner, and an optional tier.
fn login_app(tier_key: Option<&str>) -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    if let Some(tier) = tier_key {
        set_tier(&conn, tier);
    }
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// Every audit row in the global DB.
async fn audit_rows(
    app: &tauri::App<tauri::test::MockRuntime>,
) -> Vec<(String, String, String, String, String)> {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    let mut stmt = db
        .prepare(
            "SELECT user_id, action, outcome, COALESCE(target_id,''), COALESCE(details,'{}')
             FROM audit_log ORDER BY created_at ASC",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

#[tokio::test]
async fn staff_login_records_a_success_event_for_a_paid_tier() {
    let app = login_app(Some("pro"));
    let result = staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: Some("tablet-2".into()),
        },
        app.state(),
    )
    .await
    .unwrap();

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "one login event, got {rows:?}");
    let (user_id, action, outcome, target_id, details) = &rows[0];
    assert_eq!(user_id, "user-owner");
    assert_eq!(action, "login", "the value auditCatalog.ts already labels");
    assert_eq!(outcome, "success");
    assert_eq!(target_id, "user-owner");
    // L3: the tablet's id is a claim the server has not registered, so the
    // bridge issues its own and records THAT one; the claim is never adopted.
    assert_ne!(
        result.device_id, "tablet-2",
        "the claim must not be adopted"
    );
    assert!(
        details.contains(&result.device_id),
        "the server-issued device id is what gets recorded: {details}"
    );
    assert!(
        !details.contains("tablet-2"),
        "an unregistered claim must not reach the audit row: {details}"
    );
    assert!(
        !details.contains("1234"),
        "the PIN must never reach the table"
    );
}

#[tokio::test]
async fn staff_login_records_a_failure_event_with_its_classifier() {
    let app = login_app(Some("pro"));
    let err = staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "9999".into(),
            device_id: None,
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("invalid username or PIN"),
        "the client still gets the uniform message, got {err}"
    );

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1);
    let (_, action, outcome, .., details) = &rows[0];
    assert_eq!(action, "login.failed");
    assert_eq!(outcome, "failure");
    assert!(
        details.contains("wrong_pin"),
        "classifier recorded: {details}"
    );
}

#[tokio::test]
async fn free_tier_records_nothing_even_in_a_debug_build() {
    // The per-client divergence, pinned from the tablet side. The desktop
    // promotes its own active Free row in debug builds; the tablet must not
    // mirror it (dfbc41b2), so a Free tenant writes no security events here
    // in ANY build profile. If the tablet helper ever starts passing
    // debug_upgrade: true, this test goes red in dev where it is green today.
    let app = login_app(Some("free"));
    staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(
        audit_rows(&app).await.len(),
        0,
        "the tablet never promotes Free, so nothing is recorded"
    );
}

#[tokio::test]
async fn destroy_session_records_a_logout_for_a_paid_tier() {
    let app = login_app(Some("premium"));
    {
        let state = app.state::<AppState>();
        state.session_store.write().unwrap().insert(
            "tok-1".into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "tablet-1".into(),
                "default".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    destroy_session(app.state(), "tok-1".into()).await.unwrap();

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "one logout event, got {rows:?}");
    let (user_id, action, outcome, _, details) = &rows[0];
    assert_eq!(action, "logout");
    assert_eq!(outcome, "success", "a logout is not a failure");
    assert_eq!(user_id, "user-owner");
    assert!(details.contains("tablet-1"), "terminal recorded: {details}");
}

#[tokio::test]
async fn destroy_session_with_an_unknown_token_records_nothing() {
    // A replayed or already-evicted logout must not manufacture phantom
    // events — and it must still return Ok, exactly as it did before this
    // wiring.
    let app = login_app(Some("premium"));
    destroy_session(app.state(), "never-issued".into())
        .await
        .unwrap();
    assert!(audit_rows(&app).await.is_empty());
}

#[tokio::test]
async fn an_unreadable_subscription_row_still_records_on_the_tablet() {
    // Fail-open arm, reached from the client rather than the core suite: a
    // tenant that corrupts its own subscription row must not be able to turn
    // the security trail off. The tablet's debug_upgrade: false is irrelevant
    // here — the gate keys on `loaded`, not on the promotion.
    let app = login_app(Some("premium"));
    {
        let state = app.state::<AppState>();
        let db = state.db.lock().await;
        db.execute(
            "UPDATE tenant_subscription SET signature = 'not-a-signature' WHERE tenant_id = 'default'",
            [],
        )
        .unwrap();
    }
    staff_login(
        StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(audit_rows(&app).await.len(), 1, "the trail stays on");
}
// ── SaaS-3 L194: multi-Organization switching — isolation suite (tablet) ─
//
// Tablet mirror of the desktop L194 isolation suite. The tablet create_session
// trusts args.user_id directly (no picker ticket), but the fail-closed org gate
// and switch_organization are identical in authority: old token dead before new
// session (invalidate-then-mint), authority re-derived from the assignment, no
// credential carryover, enumerated-list-only, integrity re-check on switch.

use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode};

/// Seed a legal entity owned by `tenant_id` with the given id and name.
fn seed_legal_entity(conn: &rusqlite::Connection, tenant_id: &str, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO legal_entities (id, tenant_id, name, legal_name, status)
         VALUES (?1, ?2, ?3, ?4, 'active')",
        rusqlite::params![id, tenant_id, name, name],
    )
    .unwrap();
}

/// Override a user's assignment: None -> Organization-wide; Some(org_id) ->
/// single LegalEntity scope covering only that org.
fn set_user_assignment(
    conn: &rusqlite::Connection,
    user_id: &str,
    role_id: &str,
    org_id: Option<&str>,
) {
    let store = Store::new(conn);
    let spec = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: match org_id {
            Some(_) => ScopeType::LegalEntity,
            None => ScopeType::Organization,
        },
        scope_id: org_id.map(|s| s.to_string()),
    };
    store.set_assignment(user_id, role_id, &spec).unwrap();
}

/// Build an app with an owner (role-owner) scoped by `org_scope`. Returns the
/// app and the real uuid user_id (tablet create_session consumes it directly).
fn l194_app_with(
    conn: rusqlite::Connection,
    org_scope: Option<&str>,
) -> (tauri::App<tauri::test::MockRuntime>, String) {
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    let user = store
        .create_user("alice", &hash, "Alice", "role-owner")
        .unwrap();
    let user_id = user.id.clone();
    set_user_assignment(&conn, &user_id, "role-owner", org_scope);
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, user_id)
}

#[tokio::test]
async fn l194_list_organizations_device_local_only() {
    let conn = migrations::fresh_db();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, _uid) = l194_app_with(conn, None);

    let orgs = list_organizations(app.state()).await.unwrap();
    let ids: Vec<&String> = orgs.iter().map(|o| &o.id).collect();
    assert!(
        ids.iter().any(|i| *i == "org-a"),
        "org-a must surface: {ids:?}"
    );
    assert!(
        ids.iter().any(|i| *i == "org-b"),
        "org-b must surface: {ids:?}"
    );
    assert!(
        !ids.iter().any(|i| i.starts_with("other:")),
        "no foreign-tenant entity may surface: {ids:?}"
    );
    assert!(orgs.iter().any(|o| o.name == "Alpha Co"));
    assert!(orgs.iter().any(|o| o.name == "Bravo Co"));
}

#[tokio::test]
async fn l194_list_organizations_excludes_other_tenant() {
    let conn = migrations::fresh_db();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "other", "org-x", "Cross-Tenant");
    let (app, _uid) = l194_app_with(conn, None);

    let orgs = list_organizations(app.state()).await.unwrap();
    let ids: Vec<&String> = orgs.iter().map(|o| &o.id).collect();
    assert!(
        ids.iter().any(|i| *i == "org-a"),
        "device-tenant entity must surface"
    );
    assert!(
        !ids.iter().any(|i| *i == "org-x"),
        "cross-tenant entity must not surface"
    );
    assert!(
        !ids.iter().any(|i| i.starts_with("other:")),
        "no foreign-tenant entity may surface"
    );
}

#[tokio::test]
async fn l194_create_session_org_wide_user_gets_label() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let result = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: Some("org-a".into()),
        },
        app.state(),
    )
    .await
    .unwrap();

    assert_eq!(result.context.org_label.as_deref(), Some("Alpha Co"));
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        1
    );
}

#[tokio::test]
async fn l194_create_session_org_denied_without_assignment_coverage() {
    let conn = migrations::fresh_db();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, uid) = l194_app_with(conn, Some("org-a"));

    let result = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: Some("org-b".into()),
        },
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "org-b is outside the user's assignment — must be refused"
    );
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        0,
        "no session token may be created without assignment coverage"
    );
}

#[tokio::test]
async fn l194_switch_organization_old_token_dead() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token.clone();
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_ok(),
        "old token live before switch"
    );

    let switched = switch_organization(
        old_token.clone(),
        "org-a".into(),
        "1234".into(),
        app.state(),
    )
    .await
    .unwrap();
    let new_token = switched.session_token.clone();

    assert_eq!(switched.context.org_label.as_deref(), Some("Alpha Co"));
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_err(),
        "old token must be dead after switch"
    );
    assert!(
        app.state::<AppState>().resolve_session(&new_token).is_ok(),
        "new token must be live after switch"
    );
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        1
    );
}

#[tokio::test]
async fn l194_switch_organization_records_an_org_switch_event() {
    // todo-global-saas-3.md L227 follow-up: a successful organization
    // switch is a session-lifecycle security event — the operator
    // re-authenticated in full and re-scoped their data authority. The
    // row names the actor in user_id and the TARGET ORG in target_id,
    // so an investigator can answer "who entered which org" without
    // parsing the details blob.
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    // A paid tier: the tablet records on paid tiers only (its helper passes
    // debug_upgrade=false, so a Free row would be skipped, not recorded).
    set_tier(&conn, "premium");
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await;
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&login, "premium");
        return;
    }
    let login = login.unwrap();

    switch_organization(
        login.session_token.clone(),
        "org-a".into(),
        "1234".into(),
        app.state(),
    )
    .await
    .unwrap();

    let rows = audit_rows(&app).await;
    let hit = rows
        .iter()
        .find(|(_, action, ..)| {
            *action == kasirmu_core::db::audit_security::SECURITY_ACTION_ORG_SWITCH
        })
        .expect("a successful switch must record an org.switch row");
    let (user_id, action, outcome, target_id, _details) = hit;
    assert_eq!(
        action,
        &kasirmu_core::db::audit_security::SECURITY_ACTION_ORG_SWITCH
    );
    assert_eq!(outcome, &"success");
    assert_eq!(user_id, &uid, "the row names the operator who switched");
    assert_eq!(target_id, &"org-a", "target_id carries the org entered");
}

#[tokio::test]
async fn l194_switch_organization_wrong_pin_keeps_old_token() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(
        old_token.clone(),
        "org-a".into(),
        "0000".into(),
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "wrong PIN must not switch"
    );
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_ok(),
        "old session must survive a failed switch"
    );
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        1
    );
}

#[tokio::test]
async fn l194_switch_organization_enumerated_list_only() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(
        old_token.clone(),
        "org-z".into(),
        "1234".into(),
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "org not in device-local enumerated set must be refused"
    );
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_ok(),
        "old session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_requires_assignment_coverage() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, uid) = l194_app_with(conn, Some("org-a"));

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(
        old_token.clone(),
        "org-b".into(),
        "1234".into(),
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "switch to an uncovered org must be refused"
    );
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_ok(),
        "old session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_no_grant_carryover() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(login.context.org_label, None, "login session had no org");
    let old_token = login.session_token.clone();

    let switched = switch_organization(old_token, "org-a".into(), "1234".into(), app.state())
        .await
        .unwrap();

    assert_eq!(
        switched.context.org_label.as_deref(),
        Some("Alpha Co"),
        "new session org_label is computed from the assignment, not copied"
    );
}

#[tokio::test]
async fn l194_switch_organization_rejects_tampered_db() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token.clone();

    {
        let app_state = app.state::<AppState>();
        let db = app_state.db.lock().await;
        db.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id, created_at, updated_at)
             VALUES ('evil-uuid', 'evil', 'hash', 'Evil', 'role-owner', 'evil', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }

    let result = switch_organization(
        old_token.clone(),
        "org-a".into(),
        "1234".into(),
        app.state(),
    )
    .await;

    assert!(
        result.is_err(),
        "switch must refuse when tenant integrity is violated"
    );
    assert!(
        app.state::<AppState>().resolve_session(&old_token).is_ok(),
        "live session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_happy_path_returns_label_and_token() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();

    let switched = switch_organization(
        login.session_token.clone(),
        "org-a".into(),
        "1234".into(),
        app.state(),
    )
    .await
    .unwrap();

    assert!(!switched.session_token.is_empty());
    assert_eq!(switched.context.org_label.as_deref(), Some("Alpha Co"));
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        1
    );
    assert!(
        app.state::<AppState>()
            .session_store
            .read()
            .unwrap()
            .contains_key(&switched.session_token)
    );
}

#[tokio::test]
async fn create_session_rejects_forged_picker_ticket() {
    // H-3 regression (Phase 3.3 T5): the tablet DTO silently dropped the
    // picker_ticket the UI always sends, so this shell minted sessions
    // with NO ticket verification while the desktop/bridge twin failed
    // closed. A ticket signed for a DIFFERENT user must not mint a
    // session for user-owner — identity binding, not just signature
    // validity — and the denial must be uniform (no oracle).
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let forged = CreateSessionArgs {
        user_id: "user-owner".into(),
        role_id: "role-owner".into(),
        store_id: "default".into(),
        instance_id: "default-restaurant-pos".into(),
        type_key: "restaurant-pos".into(),
        terminal_id: "terminal-1".into(),
        // valid signature, WRONG bound identity
        picker_ticket: test_ticket("user-somebody-else"),
        org_id: None,
    };
    let result = create_session(forged, app.state()).await;
    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "a ticket bound to another user must not mint a session"
    );
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        0,
        "no session token may be created on a mismatched ticket"
    );

    // And a garbage ticket is denied the same uniform way.
    let garbage = CreateSessionArgs {
        user_id: "user-owner".into(),
        role_id: "role-owner".into(),
        store_id: "default".into(),
        instance_id: "default-restaurant-pos".into(),
        type_key: "restaurant-pos".into(),
        terminal_id: "terminal-1".into(),
        picker_ticket: "not-a-ticket".into(),
        org_id: None,
    };
    let result = create_session(garbage, app.state()).await;
    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "a garbage ticket must be denied"
    );
}

#[test]
fn create_session_args_require_the_ui_wire_picker_ticket() {
    // The wire contract pin: the UI (ui/src/api/staff.ts) declares
    // picker_ticket mandatory and always sends it. The DTO must accept
    // the snake_case wire, and a payload WITHOUT the ticket must fail —
    // this is the regression shape that let the field vanish silently.
    let json = r#"{"user_id":"u","role_id":"r","store_id":"s","instance_id":"i","type_key":"t","terminal_id":"x","picker_ticket":"tk","org_id":null}"#;
    let args: CreateSessionArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.picker_ticket, "tk");

    let missing = r#"{"user_id":"u","role_id":"r","store_id":"s","instance_id":"i","type_key":"t","terminal_id":"x","org_id":null}"#;
    let err = serde_json::from_str::<CreateSessionArgs>(missing).unwrap_err();
    assert!(
        err.to_string().contains("picker_ticket"),
        "absent ticket must fail loudly, got: {err}"
    );
}

/// The `debug_upgrade` flag is a PER-CLIENT policy, and the two shells answer it
/// differently on purpose.
///
/// `crates/kasirmu-core/src/db/audit_security.rs:59-63` says so in the shared store's own doc
/// ("desktop's dev Free->Premium promotion records in a debug build ... and tablet passes
/// `false` so it never mirrors the desktop divergence"). The values are therefore not drift
/// to be fixed -- which matters because everything else in this shell is being consolidated,
/// and a reader arriving with that mandate would collapse the two in one line and silently
/// change what a dev tablet writes into the security trail. So the asymmetry is pinned as
/// text on all three legs: the tablet call, the bridge call, and the store doc that gives
/// the difference a reason. Move any one and this fails with an instruction, not a mystery.
///
/// What this does NOT pin, stated because the gap is real: the runtime EFFECT of the flag.
/// That needs a validly-signed Active Free subscription row, and the only fixture that mints
/// one lives behind the bridge's private `#[cfg(test)] mod testing`
/// (`crates/kasirmu-bridge/src/lib.rs:153`), unreachable from this crate. The effect is pinned
/// there, by `staff_login_on_free_records_only_because_a_debug_build_promotes_it`. If the
/// bridge ever exports that fixture, the assertion this one stands in for is "a verified Free
/// tenant records nothing on the tablet path and one row on the desktop path, in a debug
/// build" -- and not in release, where an unverifiable row fails open and both record.
#[test]
fn the_debug_upgrade_policy_is_per_client_by_design() {
    let here = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |rel: &str| {
        std::fs::read_to_string(here.join(rel)).unwrap_or_else(|e| {
            panic!(
                "cannot read {rel}: {e} -- the file moved, so this pin \
                                        would be grading nothing"
            )
        })
    };

    let tablet = read("src/state.rs");
    let desktop = read("../desktop-tauri/src/commands/authz.rs");
    let bridge = read("../../crates/kasirmu-bridge/src/auth.rs");
    let store = read("../../crates/kasirmu-core/src/db/audit_security.rs");

    assert!(
        tablet.contains("debug_upgrade: false"),
        "the tablet's recorder no longer passes debug_upgrade: false. If the policies are \
         genuinely being merged, change crates/kasirmu-core/src/db/audit_security.rs's per-client \
         paragraph and T5-3 in .agents/reviews/done-todo-refactor-oz-pos-app-agents-3.md in the same pass -- \
         flipping one call site is not a decision about the other"
    );
    assert!(
        !tablet.contains("debug_upgrade: true"),
        "the tablet now passes both values, so this shell no longer has the single definition \
         its own doc comment claims (auth.rs: `pub(crate)` so staff shares one statement)"
    );
    assert!(
        desktop.contains("debug_upgrade: true")
            && bridge.contains("store.record_security_event(event, debug_upgrade)"),
        "the bridge -- the desktop's implementation -- no longer passes debug_upgrade: true, \
         so the desktop half of the per-client policy moved and the store doc is stale"
    );
    assert!(
        store.contains("tablet passes `false`"),
        "the divergence is no longer documented in the shared code that declares it. Two \
         call sites whose values differ and whose reason is written nowhere is the exact \
         state this test exists to make impossible"
    );
}

// ── Characterization pins before mobile auth deletion (slices 0-5) ────────
//
// These pin the tablet command behaviour that the bridge delegation must
// preserve verbatim: uniform pre-auth, keepalive refusal, impersonation
// fail-closed doors. Written against the tablet-native bodies first.

#[tokio::test]
async fn pin_check_username_uniform_for_known_and_unknown() {
    let app = login_app(None);
    for name in ["owner", "no-such-user"] {
        let result = staff_check_username(
            CheckUsernameArgs {
                username: name.into(),
            },
            app.state(),
        )
        .await
        .unwrap();
        assert!(result.proceed, "uniform proceed for {name}");
    }
    let err = staff_check_username(
        CheckUsernameArgs {
            username: "  ".into(),
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(_)),
        "empty username refused as Invalid, got {err:?}"
    );
}

#[tokio::test]
async fn pin_session_keepalive_refuses_unknown_and_keeps_valid() {
    let app = login_app(None);
    let err = session_keepalive(app.state(), "never-issued".into())
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::InvalidSession),
        "unknown token refused as InvalidSession, got {err:?}"
    );
    {
        let state = app.state::<AppState>();
        state.session_store.write().unwrap().insert(
            "tok-live".into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "tablet-1".into(),
                "default".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    session_keepalive(app.state(), "tok-live".into())
        .await
        .unwrap();
    assert!(
        app.state::<AppState>().resolve_session("tok-live").is_ok(),
        "keepalive leaves the session live"
    );
}

#[tokio::test]
async fn pin_impersonate_fail_closed_doors() {
    let app = login_app(None);
    // Dead operator token.
    let err = impersonate_user_scoped("never-issued".into(), "user-owner".into(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(err, AppError::InvalidSession),
        "dead operator token refused, got {err:?}"
    );
    // Live owner session: empty target and unknown target both refuse,
    // and neither mints a session.
    {
        let state = app.state::<AppState>();
        state.session_store.write().unwrap().insert(
            "tok-op".into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "tablet-1".into(),
                "default".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    for target in ["  ", "no-such-user"] {
        let err = impersonate_user_scoped("tok-op".into(), target.into(), app.state())
            .await
            .unwrap_err();
        assert!(
            matches!(err, AppError::Invalid(_)),
            "target {target:?} refused as Invalid, got {err:?}"
        );
    }
    assert_eq!(
        app.state::<AppState>().session_store.read().unwrap().len(),
        1,
        "refused impersonation mints nothing"
    );
}

#[tokio::test]
async fn auth_command_reads_and_session_lifecycle_cover_the_tablet_shims() {
    let app = login_app(None);
    let users = has_users(app.state()).await.expect("has users");
    assert!(users.has_users, "the seeded owner account is visible");

    let state = app.state::<AppState>();
    state.session_store.write().unwrap().insert(
        "tok-auth".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "tablet-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    drop(state);

    assert!(
        verify_pin(app.state(), "tok-auth".into(), "1234".into())
            .await
            .expect("verify owner PIN")
    );
    assert!(
        !verify_pin(app.state(), "tok-auth".into(), "0000".into())
            .await
            .expect("verify wrong PIN")
    );
    destroy_session(app.state(), "tok-auth".into())
        .await
        .expect("destroy session");
    destroy_session(app.state(), "tok-auth".into())
        .await
        .expect("destroy is idempotent for an already-removed session");
}

// ── Own-session remainder audit (2026-12-29): destroy / keepalive / switch ──
//
// All three doors are keyed only by the caller's own token (switch adds the
// target org + PIN re-authentication, assignment-checked in the bridge), so
// no renderer-supplied user id can aim them at another session. The pins
// below prove the isolation half at the tablet door; the deactivated-switch
// pin is the bug this audit found: switch_organization re-authenticated the
// PIN but never re-checked is_active, so a deactivated account holding a
// live token could mint a fresh session (resetting the resolve-time
// account-revalidation window) instead of being refused like staff_login.

#[tokio::test]
async fn switch_organization_refuses_a_deactivated_account() {
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let login = create_session(
        CreateSessionArgs {
            user_id: uid.clone(),
            picker_ticket: test_ticket(uid.as_str()),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_id: None,
        },
        app.state(),
    )
    .await
    .unwrap();
    let old_token = login.session_token;

    // Deactivate AFTER the session was minted: the token is still in the
    // store, the PIN is still correct, the assignment still covers org-a.
    {
        let state = app.state::<AppState>();
        let db = state.db.lock().await;
        db.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1",
            rusqlite::params![uid],
        )
        .unwrap();
    }

    let result = switch_organization(
        old_token.clone(),
        "org-a".into(),
        "1234".into(),
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::Invalid(_))),
        "a deactivated account must not mint a switched session, got {result:?}"
    );
    let state = app.state::<AppState>();
    let store = state.session_store.read().unwrap();
    assert_eq!(store.len(), 1, "refused switch mints nothing");
    assert!(
        store.contains_key(&old_token),
        "refused switch keeps the old token for resolve-time revalidation to evict"
    );
}

#[tokio::test]
async fn destroy_and_keepalive_touch_only_the_named_session() {
    let app = login_app(None);
    {
        let state = app.state::<AppState>();
        let mut store = state.session_store.write().unwrap();
        for (token, user) in [("tok-a", "user-owner"), ("tok-b", "user-owner")] {
            store.insert(
                token.into(),
                SessionContext::new(
                    user.into(),
                    "role-owner".into(),
                    "tablet-1".into(),
                    "default".into(),
                    "instance-1".into(),
                    "pos".into(),
                    Some(4_102_444_800),
                    0,
                ),
            );
        }
    }

    // Keepalive on tok-a refreshes tok-a only: tok-b's expiry is untouched.
    session_keepalive(app.state(), "tok-a".into())
        .await
        .unwrap();
    {
        let state = app.state::<AppState>();
        let store = state.session_store.read().unwrap();
        assert_eq!(
            store["tok-b"].expires_at,
            Some(4_102_444_800),
            "keepalive must not extend a peer session"
        );
        assert_ne!(
            store["tok-a"].expires_at,
            Some(4_102_444_800),
            "keepalive refreshed the named session"
        );
    }

    // Destroying tok-a (twice: replay is idempotent) leaves tok-b live.
    destroy_session(app.state(), "tok-a".into()).await.unwrap();
    destroy_session(app.state(), "tok-a".into()).await.unwrap();
    let state = app.state::<AppState>();
    let store = state.session_store.read().unwrap();
    assert!(!store.contains_key("tok-a"), "named session destroyed");
    assert!(store.contains_key("tok-b"), "peer session survives destroy");
}

#[tokio::test]
async fn refresh_picker_ticket_wrapper_rejects_an_unknown_session() {
    let app = login_app(None);
    let result = refresh_picker_ticket("ghost-picker-token".into(), app.state()).await;
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

//! Table-driven refusal matrix for [`BridgeCtx`] session/permission gates.
//!
//! Mounted at the foot of `ctx.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` reaches the private gate mapper as well as the public
//! session/scope helpers. Every row asserts the exact `BridgeError` variant
//! the UI branches on — a denial that arrives as a generic core error is a
//! failure here, not a pass.
use super::*;
use crate::testing::TestBridge;

const STAMP: &str = "2026-07-31T00:00:00.000Z";

fn session(
    user: &str,
    role: &str,
    store: &str,
    type_key: &str,
    expires_at: Option<i64>,
) -> SessionContext {
    SessionContext::new(
        user.into(),
        role.into(),
        "terminal-1".into(),
        store.into(),
        "instance-1".into(),
        type_key.into(),
        expires_at,
        0,
    )
}

fn insert_user(conn: &Connection, id: &str, role: &str, is_active: i64) {
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, ?3, ?4, ?4)",
        rusqlite::params![id, role, is_active, STAMP],
    )
    .unwrap();
}

/// Bridge with default roles seeded and one user per `(user, role, active)` row.
fn bridge_with_users(rows: &[(&str, &str, i64)]) -> TestBridge {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    for (user, role, active) in rows {
        insert_user(&conn, user, role, *active);
    }
    TestBridge::new().with_conn(conn)
}

fn assert_denied(result: Result<(), BridgeError>, case: &str) {
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "{case}: expected PermissionDenied, got {result:?}"
    );
}

#[test]
fn session_expiry_matrix_refuses_and_evicts_only_expired() {
    // (case, expires_at, resolves)
    let cases: &[(&str, Option<i64>, bool)] = &[
        ("no expiry (dev mode)", None, true),
        ("far future", Some(i64::MAX), true),
        ("epoch", Some(0), false),
        ("long past", Some(1), false),
    ];
    for (i, (case, expires_at, resolves)) in cases.iter().enumerate() {
        let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
        let token = format!("expiry-token-{i}");
        bridge.sessions().write().unwrap().insert(
            token.clone(),
            session("user-owner", "role-owner", "store-a", "pos", *expires_at),
        );
        let result = bridge.ctx().resolve_session(&token);
        if *resolves {
            assert!(result.is_ok(), "{case}: expected resolve, got {result:?}");
            assert!(
                bridge.sessions().read().unwrap().contains_key(&token),
                "{case}"
            );
        } else {
            assert!(
                matches!(result, Err(BridgeError::InvalidSession)),
                "{case}: expected InvalidSession, got {result:?}"
            );
            assert!(
                !bridge.sessions().read().unwrap().contains_key(&token),
                "{case}: expired session must be evicted"
            );
            // Evicted means the next lookup is the unknown-token refusal.
            assert!(matches!(
                bridge.ctx().resolve_session(&token),
                Err(BridgeError::InvalidSession)
            ));
        }
    }
}

#[test]
fn unknown_and_empty_tokens_refuse_as_invalid_session() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    for token in ["", "no-such-token", "user-owner"] {
        assert!(
            matches!(
                bridge.ctx().resolve_session(token),
                Err(BridgeError::InvalidSession)
            ),
            "token {token:?} must not resolve"
        );
    }
}

#[tokio::test]
async fn permission_denial_matrix_per_role() {
    // (role, settings:edit, staff:delete) against the seeded presets:
    // owner is "*", admin deliberately lacks staff:delete, auditor is
    // read-only, staff is checkout-only, custom grants nothing.
    let cases: &[(&str, bool, bool)] = &[
        ("role-owner", true, true),
        ("role-admin", true, false),
        ("role-manager", true, false),
        ("role-auditor", false, false),
        ("role-staff", false, false),
        ("role-custom", false, false),
    ];
    let rows: Vec<(String, &str, i64)> = cases
        .iter()
        .map(|(role, ..)| (format!("user-{role}"), *role, 1))
        .collect();
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    for (user, role, active) in &rows {
        insert_user(&conn, user, role, *active);
    }
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();
    for (role, settings_edit, staff_delete) in cases {
        let s = session(&format!("user-{role}"), role, "store-a", "pos", None);
        for (permission, allowed) in [
            ("settings:edit", settings_edit),
            ("staff:delete", staff_delete),
        ] {
            let result = ctx.require_session_permission(&s, permission).await;
            if *allowed {
                assert!(
                    result.is_ok(),
                    "{role} + {permission}: expected allow, got {result:?}"
                );
            } else {
                assert_denied(result, &format!("{role} + {permission}"));
            }
        }
    }
}

#[tokio::test]
async fn gate_refuses_unknown_permission_missing_and_inactive_users() {
    let bridge = bridge_with_users(&[
        ("user-owner", "role-owner", 1),
        ("user-inactive", "role-owner", 0),
    ]);
    let ctx = bridge.ctx();
    // Unregistered key denies even the "*" owner grant (deny-by-default).
    let owner = session("user-owner", "role-owner", "store-a", "pos", None);
    for permission in [
        "settings:edit:everything",
        "",
        "SETTINGS:EDIT",
        "settings.edit",
    ] {
        assert_denied(
            ctx.require_session_permission(&owner, permission).await,
            &format!("owner + unregistered {permission:?}"),
        );
    }
    // Session naming a user with no row, and an inactive user, both deny —
    // never an internal error the UI cannot branch on.
    for user in ["user-ghost", "user-inactive"] {
        let s = session(user, "role-owner", "store-a", "pos", None);
        assert_denied(
            ctx.require_session_permission(&s, "settings:edit").await,
            user,
        );
    }
}

#[tokio::test]
async fn scope_mismatch_matrix_denies_cross_store_and_workspace() {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    insert_user(&conn, "user-manager", "role-manager", 1);
    // Scoped assignment: branch list = store-a only, workspace list = pos only.
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A'), ('store-b', 'Store B');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-manager', 'role-manager', 'scoped', 'list', 'list', 'location', 'store-a');
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES ('user-manager', 'store-a');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-manager', 'retail-pos');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();

    // (case, session store, session workspace, allowed)
    let cases: &[(&str, &str, &str, bool)] = &[
        ("own store + workspace", "store-a", "retail-pos", true),
        (
            "other store (tenant mismatch)",
            "store-b",
            "retail-pos",
            false,
        ),
        ("own store, other workspace", "store-a", "kds", false),
        ("other store + workspace", "store-b", "kds", false),
        ("empty store", "", "retail-pos", false),
    ];
    for (case, store, workspace, allowed) in cases {
        let s = session("user-manager", "role-manager", store, workspace, None);
        let result = ctx.require_session_permission(&s, "settings:edit").await;
        if *allowed {
            assert!(result.is_ok(), "{case}: expected allow, got {result:?}");
        } else {
            assert_denied(result, case);
        }
    }

    // Hierarchical resource axis: location assignment covers only its own
    // location; sibling, entity and organization resources deny (downward
    // inheritance only).
    let s = session(
        "user-manager",
        "role-manager",
        "store-a",
        "retail-pos",
        None,
    );
    let resource_cases: &[(ScopeType, &str, bool)] = &[
        (ScopeType::Location, "store-a", true),
        (ScopeType::Location, "store-b", false),
        (ScopeType::LegalEntity, "store-a", false),
        (ScopeType::Organization, "store-a", false),
    ];
    for (scope_type, scope_id, allowed) in resource_cases {
        let result = ctx
            .require_permission_for_session_resource(&s, "settings:edit", *scope_type, scope_id)
            .await;
        if *allowed {
            assert!(
                result.is_ok(),
                "{scope_type:?}/{scope_id}: expected allow, got {result:?}"
            );
        } else {
            assert_denied(result, &format!("{scope_type:?}/{scope_id}"));
        }
    }
}

#[test]
fn gate_error_mapping_matrix_preserves_denial_variant() {
    // Denial keeps its own variant and message verbatim.
    match map_gate_error(kasirmu_core::CoreError::PermissionDenied("nope".into())) {
        BridgeError::PermissionDenied(message) => assert_eq!(message, "nope"),
        other => panic!("denial must map to PermissionDenied, got {other:?}"),
    }
    // Every non-denial keeps its typed sub-kind under Core — collapsing one
    // into PermissionDenied (or vice versa) breaks UI branching.
    let cases: Vec<(kasirmu_core::CoreError, kasirmu_core::CoreErrorKind)> = vec![
        (
            kasirmu_core::CoreError::NotFound {
                entity: "user",
                id: "u1".into(),
            },
            kasirmu_core::CoreErrorKind::NotFound,
        ),
        (
            kasirmu_core::CoreError::Validation {
                field: "name",
                message: "blank".into(),
            },
            kasirmu_core::CoreErrorKind::Validation,
        ),
        (
            kasirmu_core::CoreError::Db(rusqlite::Error::QueryReturnedNoRows),
            kasirmu_core::CoreErrorKind::Db,
        ),
    ];
    for (error, kind) in cases {
        match map_gate_error(error) {
            BridgeError::Core { sub_kind, .. } => {
                assert_eq!(
                    std::mem::discriminant(&sub_kind),
                    std::mem::discriminant(&kind)
                );
            }
            other => panic!("non-denial must map to Core, got {other:?}"),
        }
    }
}

// ── Slice 16: ctx doors the matrices above do not reach ─────────────────────
//
// resolve_scope's restaurant-POS routing (bound / unbound / unknown / busy /
// unreadable binding, unsafe store id), the poisoned session lock, the
// revalidation fail-open arms, a token re-pointed at a different user, the
// direct (non-session) permission doors with `None` scope axes, the
// organization / legal-entity / legacy resource doors, and the EventSink /
// Store / terminal-id helpers. Every assertion is on the variant or the
// observable identity (which store connection came back), never on a log line.

/// Restores the thread-local revalidation window even on panic (the sibling
/// revalidation module's guard is private to it).
struct WindowGuard16(Option<Duration>);

impl Drop for WindowGuard16 {
    fn drop(&mut self) {
        set_revalidation_window_for_test(self.0);
    }
}

/// Owner bridge whose session sits in `store-a` but carries
/// `restaurant_pos_id = resto-1`; `terminal_sql` seeds (or breaks) the
/// global `terminals` binding the routing reads.
fn resto_bridge(terminal_sql: Option<&str>) -> TestBridge {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    insert_user(&conn, "user-owner", "role-owner", 1);
    // bound_location_id is an FK into locations: both stores must exist as
    // location rows before a terminal can bind to either.
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A'), ('store-b', 'Store B');",
    )
    .unwrap();
    if let Some(sql) = terminal_sql {
        conn.execute_batch(sql).unwrap();
    }
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "resto-token".into(),
        SessionContext::new_with_restaurant_pos(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
            Some("resto-1".into()),
        ),
    );
    bridge
}

/// The returned connection must BE the manager's cached connection for
/// `store_id` — identity, not merely an openable database.
fn assert_conn_is_store(
    bridge: &TestBridge,
    conn: &Arc<std::sync::Mutex<Connection>>,
    store_id: &str,
    case: &str,
) {
    let expected = bridge.db_manager().open_store(store_id).unwrap();
    assert!(
        Arc::ptr_eq(conn, &expected),
        "{case}: expected the {store_id} store connection"
    );
}

#[test]
fn resolve_scope_restaurant_binding_selects_bound_store() {
    let bridge = resto_bridge(Some(
        "INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('resto-1', 'Resto', 'dev-1', 'store-b');",
    ));
    let (session, conn) = bridge.ctx().resolve_scope("resto-token").unwrap();
    // Routing changes the DATABASE, not the session's own store identity.
    assert_eq!(session.store_id, "store-a");
    assert_conn_is_store(&bridge, &conn, "store-b", "bound restaurant POS");
    // The wrapper door routes identically.
    let conn = bridge.ctx().resolve_store("resto-token").unwrap();
    assert_conn_is_store(&bridge, &conn, "store-b", "resolve_store wrapper");
}

#[test]
fn resolve_scope_restaurant_binding_falls_back_to_session_store() {
    // (case, terminal seed): every lookup failure degrades to the session's
    // own store instead of failing the command — unknown terminal, a
    // terminal with no binding, and a binding column that cannot be read.
    let cases: &[(&str, Option<&str>)] = &[
        ("unknown terminal", None),
        (
            "terminal without binding",
            Some(
                "INSERT INTO terminals (id, name, device_id)
                 VALUES ('resto-1', 'Resto', 'dev-1');",
            ),
        ),
        (
            "binding column unreadable",
            Some("ALTER TABLE terminals RENAME COLUMN bound_location_id TO bound_gone;"),
        ),
    ];
    for (case, seed) in cases {
        let bridge = resto_bridge(*seed);
        let (session, conn) = bridge
            .ctx()
            .resolve_scope("resto-token")
            .unwrap_or_else(|e| panic!("{case}: fallback must resolve, got {e:?}"));
        assert_eq!(session.store_id, "store-a", "{case}");
        assert_conn_is_store(&bridge, &conn, "store-a", case);
    }
}

#[tokio::test]
async fn resolve_scope_restaurant_binding_busy_global_db_falls_back() {
    // A contended identity DB must degrade to the session store, never
    // panic (the try_lock contract) and never fail the command.
    let bridge = resto_bridge(Some(
        "INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('resto-1', 'Resto', 'dev-1', 'store-b');",
    ));
    let ctx = bridge.ctx();
    // First resolve stamps the revalidation window, so the busy resolve
    // below reaches the binding lookup rather than the account re-read.
    assert!(ctx.resolve_session("resto-token").is_ok());
    let _held = ctx.lock_global().await;
    let (_session, conn) = ctx
        .resolve_scope("resto-token")
        .expect("busy global DB must fall back, not fail");
    assert_conn_is_store(&bridge, &conn, "store-a", "busy global DB");
}

#[test]
fn resolve_scope_and_store_refuse_unknown_token_and_unsafe_store() {
    let bridge = resto_bridge(None);
    for result in [
        bridge.ctx().resolve_scope("no-such-token").map(|_| ()),
        bridge.ctx().resolve_store("no-such-token").map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(BridgeError::InvalidSession)),
            "unknown token must refuse as InvalidSession, got {result:?}"
        );
    }

    // A session store id that can never name a database file is an
    // Internal fault at open time — not a silently created traversal path.
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    bridge.sessions().write().unwrap().insert(
        "evil-token".into(),
        session("user-owner", "role-owner", "../evil", "pos", None),
    );
    assert!(
        matches!(
            bridge.ctx().resolve_scope("evil-token"),
            Err(BridgeError::Internal(_))
        ),
        "unsafe store id must surface as Internal"
    );

    // Same refusal when the unsafe id arrives via the restaurant binding.
    let bridge = resto_bridge(Some(
        "INSERT INTO locations (id, name) VALUES ('../evil', 'Evil');
         INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('resto-1', 'Resto', 'dev-1', '../evil');",
    ));
    assert!(
        matches!(
            bridge.ctx().resolve_scope("resto-token"),
            Err(BridgeError::Internal(_))
        ),
        "unsafe bound store id must surface as Internal"
    );
}

#[test]
fn poisoned_session_store_refuses_as_internal_not_invalid_session() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    bridge.sessions().write().unwrap().insert(
        "owner-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let sessions = bridge.sessions();
    let poisoner = std::thread::spawn(move || {
        let _guard = sessions.write().unwrap();
        panic!("poison the session map for the test");
    });
    assert!(poisoner.join().is_err());
    // A poisoned lock is a fault the UI must not read as "log in again".
    assert!(
        matches!(
            bridge.ctx().resolve_session("owner-token"),
            Err(BridgeError::Internal(_))
        ),
        "poisoned session store must refuse as Internal"
    );
    assert!(
        matches!(
            bridge.ctx().resolve_scope("owner-token"),
            Err(BridgeError::Internal(_))
        ),
        "resolve_scope must propagate the poison fault"
    );
}

#[tokio::test]
async fn revalidation_busy_db_fails_open_without_consuming_the_window() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    bridge.sessions().write().unwrap().insert(
        "owner-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let ctx = bridge.ctx();
    let _guard = WindowGuard16(set_revalidation_window_for_test(Some(Duration::from_secs(
        60,
    ))));
    assert!(ctx.resolve_session("owner-token").is_ok());

    // Deactivate the account, then age the cache entry past the window so
    // the next resolve WOULD re-read and revoke — if it could read.
    {
        let db = ctx.lock_global().await;
        db.execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
            .unwrap();
    }
    let key = (ctx.db_identity(), "owner-token".to_string());
    let aged = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .expect("monotonic clock is at least an hour old in any test run");
    ACCOUNT_REVALIDATION
        .lock()
        .unwrap()
        .insert(key, ("user-owner".into(), aged, Arc::downgrade(ctx.db)));

    // Busy identity DB: fail OPEN (no mass logout on a hiccup)…
    let held = ctx.lock_global().await;
    assert!(
        ctx.resolve_session("owner-token").is_ok(),
        "a busy identity DB must not revoke the session"
    );
    drop(held); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    // …and the skipped check did not refresh the window, so the very next
    // resolve re-reads, sees the deactivated account, and revokes.
    assert!(
        matches!(
            ctx.resolve_session("owner-token"),
            Err(BridgeError::InvalidSession)
        ),
        "the deferred revalidation must still revoke once the DB is free"
    );
}

#[tokio::test]
async fn revalidation_unreadable_users_table_fails_open_then_revokes() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    bridge.sessions().write().unwrap().insert(
        "owner-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let ctx = bridge.ctx();
    let _guard = WindowGuard16(set_revalidation_window_for_test(Some(Duration::ZERO)));
    assert!(ctx.resolve_session("owner-token").is_ok());

    // The re-read itself errors: fail open, session retained.
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE users RENAME COLUMN is_active TO is_active_gone;")
            .unwrap();
    }
    assert!(
        ctx.resolve_session("owner-token").is_ok(),
        "a failing revalidation read must leave the session in place"
    );
    assert!(
        bridge
            .sessions()
            .read()
            .unwrap()
            .contains_key("owner-token")
    );

    // Once readable again the backstop works: deactivated means revoked.
    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "ALTER TABLE users RENAME COLUMN is_active_gone TO is_active;
             UPDATE users SET is_active = 0 WHERE id = 'user-owner';",
        )
        .unwrap();
    }
    assert!(matches!(
        ctx.resolve_session("owner-token"),
        Err(BridgeError::InvalidSession)
    ));
}

#[test]
fn token_repointed_at_another_user_is_revalidated_immediately() {
    // Inside the window a token normally skips the re-read — but only for
    // the SAME user it was stamped for. Re-pointing the token at a ghost
    // must re-read at once, not inherit the owner's window.
    let bridge = bridge_with_users(&[
        ("user-owner", "role-owner", 1),
        ("user-staff", "role-staff", 1),
    ]);
    let ctx = bridge.ctx();
    let _guard = WindowGuard16(set_revalidation_window_for_test(Some(Duration::from_secs(
        3600,
    ))));
    bridge.sessions().write().unwrap().insert(
        "shared-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    assert_eq!(
        ctx.resolve_session("shared-token").unwrap().user_id,
        "user-owner"
    );

    // Re-pointed at another LIVE user: resolves as that user.
    bridge.sessions().write().unwrap().insert(
        "shared-token".into(),
        session("user-staff", "role-staff", "store-a", "pos", None),
    );
    assert_eq!(
        ctx.resolve_session("shared-token").unwrap().user_id,
        "user-staff"
    );

    // Re-pointed at a user with no live row: revoked despite the window.
    bridge.sessions().write().unwrap().insert(
        "shared-token".into(),
        session("user-ghost", "role-owner", "store-a", "pos", None),
    );
    assert!(matches!(
        ctx.resolve_session("shared-token"),
        Err(BridgeError::InvalidSession)
    ));
    assert!(
        !bridge
            .sessions()
            .read()
            .unwrap()
            .contains_key("shared-token")
    );
}

#[tokio::test]
async fn direct_permission_doors_and_none_scope_axes() {
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    insert_user(&conn, "user-owner", "role-owner", 1);
    insert_user(&conn, "user-staff", "role-staff", 1);
    insert_user(&conn, "user-manager", "role-manager", 1);
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('store-a', 'Store A'), ('store-b', 'Store B');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-manager', 'role-manager', 'scoped', 'list', 'list', 'location', 'store-a');
         INSERT INTO assignment_branches (assignment_user_id, branch_id) VALUES ('user-manager', 'store-a');
         INSERT INTO assignment_workspaces (assignment_user_id, workspace_key) VALUES ('user-manager', 'retail-pos');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();
    let db = ctx.lock_global().await;
    let store = Store::new(&db);

    // The non-scope-aware door: role grant decides, ghost denies.
    assert!(
        ctx.require_permission_for_user(&store, "user-owner", "settings:edit")
            .is_ok()
    );
    assert_denied(
        ctx.require_permission_for_user(&store, "user-staff", "settings:edit"),
        "staff via direct door",
    );
    assert_denied(
        ctx.require_permission_for_user(&store, "user-ghost", "settings:edit"),
        "ghost via direct door",
    );
    // Direct door does not consult branch/workspace: the scoped manager
    // passes here even though the scoped door below refuses other scopes.
    assert!(
        ctx.require_permission_for_user(&store, "user-manager", "settings:edit")
            .is_ok()
    );

    // A `None` axis is NOT a wildcard for a scoped assignment: each axis
    // must be named and in scope, so any `None` denies fail-closed…
    let scoped_cases: &[(Option<&str>, Option<&str>, bool)] = &[
        (Some("store-a"), Some("retail-pos"), true),
        (Some("store-a"), None, false),
        (None, Some("retail-pos"), false),
        (None, None, false),
        (Some("store-b"), Some("retail-pos"), false),
    ];
    for (branch, workspace, allowed) in scoped_cases {
        let result = ctx.require_user_permission_scoped(
            &store,
            "user-manager",
            "settings:edit",
            *branch,
            *workspace,
        );
        if *allowed {
            assert!(result.is_ok(), "{branch:?}/{workspace:?}: expected allow");
        } else {
            assert_denied(result, &format!("manager {branch:?}/{workspace:?}"));
        }
    }
    // …while a legacy user with no assignment row is not scope-restricted
    // on either axis, `None` included.
    assert!(
        ctx.require_user_permission_scoped(&store, "user-owner", "settings:edit", None, None)
            .is_ok()
    );
}

#[tokio::test]
async fn resource_door_organization_legal_entity_and_legacy_coverage() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode};

    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    insert_user(&conn, "user-org", "role-manager", 1);
    insert_user(&conn, "user-entity", "role-manager", 1);
    insert_user(&conn, "user-legacy", "role-manager", 1);
    insert_user(&conn, "user-legacy-staff", "role-staff", 1);
    conn.execute_batch(
        "INSERT INTO legal_entities (id, tenant_id, name) VALUES
            ('ent-1', 'default', 'Entity One'),
            ('ent-2', 'default', 'Entity Two');
         INSERT INTO locations (id, name, legal_entity_id) VALUES
            ('store-a', 'Store A', 'ent-1'),
            ('store-b', 'Store B', 'ent-2');",
    )
    .unwrap();
    let global_spec = |scope_type: ScopeType, scope_id: Option<&str>| AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type,
        scope_id: scope_id.map(str::to_string),
    };
    Store::new(&conn)
        .set_assignment(
            "user-org",
            "role-manager",
            &global_spec(ScopeType::Organization, None),
        )
        .unwrap();
    Store::new(&conn)
        .set_assignment(
            "user-entity",
            "role-manager",
            &global_spec(ScopeType::LegalEntity, Some("ent-1")),
        )
        .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let ctx = bridge.ctx();

    // (user, resource type, resource id, allowed)
    let cases: &[(&str, ScopeType, &str, bool)] = &[
        // Organization covers every kind, downward without limit.
        ("user-org", ScopeType::Location, "store-b", true),
        ("user-org", ScopeType::LegalEntity, "ent-2", true),
        ("user-org", ScopeType::Organization, "org-1", true),
        // Legal entity covers itself and its own locations only.
        ("user-entity", ScopeType::LegalEntity, "ent-1", true),
        ("user-entity", ScopeType::Location, "store-a", true),
        ("user-entity", ScopeType::Location, "store-b", false),
        ("user-entity", ScopeType::LegalEntity, "ent-2", false),
        ("user-entity", ScopeType::Organization, "ent-1", false),
        // Unknown location under an entity denies fail-closed.
        ("user-entity", ScopeType::Location, "store-ghost", false),
        // Legacy no-assignment users are not resource-restricted…
        ("user-legacy", ScopeType::Location, "store-b", true),
        ("user-legacy", ScopeType::Organization, "org-1", true),
    ];
    for (user, scope_type, scope_id, allowed) in cases {
        let s = session(user, "role-manager", "store-a", "retail-pos", None);
        let result = ctx
            .require_permission_for_session_resource(&s, "settings:edit", *scope_type, scope_id)
            .await;
        if *allowed {
            assert!(
                result.is_ok(),
                "{user} {scope_type:?}/{scope_id}: expected allow, got {result:?}"
            );
        } else {
            assert_denied(result, &format!("{user} {scope_type:?}/{scope_id}"));
        }
    }
    // …but the permission itself is still enforced for legacy users.
    let s = session("user-legacy-staff", "role-staff", "store-a", "pos", None);
    assert_denied(
        ctx.require_permission_for_session_resource(
            &s,
            "settings:edit",
            ScopeType::Location,
            "store-a",
        )
        .await,
        "legacy staff without the permission",
    );
}

#[derive(Default)]
struct RecordingSink16 {
    events: std::sync::Mutex<Vec<(&'static str, serde_json::Value)>>,
}

impl EventSink for RecordingSink16 {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.events.lock().unwrap().push((event, payload));
    }
}

#[derive(Default)]
struct UiOnlySink16 {
    ui_events: std::sync::Mutex<Vec<&'static str>>,
    plain_events: std::sync::Mutex<Vec<&'static str>>,
}

impl EventSink for UiOnlySink16 {
    fn emit(&self, event: &'static str, _payload: serde_json::Value) {
        self.plain_events.lock().unwrap().push(event);
    }

    fn emit_ui(&self, event: &'static str, _payload: serde_json::Value) {
        self.ui_events.lock().unwrap().push(event);
    }
}

#[test]
fn event_sink_emit_ui_defaults_to_emit_and_override_wins() {
    // Default: emit_ui forwards to emit with the payload intact — this is
    // the only emit_ui definition in the tree, so a sink that implements
    // just `emit` must still receive UI events.
    let sink = RecordingSink16::default();
    sink.emit_ui("ctx:probe", serde_json::json!({"n": 1}));
    let events = sink.events.lock().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].0, "ctx:probe");
    assert_eq!(events[0].1["n"], 1);
    drop(events); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Override: emit_ui reaches the override, not emit.
    let sink = UiOnlySink16::default();
    sink.emit_ui("ctx:ui", serde_json::Value::Null);
    sink.emit("ctx:plain", serde_json::Value::Null);
    assert_eq!(*sink.ui_events.lock().unwrap(), ["ctx:ui"]);
    assert_eq!(*sink.plain_events.lock().unwrap(), ["ctx:plain"]);

    // Through the context: headless default is no sink; an injected sink
    // is the one the context hands out.
    let bridge = TestBridge::new();
    assert!(bridge.ctx().emitter.is_none());
    let sink = Arc::new(RecordingSink16::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    bridge
        .ctx()
        .emitter
        .as_ref()
        .expect("injected sink")
        .emit_ui("ctx:via-ctx", serde_json::Value::Null);
    assert_eq!(sink.events.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn store_terminal_and_lock_helpers_carry_identity() {
    // Unregistered terminal resolves to None; a registered one round-trips.
    let bridge = TestBridge::new();
    assert_eq!(bridge.ctx().terminal_id().await, None);
    let bridge = TestBridge::new().with_terminal_id("term-9");
    let ctx = bridge.ctx();
    assert_eq!(ctx.terminal_id().await.as_deref(), Some("term-9"));

    // store() carries no terminal tag; store_with_tid carries exactly the
    // tag it was given (Some and None alike).
    let conn = crate::testing::temp_conn();
    assert_eq!(ctx.store(&conn).terminal_id(), None);
    assert_eq!(
        ctx.store_with_tid(&conn, Some("term-9".into()))
            .terminal_id(),
        Some("term-9")
    );
    assert_eq!(ctx.store_with_tid(&conn, None).terminal_id(), None);

    // The cache-aware store is a working Store over the given connection.
    ctx.store(&conn).seed_default_roles().unwrap();
    insert_user(&conn, "user-owner", "role-owner", 1);
    assert!(
        ctx.require_permission_for_user(&ctx.store(&conn), "user-owner", "settings:edit")
            .is_ok()
    );

    // lock_global guards the same identity DB across calls.
    {
        let db = ctx.lock_global().await;
        db.execute_batch("CREATE TABLE ctx_probe (v INTEGER); INSERT INTO ctx_probe VALUES (7);")
            .unwrap();
    }
    let db = ctx.lock_global().await;
    let v: i64 = db
        .query_row("SELECT v FROM ctx_probe", [], |row| row.get(0))
        .unwrap();
    assert_eq!(v, 7);
}

// ── Slice 30d: ctx doors the matrices do not reach ──────────────────
//
// publish_event's fire-and-forget contract under a failing and a
// panicking handler, the revalidation cache's pruning of stale/dead
// entries on a live re-read, the expired-session eviction clearing
// the revalidation stamp, and an empty restaurant-POS id degrading
// to the session store like every other unresolvable binding.

struct S30dFailingHandler {
    calls: Arc<std::sync::Mutex<Vec<String>>>,
}

impl foundation::contracts::EventHandler<kasirmu_core::events::SettingsUpdated>
    for S30dFailingHandler
{
    fn handle(
        &self,
        event: &kasirmu_core::events::SettingsUpdated,
    ) -> foundation::contracts::ModuleResult {
        self.calls.lock().unwrap().push(event.terminal_id.clone());
        Err(std::io::Error::other("s30d handler failure").into())
    }
}

struct S30dPanickingHandler;

impl foundation::contracts::EventHandler<kasirmu_core::events::SettingsUpdated>
    for S30dPanickingHandler
{
    fn handle(
        &self,
        _event: &kasirmu_core::events::SettingsUpdated,
    ) -> foundation::contracts::ModuleResult {
        panic!("s30d handler panic");
    }
}

struct S30dRecordingHandler {
    calls: Arc<std::sync::Mutex<Vec<Vec<String>>>>,
}

impl foundation::contracts::EventHandler<kasirmu_core::events::SettingsUpdated>
    for S30dRecordingHandler
{
    fn handle(
        &self,
        event: &kasirmu_core::events::SettingsUpdated,
    ) -> foundation::contracts::ModuleResult {
        self.calls.lock().unwrap().push(event.changed_keys.clone());
        Ok(())
    }
}

/// Publishing is fire-and-forget for the command: a handler that
/// errors and a handler that panics must neither fail the publish
/// nor starve the handlers registered after them, and the event
/// reaches every handler intact.
#[tokio::test]
async fn s30d_publish_event_swallows_handler_failure_and_panic() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    let failing_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recording_calls = Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let kernel = ctx.kernel.lock().await;
        let bus = kernel.event_bus();
        bus.subscribe(
            "settings.updated",
            Box::new(S30dFailingHandler {
                calls: failing_calls.clone(),
            }),
        );
        bus.subscribe("settings.updated", Box::new(S30dPanickingHandler));
        bus.subscribe(
            "settings.updated",
            Box::new(S30dRecordingHandler {
                calls: recording_calls.clone(),
            }),
        );
    }

    // Returns () — there is no error channel for a handler fault to
    // turn a committed write into a failed response through.
    ctx.publish_event(&kasirmu_core::events::SettingsUpdated {
        changed_keys: vec!["store.name".into()],
        terminal_id: "term-s30d".into(),
    })
    .await;

    assert_eq!(*failing_calls.lock().unwrap(), ["term-s30d"]);
    assert_eq!(
        *recording_calls.lock().unwrap(),
        [vec!["store.name".to_string()]],
        "handlers after a failing/panicking one still run, payload intact"
    );

    // A second publish still works: the panic did not poison the bus.
    ctx.publish_event(&kasirmu_core::events::SettingsUpdated {
        changed_keys: vec!["store.branch".into()],
        terminal_id: "term-s30d".into(),
    })
    .await;
    assert_eq!(recording_calls.lock().unwrap().len(), 2);
}

/// On a live re-read the revalidation cache prunes entries that are
/// stale or whose identity DB is gone, and keeps fresh ones — the
/// map is bounded by tokens actually being resolved, not by every
/// token ever seen. The window is set huge so this test's pruning
/// cannot evict a parallel test's fresh stamp (only entries older
/// than a day, or dead, are prunable under it).
#[test]
fn s30d_revalidation_prunes_stale_and_dead_entries_keeps_fresh() {
    let bridge = bridge_with_users(&[
        ("user-owner", "role-owner", 1),
        ("user-staff", "role-staff", 1),
    ]);
    let ctx = bridge.ctx();
    let _guard = WindowGuard16(set_revalidation_window_for_test(Some(Duration::from_secs(
        86_400,
    ))));
    bridge.sessions().write().unwrap().insert(
        "s30d-prune-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    assert!(ctx.resolve_session("s30d-prune-token").is_ok());

    let now = Instant::now();
    let stale_at = now
        .checked_sub(Duration::from_secs(90_000))
        .expect("monotonic clock is at least a day old in any test run");
    let dead_db: Arc<Mutex<Connection>> = Arc::new(Mutex::new(crate::testing::temp_conn()));
    let dead_weak = Arc::downgrade(&dead_db);
    let dead_id = Arc::as_ptr(&dead_db) as usize;
    drop(dead_db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let stale_key = (usize::MAX - 30, "s30d-stale".to_string());
    let dead_key = (dead_id, "s30d-dead".to_string());
    let fresh_key = (usize::MAX - 31, "s30d-fresh".to_string());
    {
        let mut cache = ACCOUNT_REVALIDATION
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        cache.insert(
            stale_key.clone(),
            ("user-owner".into(), stale_at, Arc::downgrade(ctx.db)),
        );
        cache.insert(dead_key.clone(), ("user-owner".into(), now, dead_weak));
        cache.insert(
            fresh_key.clone(),
            ("user-owner".into(), now, Arc::downgrade(ctx.db)),
        );
    }

    // Re-pointing the token at another live user forces the re-read
    // (and therefore the prune) despite the huge window.
    bridge.sessions().write().unwrap().insert(
        "s30d-prune-token".into(),
        session("user-staff", "role-staff", "store-a", "pos", None),
    );
    assert_eq!(
        ctx.resolve_session("s30d-prune-token").unwrap().user_id,
        "user-staff"
    );

    let mut cache = ACCOUNT_REVALIDATION
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    assert!(
        !cache.contains_key(&stale_key),
        "an entry not refreshed within the window is pruned"
    );
    assert!(
        !cache.contains_key(&dead_key),
        "an entry whose identity DB is gone is pruned"
    );
    assert!(
        cache.contains_key(&fresh_key),
        "a fresh entry for a live DB survives the prune"
    );
    // Do not leave the synthetic fresh entry behind for other tests.
    cache.remove(&fresh_key);
}

/// Expiring a session evicts its revalidation stamp with it: a later
/// session minted under the same token string must start a fresh
/// window, not inherit the dead session's stamp (which would let a
/// re-pointed token skip its first re-read).
#[test]
fn s30d_expired_session_eviction_clears_the_revalidation_stamp() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    let ctx = bridge.ctx();
    bridge.sessions().write().unwrap().insert(
        "s30d-expiry-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    assert!(ctx.resolve_session("s30d-expiry-token").is_ok());
    let key = (ctx.db_identity(), "s30d-expiry-token".to_string());
    assert!(
        ACCOUNT_REVALIDATION
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&key),
        "the first resolve stamps the window"
    );

    // Expire the session in place; the next resolve evicts it.
    {
        let sessions_arc = bridge.sessions();
        let mut sessions = sessions_arc.write().unwrap();
        sessions.get_mut("s30d-expiry-token").unwrap().expires_at = Some(1);
    }
    assert!(matches!(
        ctx.resolve_session("s30d-expiry-token"),
        Err(BridgeError::InvalidSession)
    ));
    assert!(
        !bridge
            .sessions()
            .read()
            .unwrap()
            .contains_key("s30d-expiry-token"),
        "the expired session is evicted"
    );
    assert!(
        !ACCOUNT_REVALIDATION
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&key),
        "the revalidation stamp is evicted with the session"
    );
}

/// An empty restaurant-POS id is an unresolvable binding like any
/// other: routing degrades to the session's own store instead of
/// failing the command or opening a store named "".
#[test]
fn s30d_empty_restaurant_pos_id_falls_back_to_session_store() {
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    bridge.sessions().write().unwrap().insert(
        "s30d-empty-resto".into(),
        SessionContext::new_with_restaurant_pos(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
            Some(String::new()),
        ),
    );
    let (session, conn) = bridge
        .ctx()
        .resolve_scope("s30d-empty-resto")
        .expect("empty restaurant POS id must fall back, not fail");
    assert_eq!(session.store_id, "store-a");
    assert_conn_is_store(&bridge, &conn, "store-a", "empty restaurant POS id");
}

// ── Slice 31c: ctx poison, tracing-field and publish-log doors ──────
//
// The slice-30 measurement left ten uncovered lines in ctx.rs: the
// poison-recovery arms of the revalidation cache lock (three sites),
// the expired-eviction write-lock poison arm, the revocation
// write-lock poison arm, the masked-token fields of four tracing
// events (never evaluated without a subscriber, so never proven
// masked), the expired-eviction closing arm, and the publish-failure
// warning (the bus itself never returns Err, so the warning had no
// drive). The seams are the three small helpers below; every
// assertion is on the observable outcome, never a log message.

/// Ordered field name/value pairs per captured event.
type CapturedEvents = Vec<Vec<(String, String)>>;

/// Thread-scoped capturing subscriber (same shape as data_tests):
/// records ordered field name/value pairs per event.
#[derive(Clone, Default)]
struct S31cCapture(Arc<std::sync::Mutex<CapturedEvents>>);

impl S31cCapture {
    fn token_fields(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .flat_map(|fields| fields.iter())
            .filter(|(name, _)| name == "token")
            .map(|(_, value)| value.clone())
            .collect()
    }
    fn error_fields(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .flat_map(|fields| fields.iter())
            .filter(|(name, _)| name == "error")
            .map(|(_, value)| value.clone())
            .collect()
    }
}

impl tracing::Subscriber for S31cCapture {
    fn enabled(&self, _m: &tracing::Metadata) -> bool {
        true
    }
    fn event(&self, ev: &tracing::Event) {
        struct V(Vec<(String, String)>);
        impl tracing::field::Visit for V {
            fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                self.0.push((f.name().to_string(), val.to_string()));
            }
            fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                self.0.push((f.name().to_string(), format!("{val:?}")));
            }
        }
        let mut v = V(Vec::new());
        ev.record(&mut v);
        self.0.lock().unwrap().push(v.0);
    }
    fn new_span(&self, _s: &tracing::span::Attributes) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record) {}
    fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
    fn enter(&self, _i: &tracing::span::Id) {}
    fn exit(&self, _i: &tracing::span::Id) {}
}

fn s31c_poison<T: Send + Sync + 'static>(lock: Arc<T>, hold: fn(&T)) {
    let poisoner = std::thread::spawn(move || {
        hold(&lock);
        panic!("s31c poison for the test");
    });
    assert!(poisoner.join().is_err());
}

/// A poisoned revalidation-cache lock must recover its value, not
/// wedge every later resolve: the cache is a revocation backstop,
/// and a panic elsewhere must not turn it into a mass logout. The
/// same recovery serves all three cache sites through one helper.
#[test]
fn s31c_poisoned_cache_lock_recovers_its_value() {
    let cache = Arc::new(StdMutex::new(vec!["stamp".to_string()]));
    // Panic while holding the guard: the mutex is poisoned, and
    // recovery must still yield the value.
    s31c_poison(cache.clone(), |m| {
        let _guard = m.lock().unwrap();
        std::panic::panic_any("s31c");
    });
    let mut guard = lock_poison_recovering(&cache);
    assert_eq!(guard.as_slice(), ["stamp"]);
    guard.push("recovered".to_string());
    drop(guard);
    assert_eq!(
        lock_poison_recovering(&cache).as_slice(),
        ["stamp", "recovered"]
    );
}

/// The expired-eviction write door: a poisoned session map refuses
/// as Internal (a fault), never as InvalidSession (log in again),
/// and the revocation door degrades to a logged no-op instead of
/// panicking or claiming the session was removed.
#[test]
fn s31c_poisoned_session_write_doors_refuse_and_degrade() {
    let sessions: Arc<RwLock<HashMap<String, SessionContext>>> =
        Arc::new(RwLock::new(HashMap::new()));
    sessions.write().unwrap().insert(
        "s31c-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    // Healthy doors first: write guard works, revoke removes once.
    assert!(
        write_sessions(&sessions)
            .unwrap()
            .contains_key("s31c-token")
    );
    assert!(revoke_session(&sessions, "s31c-token"));
    assert!(!revoke_session(&sessions, "s31c-token"));

    sessions.write().unwrap().insert(
        "s31c-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    s31c_poison(sessions.clone(), |m| {
        let _guard = m.write().unwrap();
        std::panic::panic_any("s31c");
    });
    assert!(
        matches!(
            write_sessions(&sessions),
            Err(BridgeError::Internal(m)) if m.contains("session store lock poisoned")
        ),
        "poisoned eviction write must refuse as Internal"
    );
    assert!(
        !revoke_session(&sessions, "s31c-token"),
        "poisoned revocation must not claim removal"
    );
}

/// Age a token's revalidation stamp past the window so the next
/// resolve re-reads the identity DB.
fn s31c_age_stamp(ctx: &BridgeCtx<'_>, token: &str) {
    let aged = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .expect("monotonic clock is at least an hour old in any test run");
    ACCOUNT_REVALIDATION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            (ctx.db_identity(), token.to_string()),
            ("user-owner".into(), aged, Arc::downgrade(ctx.db)),
        );
}

/// Every revalidation/expiry tracing event carries the MASKED token,
/// never the bearer credential: with a subscriber installed (the
/// only way the fields evaluate at all), the busy-DB deferral, the
/// unreadable-DB fail-open, the revocation and the expiry eviction
/// each log `...<tail>` and nothing longer.
#[test]
fn s31c_session_events_log_only_the_masked_token() {
    let _guard = WindowGuard16(set_revalidation_window_for_test(Some(Duration::from_secs(
        60,
    ))));

    // Busy identity DB: deferral fails open and logs masked.
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    let busy = "s31c-busy-token-aaaa1111";
    bridge.sessions().write().unwrap().insert(
        busy.into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let ctx = bridge.ctx();
    assert!(ctx.resolve_session(busy).is_ok());
    ctx.db
        .try_lock()
        .unwrap()
        .execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
        .unwrap();
    s31c_age_stamp(&ctx, busy);
    let capture = S31cCapture::default();
    {
        let _sub = tracing::subscriber::set_default(capture.clone());
        let _held = ctx.db.try_lock().unwrap();
        assert!(ctx.resolve_session(busy).is_ok(), "busy DB fails open");
    }
    assert_eq!(capture.token_fields(), ["...aaaa1111"]);

    // Unreadable users table: fail-open warning logs masked.
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    let unreadable = "s31c-unreadable-token-bbbb2222";
    bridge.sessions().write().unwrap().insert(
        unreadable.into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let ctx = bridge.ctx();
    assert!(ctx.resolve_session(unreadable).is_ok());
    ctx.db
        .try_lock()
        .unwrap()
        .execute_batch("ALTER TABLE users RENAME COLUMN is_active TO is_active_gone;")
        .unwrap();
    s31c_age_stamp(&ctx, unreadable);
    let capture = S31cCapture::default();
    {
        let _sub = tracing::subscriber::set_default(capture.clone());
        assert!(
            ctx.resolve_session(unreadable).is_ok(),
            "read fault fails open"
        );
    }
    assert_eq!(capture.token_fields(), ["...bbbb2222"]);

    // Deactivated account: revocation logs masked and evicts.
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    let revoked = "s31c-revoked-token-cccc3333";
    bridge.sessions().write().unwrap().insert(
        revoked.into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    let ctx = bridge.ctx();
    assert!(ctx.resolve_session(revoked).is_ok());
    ctx.db
        .try_lock()
        .unwrap()
        .execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
        .unwrap();
    s31c_age_stamp(&ctx, revoked);
    let capture = S31cCapture::default();
    {
        let _sub = tracing::subscriber::set_default(capture.clone());
        assert!(matches!(
            ctx.resolve_session(revoked),
            Err(BridgeError::InvalidSession)
        ));
    }
    assert_eq!(capture.token_fields(), ["...cccc3333"]);
    assert!(!bridge.sessions().read().unwrap().contains_key(revoked));

    // Expired session: eviction logs masked and evicts.
    let bridge = bridge_with_users(&[("user-owner", "role-owner", 1)]);
    let expired = "s31c-expired-token-dddd4444";
    bridge.sessions().write().unwrap().insert(
        expired.into(),
        session("user-owner", "role-owner", "store-a", "pos", Some(1)),
    );
    let capture = S31cCapture::default();
    {
        let _sub = tracing::subscriber::set_default(capture.clone());
        assert!(matches!(
            bridge.ctx().resolve_session(expired),
            Err(BridgeError::InvalidSession)
        ));
    }
    assert_eq!(capture.token_fields(), ["...dddd4444"]);
    assert!(!bridge.sessions().read().unwrap().contains_key(expired));
}

/// The publish-failure warning is the only trace a failed bus
/// publish leaves (the bus swallows handler faults and never
/// returns Err today): an Err result must log its error, an Ok
/// result must log nothing.
#[test]
fn s31c_publish_failure_logs_its_error_and_success_is_silent() {
    let capture = S31cCapture::default();
    {
        let _sub = tracing::subscriber::set_default(capture.clone());
        log_publish_result(Ok(()));
        assert!(capture.error_fields().is_empty(), "success logs nothing");
        log_publish_result(Err(std::io::Error::other("s31c publish failure").into()));
    }
    let errors = capture.error_fields();
    assert_eq!(errors.len(), 1, "exactly one failure event: {errors:?}");
    assert!(errors[0].contains("s31c publish failure"), "{errors:?}");
}

/// The expired-eviction double-check: a session removed or
/// refreshed between `resolve_session`'s read and the write lock
/// must NOT be evicted by the stale expiry verdict, a still-expired
/// one must be, and a poisoned map faults as Internal. Through the
/// public door these arms are a race; the named door pins them.
#[test]
fn s35c_evict_expired_session_double_check() {
    let sessions: Arc<RwLock<HashMap<String, SessionContext>>> =
        Arc::new(RwLock::new(HashMap::new()));

    // Already gone: not an error, nothing invented.
    evict_expired_session(&sessions, 0, "s35c-gone-token").unwrap();
    assert!(sessions.read().unwrap().is_empty());

    // Refreshed under the same token (no expiry now): the stale
    // verdict must not evict the live session.
    sessions.write().unwrap().insert(
        "s35c-refreshed-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", None),
    );
    evict_expired_session(&sessions, 0, "s35c-refreshed-token").unwrap();
    assert!(
        sessions
            .read()
            .unwrap()
            .contains_key("s35c-refreshed-token"),
        "a refreshed session survives the stale expiry verdict"
    );

    // Still expired: evicted, and only that token.
    sessions.write().unwrap().insert(
        "s35c-expired-token".into(),
        session("user-owner", "role-owner", "store-a", "pos", Some(1)),
    );
    evict_expired_session(&sessions, 0, "s35c-expired-token").unwrap();
    let store = sessions.read().unwrap();
    assert!(!store.contains_key("s35c-expired-token"));
    assert!(store.contains_key("s35c-refreshed-token"));
    drop(store);

    // Poisoned map: Internal fault, never a silent Ok that leaves
    // the expired session resolving.
    s31c_poison(sessions.clone(), |m| {
        let _guard = m.write().unwrap();
        std::panic::panic_any("s35c");
    });
    assert!(
        matches!(
            evict_expired_session(&sessions, 0, "s35c-refreshed-token"),
            Err(BridgeError::Internal(m)) if m.contains("session store lock poisoned")
        ),
        "poisoned eviction must refuse as Internal"
    );
}

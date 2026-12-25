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
        .map(|(role, _, _)| (format!("user-{role}"), *role, 1))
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

use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_role(conn: &Connection, id: &str, name: &str, permissions: &str) {
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES (?1, ?2, '', ?3)",
        rusqlite::params![id, name, permissions],
    )
    .unwrap();
}

fn seed_user(conn: &Connection, id: &str, username: &str, role_id: &str) {
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES (?1, ?2, 'hash', ?1, ?3, 1)",
        rusqlite::params![id, username, role_id],
    )
    .unwrap();
}

#[test]
fn get_user_returns_none_for_missing() {
    let conn = fresh();
    let repo = StaffRepository::new(&conn);
    assert!(repo.get_user("nope").unwrap().is_none());
}

#[test]
fn get_user_roundtrip() {
    let conn = fresh();
    seed_role(&conn, "role-1", "admin", r#"["*"]"#);
    seed_user(&conn, "u-1", "alice", "role-1");
    let repo = StaffRepository::new(&conn);

    let user = repo.get_user("u-1").unwrap().unwrap();
    assert_eq!(user.username, "alice");
    assert_eq!(user.role_id, "role-1");
    assert!(user.is_active);
}

#[test]
fn get_user_inactive() {
    let conn = fresh();
    seed_role(&conn, "role-1", "admin", "[]");
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES ('u-2', 'bob', 'hash', 'Bob', 'role-1', 0)",
        [],
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);
    let user = repo.get_user("u-2").unwrap().unwrap();
    assert!(!user.is_active);
}

#[test]
fn get_role_returns_none_for_missing() {
    let conn = fresh();
    let repo = StaffRepository::new(&conn);
    assert!(repo.get_role("nope").unwrap().is_none());
}

#[test]
fn get_role_roundtrip() {
    let conn = fresh();
    seed_role(&conn, "role-1", "cashier", r#"["sales:process"]"#);
    let repo = StaffRepository::new(&conn);

    let role = repo.get_role("role-1").unwrap().unwrap();
    assert_eq!(role.name, "cashier");
    assert_eq!(role.permissions, r#"["sales:process"]"#);
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own table passes the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("staff"), Grants::none());

    ns.own()
        .query("SELECT 1 FROM users", [], |row| row.get::<_, i64>(0))
        .expect("staff must be allowed to read users");

    let err = ns
        .own()
        .query("SELECT 1 FROM sales", [], |row| row.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

/// A stored `is_active` outside {0, 1} must refuse, never project as
/// active: writers land a bool and the 20261229 CHECK refuses such a
/// row at write, so a 2 / -1 row is tampered/restored material. The exact-match (`is_active = 1`)
/// liveness/quota gates read it as inactive, while this projection
/// carries `pin_hash` — reading any nonzero as active presents a
/// non-live account as live (core twin fixed in 937c5c2bd).
#[test]
fn get_user_refuses_non_boolean_is_active() {
    let conn = fresh();
    seed_role(&conn, "role-1", "admin", "[]");
    seed_user(&conn, "u-1", "alice", "role-1");
    let repo = StaffRepository::new(&conn);
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        conn.execute("UPDATE users SET is_active = ?1 WHERE id = 'u-1'", [bad])
            .unwrap();
        let err = repo.get_user("u-1").unwrap_err();
        assert!(
            matches!(err, StaffError::Validation { field, .. } if field == "is_active"),
            "stored is_active={bad} must refuse as Validation, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
}

/// Identity columns project verbatim: a swapped column would show
/// one account's identity under another's id (mutation survivors:
/// display_name/id read from username, role id/description read
/// from the role name).
#[test]
fn get_user_and_role_project_identity_columns_verbatim() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-9', 'Niner', 'Ninth role', '[\"sales:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('u-9', 'nina', 'pin-hash-9', 'Nina Nine', 'role-9', 1,
                 '2026-07-31T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    let user = repo.get_user("u-9").unwrap().unwrap();
    assert_eq!(user.id, "u-9");
    assert_eq!(user.username, "nina");
    assert_eq!(user.display_name, "Nina Nine");
    assert_eq!(user.pin_hash, "pin-hash-9");
    assert_eq!(user.role_id, "role-9");
    assert!(user.is_active);
    assert_eq!(user.created_at, "2026-07-31T00:00:00.000Z");
    assert_eq!(user.updated_at, "2026-08-01T00:00:00.000Z");

    let role = repo.get_role("role-9").unwrap().unwrap();
    assert_eq!(role.id, "role-9");
    assert_eq!(role.name, "Niner");
    assert_eq!(role.description, "Ninth role");
    assert_eq!(role.permissions, r#"["sales:view"]"#);
    assert_eq!(role.created_at, "2026-07-31T00:00:00.000Z");
    assert_eq!(role.updated_at, "2026-08-01T00:00:00.000Z");
}

/// Identity selection among many rows: every earlier roundtrip
/// seeded a single user/role, so a lookup that dropped its WHERE
/// clause and returned the first row survived (mutation round 3,
/// 2026-12-30). Presenting one account (pin_hash included) for
/// another's id is the failure this pins.
#[test]
fn get_user_and_role_select_by_id_among_many() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES
            ('role-1', 'First', '', '[\"sales:view\"]'),
            ('role-2', 'Second', '', '[\"sales:void\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES
            ('u-1', 'alice', 'hash-1', 'Alice', 'role-1', 1),
            ('u-2', 'bob', 'hash-2', 'Bob', 'role-2', 0);",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    let second = repo.get_user("u-2").unwrap().unwrap();
    assert_eq!(second.username, "bob");
    assert_eq!(second.pin_hash, "hash-2");
    assert_eq!(second.role_id, "role-2");
    assert!(!second.is_active);
    let first = repo.get_user("u-1").unwrap().unwrap();
    assert_eq!(first.username, "alice");
    assert!(first.is_active);

    let role = repo.get_role("role-2").unwrap().unwrap();
    assert_eq!(role.name, "Second");
    assert_eq!(role.permissions, r#"["sales:void"]"#);
    assert_eq!(repo.get_role("role-1").unwrap().unwrap().name, "First");
}

/// A trashed user/role is not a live lookup result: this facade has
/// no trash surface, and `get_user` carries `pin_hash`, so returning
/// a soft-deleted account presented it as an ordinary live row to
/// any future caller that forgot a separate liveness check (the
/// core raw `Store::get_user` twin stays unfiltered for the policy
/// and trash doors that must see trashed rows; this module facade
/// is not one of them). Live rows beside the trashed ones still
/// resolve, so the filter is liveness, not a blanket refusal.
#[test]
fn get_user_and_role_do_not_return_trashed_rows() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, deleted_at) VALUES
            ('role-live', 'Live', '', '[\"sales:view\"]', NULL),
            ('role-trashed', 'Trashed', '', '[\"*\"]', '2026-08-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at) VALUES
            ('u-live', 'alice', 'hash-live', 'Alice', 'role-live', 1, NULL),
            ('u-trashed', 'mallory', 'hash-trashed', 'Mallory', 'role-trashed', 1, '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    assert!(
        repo.get_user("u-trashed").unwrap().is_none(),
        "trashed user must not resolve through the staff facade"
    );
    assert!(
        repo.get_role("role-trashed").unwrap().is_none(),
        "trashed role must not resolve through the staff facade"
    );
    assert_eq!(repo.get_user("u-live").unwrap().unwrap().username, "alice");
    assert_eq!(repo.get_role("role-live").unwrap().unwrap().name, "Live");
}

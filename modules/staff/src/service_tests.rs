use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_user_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-1', 'admin', '', '[]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES ('u-1', 'alice', 'hash', 'Alice', 'r-1', 1)",
        [],
    )
    .unwrap();
    let user = StaffService::get_user(&conn, "u-1").unwrap().unwrap();
    assert_eq!(user.username, "alice");
}

#[test]
fn get_user_missing_returns_none() {
    let conn = fresh();
    assert!(StaffService::get_user(&conn, "nope").unwrap().is_none());
}

#[test]
fn get_role_delegates_to_repository() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-1', 'manager', 'Can manage', '[]')",
        [],
    )
    .unwrap();
    let role = StaffService::get_role(&conn, "r-1").unwrap().unwrap();
    assert_eq!(role.name, "manager");
}

#[test]
fn get_role_missing_returns_none() {
    let conn = fresh();
    assert!(StaffService::get_role(&conn, "nope").unwrap().is_none());
}

// ── Mutation pins (Coding Agent #3, 2026-12-31) ─────────────────────
// Manual mutation of service.rs: 4 of 6 mutants survived the crate
// suite (hardcoded "u-1"/"r-1" lookup ids and error-swallowing
// `.or(Ok(None))` on both doors; constant-None bodies were killed).
// The single-row delegation tests could not tell forwarding the
// caller's id from always reading the seeded row, and no service
// test ever made the repository refuse. Each test below kills named
// survivors; none changes production.

/// The service forwards the caller's id: with several accounts and
/// roles present, asking for the second returns the second — never
/// the first row, whose pin_hash would ride along under another id.
#[test]
fn get_user_and_role_forward_the_requested_id_among_many() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES
            ('r-1', 'admin', '', '[\"*\"]'),
            ('r-2', 'cashier', '', '[\"sales:process\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES
            ('u-1', 'alice', 'hash-1', 'Alice', 'r-1', 1),
            ('u-2', 'bob', 'hash-2', 'Bob', 'r-2', 0);",
    )
    .unwrap();

    let second = StaffService::get_user(&conn, "u-2").unwrap().unwrap();
    assert_eq!(second.username, "bob");
    assert_eq!(second.pin_hash, "hash-2");
    assert_eq!(second.role_id, "r-2");
    assert!(!second.is_active);
    let first = StaffService::get_user(&conn, "u-1").unwrap().unwrap();
    assert_eq!(first.username, "alice");
    assert!(first.is_active);
    assert!(StaffService::get_user(&conn, "u-3").unwrap().is_none());

    let role = StaffService::get_role(&conn, "r-2").unwrap().unwrap();
    assert_eq!(role.name, "cashier");
    assert_eq!(role.permissions, r#"["sales:process"]"#);
    assert_eq!(
        StaffService::get_role(&conn, "r-1").unwrap().unwrap().name,
        "admin"
    );
    assert!(StaffService::get_role(&conn, "r-3").unwrap().is_none());
}

/// A repository refusal reaches the caller as an error, never as
/// "no such user": a corrupt `is_active` row is tampered material,
/// and reading it as absent would hide the account from every
/// surface that trusts this door.
#[test]
fn get_user_propagates_repository_refusal_instead_of_none() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions) VALUES ('r-1', 'admin', '', '[]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active)
         VALUES ('u-1', 'alice', 'hash', 'Alice', 'r-1', 1);",
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute("UPDATE users SET is_active = 2 WHERE id = 'u-1'", [])
        .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();

    let err = StaffService::get_user(&conn, "u-1").unwrap_err();
    assert!(
        matches!(err, StaffError::Validation { field, .. } if field == "is_active"),
        "corrupt is_active must refuse as Validation, got {err:?}"
    );
}

/// A store fault on the role door likewise surfaces as an error,
/// never as "no such role" (which callers read as a deleted role).
#[test]
fn get_role_propagates_store_fault_instead_of_none() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE roles;").unwrap();

    let err = StaffService::get_role(&conn, "r-1").unwrap_err();
    assert!(
        matches!(
            err,
            StaffError::Namespace(kasirmu_core::db::namespaced::NamespaceError::Db(_))
        ),
        "missing roles table must surface as Namespace(Db), got {err:?}"
    );
}

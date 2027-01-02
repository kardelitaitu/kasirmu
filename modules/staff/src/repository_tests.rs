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

/// The exact-id match must not depend on the column collation a
/// rebuilt/restored table happens to declare, the twin of the
/// crm/terminal lookup pins: under `COLLATE NOCASE` a case-variant
/// spelling would otherwise resolve the account — `pin_hash` and
/// role included — and under `COLLATE RTRIM` a padded spelling
/// would resolve it too. The exact spelling still resolves on the
/// same rebuilt schema, so the refusal is the spelling, not the
/// schema.
#[test]
fn exact_match_ignores_column_collation() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE users;
         DROP TABLE roles;
         CREATE TABLE roles (
             id TEXT PRIMARY KEY COLLATE NOCASE, name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         CREATE TABLE users (
             id TEXT PRIMARY KEY COLLATE NOCASE, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO roles (id, name, permissions)
             VALUES ('role-case', 'Case', '[\"sales:view\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active)
             VALUES ('u-case', 'alice', 'hash-case', 'Alice', 'role-case', 1);",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    assert!(
        repo.get_user("U-CASE").unwrap().is_none(),
        "case-variant user id must resolve nothing even under COLLATE NOCASE"
    );
    assert!(
        repo.get_role("ROLE-CASE").unwrap().is_none(),
        "case-variant role id must resolve nothing even under COLLATE NOCASE"
    );
    let exact = repo.get_user("u-case").unwrap().unwrap();
    assert_eq!(exact.pin_hash, "hash-case");
    assert_eq!(repo.get_role("role-case").unwrap().unwrap().name, "Case");

    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE users;
         DROP TABLE roles;
         CREATE TABLE roles (
             id TEXT PRIMARY KEY COLLATE RTRIM, name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         CREATE TABLE users (
             id TEXT PRIMARY KEY COLLATE RTRIM, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO roles (id, name, permissions)
             VALUES ('role-pad', 'Pad', '[\"sales:view\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active)
             VALUES ('u-pad', 'alice', 'hash-pad', 'Alice', 'role-pad', 1);",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    assert!(
        repo.get_user("u-pad   ").unwrap().is_none(),
        "padded user id must resolve nothing even under COLLATE RTRIM"
    );
    assert!(
        repo.get_role("role-pad   ").unwrap().is_none(),
        "padded role id must resolve nothing even under COLLATE RTRIM"
    );
    assert_eq!(
        repo.get_user("u-pad").unwrap().unwrap().pin_hash,
        "hash-pad"
    );
    assert_eq!(repo.get_role("role-pad").unwrap().unwrap().name, "Pad");
}

/// Two live rows carrying one id is an ambiguous identity, never a
/// first-row-wins lookup, the twin of the crm/terminal refusals:
/// the schema declares `id` the primary key, so duplicates mean
/// the table was rebuilt/restored outside the writers, and the
/// rows can disagree on exactly what a caller trusts — one user
/// row's `pin_hash` and role against its twin's, one role row's
/// permission grants against its twin's. Picking whichever row
/// scans first would present one account's credential hash and
/// authority as the other's. A single row on the same rebuilt
/// schema still resolves, so the refusal is the multiplicity, not
/// the schema.
#[test]
fn get_user_and_role_refuse_duplicate_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE users;
         DROP TABLE roles;
         CREATE TABLE roles (
             id TEXT, name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         CREATE TABLE users (
             id TEXT, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO roles (id, name, permissions) VALUES
             ('role-dup', 'Dup', '[\"sales:view\"]'),
             ('role-dup', 'Dup', '[\"*\"]'),
             ('role-one', 'One', '[\"sales:view\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES
             ('u-dup', 'alice', 'hash-1', 'Alice', 'role-one', 1),
             ('u-dup', 'mallory', 'hash-2', 'Mallory', 'role-dup', 1),
             ('u-one', 'bob', 'hash-3', 'Bob', 'role-one', 1);",
    )
    .unwrap();
    let repo = StaffRepository::new(&conn);

    let err = repo.get_user("u-dup").unwrap_err();
    assert!(
        matches!(err, StaffError::Validation { field, .. } if field == "id"),
        "duplicate user id must refuse as Validation on id, got {err:?}"
    );
    let err = repo.get_role("role-dup").unwrap_err();
    assert!(
        matches!(err, StaffError::Validation { field, .. } if field == "id"),
        "duplicate role id must refuse as Validation on id, got {err:?}"
    );
    assert_eq!(repo.get_user("u-one").unwrap().unwrap().username, "bob");
    assert_eq!(repo.get_role("role-one").unwrap().unwrap().name, "One");
}

/// Type-variant twin of the duplicate-id refusal above: the
/// duplicate check only sees rows the text equality returns, so a
/// second live row claiming the same id under another SQLite
/// storage type — a BLOB carrying the id bytes, or an integer/real
/// whose cast spelling is the id — sat beside the text row unseen
/// in a restored/imported table rebuilt without column affinity,
/// and the lookup presented the text row's `pin_hash`, role and
/// permission grants while its twin claimed the same identity
/// under different ones (the inventory/terminal/CRM exact-id
/// doors already refuse this shape). Refuse as ambiguous
/// identity; a type-variant row with no live text twin still
/// resolves for no spelling, a trashed type-variant twin does
/// not block the live text row (the duplicate check is likewise
/// live-only), and a singly-claimed id on the same rebuilt
/// schema still resolves.
#[test]
fn get_user_and_role_refuse_type_variant_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE users;
         DROP TABLE roles;
         CREATE TABLE roles (
             id, name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             permissions TEXT NOT NULL DEFAULT '[]',
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         CREATE TABLE users (
             id, username TEXT NOT NULL,
             pin_hash TEXT NOT NULL, display_name TEXT NOT NULL,
             role_id TEXT NOT NULL, is_active INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '',
             deleted_at TEXT
         );
         INSERT INTO roles (id, name, permissions) VALUES
             ('role-blob', 'Blob', '[\"sales:view\"]'),
             (x'726f6c652d626c6f62', 'BlobTwin', '[\"*\"]'),
             ('12345', 'Num', '[\"sales:view\"]'),
             (12345, 'NumTwin', '[\"*\"]'),
             ('role-one', 'One', '[\"sales:view\"]'),
             (x'726f6c652d6c6f6e65', 'LoneBlob', '[\"*\"]');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active) VALUES
             ('u-blob', 'alice', 'hash-1', 'Alice', 'role-one', 1),
             (x'752d626c6f62', 'mallory', 'hash-2', 'Mallory', 'role-blob', 1),
             ('678.0', 'nina', 'hash-3', 'Nina', 'role-one', 1),
             (678.0, 'mallory2', 'hash-4', 'Mallory Two', 'role-blob', 1),
             ('u-one', 'bob', 'hash-5', 'Bob', 'role-one', 1),
             (x'752d6c6f6e65', 'ghost', 'hash-6', 'Ghost', 'role-one', 1);",
    )
    .unwrap();
    // The trashed-twin control: a trashed BLOB twin beside the
    // live text row must not block it.
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at)
         VALUES (x'752d6f6e65', 'trashedtwin', 'hash-7', 'Trashed Twin', 'role-one', 1,
                 '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();

    // Setup proof, so the test cannot pass vacuously: the twins
    // really are stored under other types, and plain text equality
    // really does return only the text row for each claimed id.
    for (table, column, name, stored_type) in [
        ("roles", "name", "BlobTwin", "blob"),
        ("roles", "name", "NumTwin", "integer"),
        ("users", "display_name", "Mallory", "blob"),
        ("users", "display_name", "Mallory Two", "real"),
    ] {
        let got: String = conn
            .query_row(
                &format!("SELECT typeof(id) FROM {table} WHERE {column} = ?1"),
                rusqlite::params![name],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(got, stored_type, "{name} must be stored as {stored_type}");
    }
    for (table, id) in [
        ("roles", "role-blob"),
        ("roles", "12345"),
        ("users", "u-blob"),
        ("users", "678.0"),
    ] {
        let text_rows: i64 = conn
            .query_row(
                &format!("SELECT COUNT(*) FROM {table} WHERE id = ?1"),
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            text_rows, 1,
            "text equality must miss the {table} {id} twin"
        );
    }

    let repo = StaffRepository::new(&conn);
    for id in ["u-blob", "678.0"] {
        let err = repo
            .get_user(id)
            .expect_err("a type-variant second user id row must refuse, not pick a credential");
        assert!(
            matches!(&err, StaffError::Validation { field, .. } if *field == "id"),
            "type-variant user id {id} must refuse as Validation on id, got {err:?}"
        );
    }
    for id in ["role-blob", "12345"] {
        let err = repo
            .get_role(id)
            .expect_err("a type-variant second role id row must refuse, not pick grants");
        assert!(
            matches!(&err, StaffError::Validation { field, .. } if *field == "id"),
            "type-variant role id {id} must refuse as Validation on id, got {err:?}"
        );
    }
    // Lone type-variant rows resolve for no spelling, and the
    // singly-claimed live text rows still resolve.
    assert!(repo.get_user("u-lone").unwrap().is_none());
    assert!(repo.get_role("role-lone").unwrap().is_none());
    assert_eq!(repo.get_user("u-one").unwrap().unwrap().username, "bob");
    assert_eq!(repo.get_role("role-one").unwrap().unwrap().name, "One");
}

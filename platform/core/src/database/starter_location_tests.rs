//! Tests for ensure_primary_location_in_store -- the global-to-store copy of
//! the wizard primary location (LOC-01).

use super::*;

/// The two tables this module touches, reduced to the columns it reads and
/// keeping the real column defaults (init.sql store_profiles).
fn schema(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE provisioning (
             terminal_id TEXT PRIMARY KEY,
             location_id TEXT
         );
         CREATE TABLE locations (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             currency TEXT NOT NULL DEFAULT 'USD',
             timezone TEXT NOT NULL DEFAULT 'UTC',
             is_primary INTEGER NOT NULL DEFAULT 0,
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );",
    )
    .expect("creating the reduced schema");
}

fn conn_with_schema() -> Connection {
    let conn = Connection::open_in_memory().expect("in-memory db");
    schema(&conn);
    conn
}

/// The identity DB the wizard leaves behind: one location row bound to a
/// terminal.
fn global_with_wizard_location(name: &str, currency: &str, timezone: &str) -> Connection {
    let global = conn_with_schema();
    global
        .execute(
            "INSERT INTO provisioning (terminal_id, location_id) VALUES ('terminal-1', 'wizard-loc')",
            [],
        )
        .expect("provisioning row");
    global
        .execute(
            "INSERT INTO locations (id, name, currency, timezone, is_primary) VALUES ('wizard-loc', ?1, ?2, ?3, 0)",
            rusqlite::params![name, currency, timezone],
        )
        .expect("wizard location");
    global
}

/// The store DB as `open_store` + `seed_provisioned_baseline` leave it.
fn baseline_store() -> Connection {
    let store = conn_with_schema();
    store
        .execute(
            "INSERT INTO locations (id, name, is_primary) VALUES ('default', 'Default Store', 1)",
            [],
        )
        .expect("baseline location");
    store
}

fn read_store_location(store: &Connection) -> (String, String, String) {
    store
        .query_row(
            "SELECT name, currency, timezone FROM locations WHERE id = 'default'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("reading the store location")
}

#[test]
fn seeds_a_fresh_store_from_the_provisioned_location() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    let store = baseline_store();

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("seeding the store");

    assert!(written, "a fresh store must gain the provisioned location");
    assert_eq!(
        read_store_location(&store),
        (
            "Toko Utama".to_string(),
            "IDR".to_string(),
            "Asia/Jakarta".to_string()
        ),
        "the store must report the merchant business day and name, not the baseline"
    );
}

#[test]
fn seeds_a_location_that_is_not_flagged_primary() {
    // A second terminal shares its merchant primary, so a provisioned location
    // can legitimately carry is_primary = 0.
    let global = global_with_wizard_location("Toko Kedua", "IDR", "Asia/Makassar");
    let store = baseline_store();

    assert!(ensure_primary_location_in_store(&global, &store, "terminal-1").expect("seeding"));
    assert_eq!(read_store_location(&store).2, "Asia/Makassar");
}

#[test]
fn leaves_a_renamed_store_location_alone() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    let store = baseline_store();
    store
        .execute(
            "UPDATE locations SET name = 'Cabang' WHERE id = 'default'",
            [],
        )
        .expect("renaming the store location");

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking");

    assert!(!written, "a renamed store location is the operator choice");
    assert_eq!(read_store_location(&store).0, "Cabang");
}

#[test]
fn leaves_a_store_whose_timezone_was_configured_alone() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    let store = baseline_store();
    store
        .execute(
            "UPDATE locations SET timezone = 'Asia/Makassar' WHERE id = 'default'",
            [],
        )
        .expect("setting the store timezone");

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking");

    assert!(!written, "a configured timezone must survive every login");
    assert_eq!(read_store_location(&store).2, "Asia/Makassar");
}

#[test]
fn leaves_a_store_with_a_second_location_alone() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    let store = baseline_store();
    store
        .execute(
            "INSERT INTO locations (id, name) VALUES ('branch-2', 'Cabang Dua')",
            [],
        )
        .expect("second store location");

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking");

    assert!(!written, "a multi-location store is configured, not fresh");
}

#[test]
fn an_unprovisioned_global_db_is_a_no_op() {
    let global = conn_with_schema();
    let store = baseline_store();

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking");

    assert!(
        !written,
        "an install with no provisioning row has nothing to copy"
    );
    assert_eq!(read_store_location(&store).0, "Default Store");
}

#[test]
fn a_blank_terminal_id_is_a_no_op() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    let store = baseline_store();

    assert!(!ensure_primary_location_in_store(&global, &store, "  ").expect("checking"));
}

#[test]
fn a_blank_provisioned_name_is_a_no_op() {
    let global = global_with_wizard_location("   ", "IDR", "Asia/Jakarta");
    let store = baseline_store();

    let written =
        ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking");

    assert!(!written, "a blank name is not an answer");
    assert_eq!(read_store_location(&store).0, "Default Store");
}

#[test]
fn a_missing_wizard_location_row_is_a_no_op() {
    let global = global_with_wizard_location("Toko Utama", "IDR", "Asia/Jakarta");
    global
        .execute("DELETE FROM locations WHERE id = 'wizard-loc'", [])
        .expect("removing the wizard location");
    let store = baseline_store();

    assert!(!ensure_primary_location_in_store(&global, &store, "terminal-1").expect("checking"));
}

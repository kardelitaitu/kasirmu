//! Tests for `ensure_starter_tax_rates_in_store` -- the global-to-store copy of
//! the provisioned tax preset.

use super::*;

/// The two tables the module reads, reduced to the columns it touches.
fn schema(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE provisioning (terminal_id TEXT PRIMARY KEY, mode TEXT NOT NULL);
         CREATE TABLE tax_rates (
             id TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             rate_bps INTEGER NOT NULL CHECK (rate_bps >= 0),
             is_default INTEGER NOT NULL DEFAULT 0,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             is_inclusive INTEGER NOT NULL DEFAULT 0,
             tenant_id TEXT NOT NULL DEFAULT 'default',
             is_active INTEGER NOT NULL DEFAULT 1,
             legal_entity_id TEXT,
             location_id TEXT,
             effective_from TEXT,
             effective_to TEXT,
             CHECK (legal_entity_id IS NULL OR location_id IS NULL)
         );",
    )
    .expect("creating the reduced schema");
}

fn conn_with_schema() -> Connection {
    let conn = Connection::open_in_memory().expect("in-memory db");
    schema(&conn);
    conn
}

fn provision(conn: &Connection, terminal_id: &str, mode: &str) {
    conn.execute(
        "INSERT INTO provisioning (terminal_id, mode) VALUES (?1, ?2)",
        params![terminal_id, mode],
    )
    .expect("inserting the provisioning row");
}

fn rate(conn: &Connection, id: &str, name: &str, rate_bps: i64, is_default: i64) {
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default) VALUES (?1, ?2, ?3, ?4)",
        params![id, name, rate_bps, is_default],
    )
    .expect("inserting a tax rate");
}

fn rate_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM tax_rates", [], |r| r.get(0))
        .expect("counting tax rates")
}

#[test]
fn seeds_a_local_store_from_the_provisioned_preset() {
    let global = conn_with_schema();
    provision(&global, "terminal-1", "local");
    rate(&global, "rate-ppn11", "PPN 11%", 1100, 1);
    let store = conn_with_schema();

    let inserted = ensure_starter_tax_rates_in_store(&global, &store, "terminal-1")
        .expect("seeding a local store");

    assert_eq!(inserted, 1, "the preset row must be copied once");
    let (name, rate_bps, is_default, tenant): (String, i64, i64, String) = store
        .query_row(
            "SELECT name, rate_bps, is_default, tenant_id FROM tax_rates",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("reading the seeded rate");
    assert_eq!(name, "PPN 11%");
    assert_eq!(
        rate_bps, 1100,
        "a local sale must charge the promised PPN 11%"
    );
    assert_eq!(is_default, 1, "the preset is the default rate");
    assert_eq!(tenant, "default");
}

#[test]
fn leaves_a_linked_install_to_the_licence_snapshot() {
    let global = conn_with_schema();
    provision(&global, "terminal-1", "linked");
    rate(&global, "rate-ppn11", "PPN 11%", 1100, 1);
    let store = conn_with_schema();

    let inserted = ensure_starter_tax_rates_in_store(&global, &store, "terminal-1")
        .expect("checking a linked install");

    assert_eq!(
        inserted, 0,
        "a linked install must not gain a local default"
    );
    assert_eq!(
        rate_count(&store),
        0,
        "the snapshot is the only tax authority"
    );
}

#[test]
fn leaves_a_store_that_already_holds_a_tax_rate_alone() {
    let global = conn_with_schema();
    provision(&global, "terminal-1", "local");
    rate(&global, "rate-ppn11", "PPN 11%", 1100, 1);
    let store = conn_with_schema();
    rate(&store, "rate-own", "Custom 3%", 300, 1);

    let inserted = ensure_starter_tax_rates_in_store(&global, &store, "terminal-1")
        .expect("checking a configured store");

    assert_eq!(
        inserted, 0,
        "an operator-configured store must not be reseeded"
    );
    let names: Vec<String> = store
        .prepare("SELECT name FROM tax_rates ORDER BY id")
        .expect("preparing the read")
        .query_map([], |r| r.get(0))
        .expect("querying the rates")
        .collect::<Result<_, _>>()
        .expect("collecting the rates");
    assert_eq!(names, vec!["Custom 3%".to_string()]);
}

#[test]
fn is_idempotent_across_two_logins() {
    let global = conn_with_schema();
    provision(&global, "terminal-1", "local");
    rate(&global, "rate-ppn11", "PPN 11%", 1100, 1);
    rate(&global, "rate-service", "Service Charge 5%", 500, 0);
    let store = conn_with_schema();

    let first =
        ensure_starter_tax_rates_in_store(&global, &store, "terminal-1").expect("the first login");
    let second =
        ensure_starter_tax_rates_in_store(&global, &store, "terminal-1").expect("the second login");

    assert_eq!(first, 2, "the ppn11_service5 preset is a pair");
    assert_eq!(second, 0, "a second login must not reinsert");
    assert_eq!(rate_count(&store), 2);
}

#[test]
fn copies_nothing_without_a_provisioning_row() {
    let global = conn_with_schema();
    rate(&global, "rate-ppn11", "PPN 11%", 1100, 1);
    let store = conn_with_schema();

    assert_eq!(
        ensure_starter_tax_rates_in_store(&global, &store, "terminal-1").expect("no row"),
        0
    );
    assert_eq!(
        ensure_starter_tax_rates_in_store(&global, &store, "").expect("empty id"),
        0
    );
    assert_eq!(rate_count(&store), 0);
}

#[test]
fn copies_only_unscoped_rates() {
    let global = conn_with_schema();
    provision(&global, "terminal-1", "local");
    global
        .execute(
            "INSERT INTO tax_rates (id, name, rate_bps, is_default, location_id)
             VALUES ('rate-branch', 'Branch rate', 1200, 1, 'loc-1')",
            [],
        )
        .expect("inserting a scoped rate");
    let store = conn_with_schema();

    let inserted = ensure_starter_tax_rates_in_store(&global, &store, "terminal-1")
        .expect("checking a scoped-only global table");

    assert_eq!(inserted, 0, "provisioning never writes a scoped rate");
    assert_eq!(
        rate_count(&store),
        0,
        "a scoped rate is not a tenant default"
    );
}

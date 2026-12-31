//! Tests for ensure_default_currency_in_store -- the global-to-store copy of
//! the wizard default currency (CUR-12).

use super::*;

/// The one table the module touches, reduced to the columns it reads.
fn schema(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE settings (
             key TEXT PRIMARY KEY,
             value TEXT NOT NULL,
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );",
    )
    .expect("creating the reduced settings schema");
}

fn conn_with_schema() -> Connection {
    let conn = Connection::open_in_memory().expect("in-memory db");
    schema(&conn);
    conn
}

#[test]
fn seeds_a_fresh_store_from_the_provisioned_currency() {
    let global = conn_with_schema();
    Settings::set_default_currency(&global, "SGD").expect("storing the wizard currency");
    let store = conn_with_schema();

    let written = ensure_default_currency_in_store(&global, &store).expect("seeding the store");

    assert!(written, "a fresh store must gain the provisioned currency");
    assert_eq!(
        Settings::get_default_currency(&store).expect("reading the store currency"),
        Some("SGD".to_string()),
        "the store must read the currency the wizard wrote"
    );
}

#[test]
fn leaves_a_configured_store_alone() {
    let global = conn_with_schema();
    Settings::set_default_currency(&global, "SGD").expect("storing the wizard currency");
    let store = conn_with_schema();
    Settings::set_default_currency(&store, "EUR").expect("storing the store currency");

    let written =
        ensure_default_currency_in_store(&global, &store).expect("checking a configured store");

    assert!(
        !written,
        "an operator configured store must not be reseeded"
    );
    assert_eq!(
        Settings::get_default_currency(&store).expect("reading the store currency"),
        Some("EUR".to_string()),
        "a configured store keeps its own currency"
    );
}

#[test]
fn copies_a_legacy_only_global_key_into_the_current_spelling() {
    let global = conn_with_schema();
    // A database provisioned before the key rename carries the old spelling.
    Settings::set(&global, "store.default_currency", "MYR").expect("storing the legacy key");
    let store = conn_with_schema();

    let written =
        ensure_default_currency_in_store(&global, &store).expect("seeding from the legacy key");

    assert!(
        written,
        "the legacy global key is still the merchant currency"
    );
    assert_eq!(
        Settings::get_default_currency(&store).expect("reading the store currency"),
        Some("MYR".to_string()),
        "the legacy global value must reach the store"
    );
    assert_eq!(
        Settings::get(&store, "store.default_currency").expect("reading the store legacy key"),
        None,
        "the typed setter removes the legacy key it supersedes"
    );
}

#[test]
fn a_blank_provisioned_currency_is_a_no_op() {
    let global = conn_with_schema();
    // Seeded raw: the typed setter refuses a blank code, but a legacy
    // or hand-edited row can still hold one.
    Settings::set(&global, "currency.default", "   ").expect("storing a blank currency");
    let store = conn_with_schema();

    let written =
        ensure_default_currency_in_store(&global, &store).expect("checking a blank value");

    assert!(
        !written,
        "a blank currency must never be written to a store"
    );
    assert_eq!(
        Settings::get_default_currency(&store).expect("reading the store currency"),
        None,
        "the store stays unset so the next login can still seed it"
    );
}

#[test]
fn an_unprovisioned_global_db_is_a_no_op() {
    let global = conn_with_schema();
    let store = conn_with_schema();

    let written =
        ensure_default_currency_in_store(&global, &store).expect("checking an unprovisioned db");

    assert!(!written, "an install with no currency has nothing to copy");
    assert_eq!(
        Settings::get_default_currency(&store).expect("reading the store currency"),
        None,
        "an unset global value must not invent one for the store"
    );
}

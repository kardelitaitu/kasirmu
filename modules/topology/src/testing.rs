//! Test harness for the topology module suites: a freshly migrated,
//! provisioned in-memory connection, mirroring the bridge harness the
//! copied suites were written against.

/// A freshly migrated connection with the provisioned baseline seeded.
pub(crate) fn temp_conn() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn
}

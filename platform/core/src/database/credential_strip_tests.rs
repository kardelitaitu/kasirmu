//! Tests for [`super::wipe_api_keys`]: the ADR-87 D5 strip every
//! database-copy arm shares.

use super::*;

fn conn_with_keys(rows: usize) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE api_keys (id TEXT PRIMARY KEY, key_hash TEXT NOT NULL);")
        .unwrap();
    for i in 0..rows {
        conn.execute(
            "INSERT INTO api_keys (id, key_hash) VALUES (?1, ?2)",
            rusqlite::params![format!("key-{i}"), format!("hash-{i}")],
        )
        .unwrap();
    }
    conn
}

#[test]
fn wipe_removes_every_row_and_reports_the_count() {
    let mut conn = conn_with_keys(3);
    assert_eq!(wipe_api_keys(&mut conn).unwrap(), 3);
    let left: i64 = conn
        .query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
    // Idempotent: a second wipe of an empty table is zero, not an error.
    assert_eq!(wipe_api_keys(&mut conn).unwrap(), 0);
}

#[test]
fn wipe_of_a_database_without_the_table_is_zero_not_an_error() {
    // A backup from before the api_keys migration has no table;
    // restoring it must not fail on the strip.
    let mut conn = Connection::open_in_memory().unwrap();
    assert_eq!(wipe_api_keys(&mut conn).unwrap(), 0);
}

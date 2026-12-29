//! Tests for [`super::wipe_credentials`]: the ADR-87 D5 /
//! ADR-89 D4 strip every database-copy arm shares.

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

fn conn_with_webhooks() -> Connection {
    let conn = conn_with_keys(2);
    conn.execute_batch(
        "CREATE TABLE webhook_endpoints_local (id TEXT PRIMARY KEY, secret_ciphertext TEXT NOT NULL);\
         CREATE TABLE webhook_events (id TEXT PRIMARY KEY, body TEXT NOT NULL);\
         CREATE TABLE webhook_deliveries (id TEXT PRIMARY KEY, endpoint_id TEXT NOT NULL);\
         INSERT INTO webhook_endpoints_local VALUES ('wh-1', 'cipher-secret-bytes');\
         INSERT INTO webhook_events VALUES ('ev-1', '{\"sale\":1}');\
         INSERT INTO webhook_deliveries VALUES ('dl-1', 'wh-1');\
         INSERT INTO webhook_deliveries VALUES ('dl-2', 'wh-1');",
    )
    .unwrap();
    conn
}

#[test]
fn wipe_removes_webhook_registry_events_and_deliveries() {
    // ADR-89 D4: a restored endpoint is a planted destination and a
    // restored secret a credential transplant, so the strip covers
    // the registry plus the store-DB event/delivery tables, in the
    // same wipe as api_keys.
    let mut conn = conn_with_webhooks();
    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.api_keys, 2);
    assert_eq!(wiped.webhook_endpoints, 1);
    assert_eq!(wiped.webhook_events, 1);
    assert_eq!(wiped.webhook_deliveries, 2);
    assert_eq!(wiped.total(), 6);
    for table in [
        "api_keys",
        "webhook_endpoints_local",
        "webhook_events",
        "webhook_deliveries",
    ] {
        let left: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0, "{table} must be empty after the wipe");
    }
    // Idempotent.
    assert_eq!(wipe_credentials(&mut conn).unwrap().total(), 0);
}

#[test]
fn wipe_with_only_some_webhook_tables_present() {
    // A store DB may carry events/deliveries without the registry
    // rows, an old backup none of them: absent tables wipe to zero,
    // present ones still strip.
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE webhook_events (id TEXT PRIMARY KEY);\
         INSERT INTO webhook_events VALUES ('ev-1');",
    )
    .unwrap();
    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.webhook_events, 1);
    assert_eq!(wiped.webhook_endpoints, 0);
    assert_eq!(wiped.api_keys, 0);
}

#[test]
fn stripped_backup_carries_no_endpoint_or_secret_bytes() {
    // Transplant test: the backup copy has no endpoint rows and no
    // secret bytes anywhere in the file, while the live DB keeps
    // its rows untouched.
    let dir = tempfile::tempdir().unwrap();
    let live_path = dir.path().join("live.db");
    let copy_path = dir.path().join("copy.db");
    {
        let live = Connection::open(&live_path).unwrap();
        live.execute_batch(
            "CREATE TABLE api_keys (id TEXT PRIMARY KEY, key_hash TEXT NOT NULL);\
             CREATE TABLE webhook_endpoints_local (id TEXT PRIMARY KEY, secret_ciphertext TEXT NOT NULL);\
             CREATE TABLE webhook_events (id TEXT PRIMARY KEY, body TEXT NOT NULL);\
             CREATE TABLE webhook_deliveries (id TEXT PRIMARY KEY, endpoint_id TEXT NOT NULL);\
             INSERT INTO api_keys VALUES ('key-1', 'hash-transplant-marker');\
             INSERT INTO webhook_endpoints_local VALUES ('wh-1', 'cipher-transplant-marker');\
             INSERT INTO webhook_events VALUES ('ev-1', 'event-transplant-marker');\
             INSERT INTO webhook_deliveries VALUES ('dl-1', 'wh-1');",
        )
        .unwrap();
        let mut copy = Connection::open(&copy_path).unwrap();
        backup_stripped(&live, &mut copy).unwrap();
        for table in [
            "api_keys",
            "webhook_endpoints_local",
            "webhook_events",
            "webhook_deliveries",
        ] {
            let left: i64 = copy
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(left, 0, "{table} must be empty in the stripped copy");
        }
        // Live DB untouched by stripping its copy.
        let live_rows: i64 = live
            .query_row("SELECT COUNT(*) FROM webhook_endpoints_local", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(live_rows, 1);
        drop(copy);
        drop(live);
    }
    let bytes = std::fs::read(&copy_path).unwrap();
    for marker in [
        "hash-transplant-marker",
        "cipher-transplant-marker",
        "event-transplant-marker",
    ] {
        assert!(
            !bytes
                .windows(marker.len())
                .any(|window| window == marker.as_bytes()),
            "stripped copy must not carry {marker} bytes"
        );
    }
}

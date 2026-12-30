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

fn conn_with_settings(rows: &[(&str, &str)]) -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
        .unwrap();
    for (key, value) in rows {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, value],
        )
        .unwrap();
    }
    conn
}

fn setting_keys(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare("SELECT key FROM settings ORDER BY key")
        .unwrap();
    let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
}

/// ADR-88 D3: a restored copy must not transplant the LAN server
/// identity — the sealed private key would let it impersonate the
/// original register to every pinned integrator, and the certificate
/// is the fingerprint half of the same identity. Both settings rows
/// wipe, counted in `lan_tls_identity` and in `total()`; every other
/// setting survives.
#[test]
fn wipe_removes_lan_tls_identity_rows_and_counts_them() {
    let mut conn = conn_with_settings(&[
        ("local_api.lan_tls_key", "sealed-key-ciphertext"),
        ("local_api.lan_tls_cert", "-----BEGIN CERTIFICATE-----"),
        ("store.name", "Kafe Lima"),
        ("local_api.lan_enabled", "true"),
    ]);
    // A credential table beside the settings rows: the counts add up
    // across both halves of the strip.
    conn.execute_batch(
        "CREATE TABLE api_keys (id TEXT PRIMARY KEY, key_hash TEXT NOT NULL);\
         INSERT INTO api_keys VALUES ('key-1', 'hash-1');",
    )
    .unwrap();

    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.lan_tls_identity, 2);
    assert_eq!(wiped.api_keys, 1);
    assert_eq!(wiped.total(), 3);
    assert_eq!(
        setting_keys(&conn),
        vec!["local_api.lan_enabled", "store.name"],
        "only the TLS identity rows go; ordinary settings are untouched"
    );
    // Idempotent.
    assert_eq!(wipe_credentials(&mut conn).unwrap().lan_tls_identity, 0);
}

/// The settings table alone is enough to wipe: a copy carrying no
/// credential TABLE but carrying the TLS identity rows must still
/// strip them (the absent-table early return must not skip settings).
#[test]
fn wipe_strips_lan_tls_identity_from_a_settings_only_database() {
    let mut conn = conn_with_settings(&[
        ("local_api.lan_tls_key", "sealed-key-ciphertext"),
        ("local_api.lan_tls_cert", "-----BEGIN CERTIFICATE-----"),
    ]);
    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.lan_tls_identity, 2);
    assert_eq!(wiped.total(), 2);
    assert!(setting_keys(&conn).is_empty());
}

/// Near-miss spellings are distinct rows under BINARY collation and
/// carry the same identity: a transplant spelled `LOCAL_API.LAN_TLS_KEY`
/// is still the private key, so the wipe folds case and padding the
/// same way the settings predicates do.
#[test]
fn wipe_removes_near_miss_spellings_of_the_lan_tls_rows() {
    let mut conn = conn_with_settings(&[
        ("LOCAL_API.LAN_TLS_KEY", "sealed-key-ciphertext"),
        ("  local_api.lan_tls_cert  ", "-----BEGIN CERTIFICATE-----"),
        ("store.name", "Kafe Lima"),
    ]);
    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.lan_tls_identity, 2);
    assert_eq!(setting_keys(&conn), vec!["store.name"]);
}

/// An old backup may have no settings table at all: zero, not an error,
/// and the credential tables beside it still strip.
#[test]
fn wipe_without_a_settings_table_is_zero_for_lan_tls_identity() {
    let mut conn = conn_with_keys(2);
    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.lan_tls_identity, 0);
    assert_eq!(wiped.api_keys, 2);
    assert_eq!(wiped.total(), 2);
}

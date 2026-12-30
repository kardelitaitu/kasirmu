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
         CREATE TABLE webhook_disabled_intervals (id TEXT PRIMARY KEY, endpoint_id TEXT NOT NULL, store_id TEXT NOT NULL, disabled_from TEXT NOT NULL, disabled_until TEXT);\
         INSERT INTO webhook_disabled_intervals VALUES ('di-1', 'wh-1', 'store-1', '2026-12-30T00:00:00Z', NULL);\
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
    assert_eq!(wiped.webhook_disabled_intervals, 1);
    assert_eq!(wiped.total(), 7);
    for table in [
        "api_keys",
        "webhook_endpoints_local",
        "webhook_events",
        "webhook_deliveries",
        "webhook_disabled_intervals",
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
             CREATE TABLE webhook_disabled_intervals (id TEXT PRIMARY KEY, endpoint_id TEXT NOT NULL, store_id TEXT NOT NULL, disabled_from TEXT NOT NULL, disabled_until TEXT);\
             INSERT INTO webhook_disabled_intervals VALUES ('di-1', 'wh-1', 'store-transplant-marker', '2026-12-30T00:00:00Z', NULL);\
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
            "webhook_disabled_intervals",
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
        "store-transplant-marker",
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

/// SQLite identifiers are case-insensitive but `sqlite_master.name`
/// preserves the spelling the table was created with, and the
/// existence probe compared it binary. A copy whose credential
/// tables were created as `API_KEYS` / `Settings` therefore read as
/// "no table" to the wipe while every reader (`SELECT FROM
/// api_keys`, the settings predicates) still resolves and reads the
/// rows — the same near-miss transplant the settings-row fold
/// already refuses, one level up. The wipe must fold table names
/// the same way.
#[test]
fn wipe_folds_case_variant_credential_table_names() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE API_KEYS (id TEXT PRIMARY KEY, key_hash TEXT NOT NULL);\
         CREATE TABLE Webhook_Endpoints_Local (id TEXT PRIMARY KEY, secret_ciphertext TEXT NOT NULL);\
         CREATE TABLE SETTINGS (key TEXT PRIMARY KEY, value TEXT NOT NULL);\
         INSERT INTO api_keys VALUES ('key-1', 'hash-transplant');\
         INSERT INTO webhook_endpoints_local VALUES ('wh-1', 'cipher-transplant');\
         INSERT INTO settings VALUES ('local_api.lan_tls_key', 'sealed-key');\
         INSERT INTO settings VALUES ('store.name', 'Kafe Lima');",
    )
    .unwrap();

    let wiped = wipe_credentials(&mut conn).unwrap();
    assert_eq!(wiped.api_keys, 1);
    assert_eq!(wiped.webhook_endpoints, 1);
    assert_eq!(wiped.lan_tls_identity, 1);
    for table in ["api_keys", "webhook_endpoints_local"] {
        let left: i64 = conn
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0, "{table} must be empty after the wipe");
    }
    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE lower(trim(key)) = 'local_api.lan_tls_key'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(left, 0, "LAN TLS identity must be gone after the wipe");
}

/// A view named `api_keys` over a renamed backing table resolves for
/// every reader exactly like the table, but holds no rows the wipe
/// can delete. Reporting zero removed would let the copy travel
/// with a live credential behind the view; the wipe must refuse
/// instead of succeeding.
#[test]
fn wipe_refuses_a_credential_name_held_by_a_view() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE hidden_keys (id TEXT PRIMARY KEY, key_hash TEXT NOT NULL);\
         CREATE VIEW api_keys AS SELECT id, key_hash FROM hidden_keys;\
         INSERT INTO hidden_keys VALUES ('key-1', 'hash-transplant');",
    )
    .unwrap();

    let result = wipe_credentials(&mut conn);
    assert!(
        matches!(result, Err(PlatformError::Internal(_))),
        "a view masquerading as api_keys must refuse the wipe, got {result:?}"
    );
}

/// A `BEFORE DELETE ... RAISE(IGNORE)` trigger silently skips the
/// delete: `DELETE` reports zero rows and no error, so a wipe that
/// trusts the delete count reports success while the credential
/// rows remain. The wipe must verify emptiness inside the same
/// transaction and refuse — rolling back the tables it already
/// stripped — rather than let the copy travel.
#[test]
fn wipe_refuses_when_a_delete_trigger_keeps_credential_rows() {
    let mut conn = conn_with_webhooks();
    conn.execute_batch(
        "CREATE TRIGGER keep_keys BEFORE DELETE ON api_keys \
         BEGIN SELECT RAISE(IGNORE); END;",
    )
    .unwrap();

    let result = wipe_credentials(&mut conn);
    assert!(
        matches!(result, Err(PlatformError::Internal(_))),
        "rows surviving the delete must refuse the wipe, got {result:?}"
    );
    // Rollback: the refusal must not leave a half-stripped copy
    // behind a success-shaped state — earlier tables keep their
    // rows because the whole wipe transaction aborted.
    let events: i64 = conn
        .query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(events, 1, "refused wipe must roll back every delete");
}

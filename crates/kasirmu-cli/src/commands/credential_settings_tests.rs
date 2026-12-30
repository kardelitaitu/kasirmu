//! Tests for the LAN TLS identity rows in the live-settings census
//! (ADR-88 D3), sibling of `credential_settings.rs`.

use super::*;
use rusqlite::Connection;

fn conn_with(rows: &[(&str, &str)]) -> Connection {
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

/// The sealed LAN TLS private key is ASKED through its family: a real
/// ciphertext reads Encrypted (never the false CLEARTEXT headline a
/// missing family arm produces), a plaintext PEM reads Invalid — the
/// family is sealed from birth, so plaintext is corruption, not a
/// legacy row — and the public certificate is not a credential row at
/// all, so the census does not list it.
#[test]
fn lan_tls_key_is_asked_and_plaintext_pem_is_invalid_not_legacy() {
    let pem = "-----BEGIN PRIVATE KEY-----\nsynthetic\n-----END PRIVATE KEY-----\n";
    let sealed = kasirmu_core::crypto::encrypt_lan_tls_key(pem).expect("seal");

    let conn = conn_with(&[
        (keys::LOCAL_API_LAN_TLS_KEY, &sealed),
        (
            keys::LOCAL_API_LAN_TLS_CERT,
            "-----BEGIN CERTIFICATE-----\nsynthetic\n-----END CERTIFICATE-----\n",
        ),
    ]);
    let rows = scan_credential_settings(&conn).expect("census runs");
    assert_eq!(
        rows.len(),
        1,
        "only the private key is a credential row: {rows:?}"
    );
    assert_eq!(rows[0].key, keys::LOCAL_API_LAN_TLS_KEY);
    assert_eq!(rows[0].forms, vec![(StoredForm::Encrypted, 1)]);
    assert_eq!(total_cleartext_rows(&rows), 0);

    let conn = conn_with(&[(keys::LOCAL_API_LAN_TLS_KEY, pem)]);
    let rows = scan_credential_settings(&conn).expect("census runs");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "sealed from birth: a plaintext PEM is invalid, never legacy plaintext"
    );
    assert_eq!(total_cleartext_rows(&rows), 0);
}

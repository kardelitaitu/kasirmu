use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

#[test]
fn get_returns_none_for_missing() {
    let conn = fresh();
    assert!(SettingsService::get(&conn, "missing").unwrap().is_none());
}

#[test]
fn set_and_get_roundtrip() {
    let conn = fresh();
    SettingsService::set(&conn, "color", "blue").unwrap();
    let val = SettingsService::get(&conn, "color").unwrap().unwrap();
    assert_eq!(val, "blue");
}

#[test]
fn set_overwrites() {
    let conn = fresh();
    SettingsService::set(&conn, "k", "old").unwrap();
    SettingsService::set(&conn, "k", "new").unwrap();
    assert_eq!(SettingsService::get(&conn, "k").unwrap().unwrap(), "new");
}

/// The service facade is a door of its own: the repository's credential
/// and malformed-key refusals must reach service callers unchanged, not
/// be bypassed or softened into a silent no-op at this layer.
#[test]
fn service_refuses_credential_and_malformed_keys() {
    let conn = fresh();
    let secret = kasirmu_core::settings::keys::SECRET_KEY_DENY_LIST[0];
    for key in [secret, "", "   ", " store.name", "store.name "] {
        let err = SettingsService::set(&conn, key, "sk_live_cleartext_value")
            .expect_err("service write must refuse credential/malformed keys");
        assert!(
            matches!(err, SettingsError::Validation { field: "key", .. }),
            "expected validation refusal for {key:?}, got {err:?}"
        );
        assert!(
            !format!("{err}").contains("sk_live_cleartext_value"),
            "refusal must never echo the value"
        );
        assert!(
            SettingsService::get(&conn, key).is_err(),
            "service read must refuse credential/malformed key {key:?}"
        );
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 0, "no refused write may land through the service");
    // An ordinary key still round-trips through the same door.
    SettingsService::set(&conn, "store.name", "Toko").unwrap();
    assert_eq!(
        SettingsService::get(&conn, "store.name")
            .unwrap()
            .as_deref(),
        Some("Toko")
    );
}

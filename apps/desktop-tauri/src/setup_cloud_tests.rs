use super::derive_sync_url_from_attested_origin;

fn stored_sync_url(conn: &rusqlite::Connection) -> Option<String> {
    kasirmu_core::Settings::get_sync_server_url(conn).unwrap()
}

#[test]
fn no_attested_origin_writes_no_sync_url() {
    // Offline first boot: the cascade attests nothing. Persisting the
    // compiled default (or a transient env override) here would freeze
    // it as the sync URL, and `derive_sync_url_if_unset` would then
    // refuse every later boot's attested fallback — the migration
    // ADR #55 exists for could never reach sync.
    let conn = kasirmu_core::migrations::fresh_db();
    assert_eq!(stored_sync_url(&conn), None);

    let written = derive_sync_url_from_attested_origin(&conn, None).unwrap();

    assert!(!written, "nothing attested, so nothing may be derived");
    assert_eq!(stored_sync_url(&conn), None);
}

#[test]
fn attested_origin_is_persisted_when_sync_url_unset() {
    let conn = kasirmu_core::migrations::fresh_db();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu")).unwrap();

    assert!(written);
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://fallback.kasir.mu".to_string())
    );
}

#[test]
fn attested_origin_never_overwrites_an_operator_sync_url() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set_sync_server_url(&conn, "https://sync.example.test").unwrap();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu")).unwrap();

    assert!(!written);
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://sync.example.test".to_string())
    );
}

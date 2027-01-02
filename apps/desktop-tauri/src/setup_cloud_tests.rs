use super::{configure, derive_sync_url_from_attested_origin};
use crate::state::AppState;
use tauri::Manager as _;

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

    let written = derive_sync_url_from_attested_origin(&conn, None, false).unwrap();

    assert!(!written, "nothing attested, so nothing may be derived");
    assert_eq!(stored_sync_url(&conn), None);
}

#[test]
fn attested_origin_is_persisted_when_sync_url_unset() {
    let conn = kasirmu_core::migrations::fresh_db();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu"), false)
            .unwrap();

    assert!(written);
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://fallback.kasir.mu".to_string())
    );
}

#[test]
fn attested_origin_derivation_never_enables_sync() {
    // Deriving the URL must not flip `enabled`: the status probe asks a
    // public endpoint, so an install with a derived URL but no working
    // credential would draw a green pill over failing pushes if this
    // write also enabled sync. The URL alone starts nothing; enabling
    // stays with the linking path that supplies a credential.
    let conn = kasirmu_core::migrations::fresh_db();
    assert!(!kasirmu_core::Settings::is_sync_enabled(&conn).unwrap());

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu"), false)
            .unwrap();

    assert!(written);
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://fallback.kasir.mu".to_string())
    );
    assert!(
        !kasirmu_core::Settings::is_sync_enabled(&conn).unwrap(),
        "deriving a sync URL must never enable sync without a credential"
    );
}

#[test]
fn attested_origin_never_overwrites_an_operator_sync_url() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set_sync_server_url(&conn, "https://sync.example.test").unwrap();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu"), false)
            .unwrap();

    assert!(!written);
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://sync.example.test".to_string())
    );
}

#[test]
fn debug_build_never_persists_the_attested_production_origin() {
    // A debug build owns its sync URL through the loopback
    // auto-provision above: it only provisions while no URL is
    // configured, so persisting the attested production origin here
    // races it — if attestation lands first, auto-provision sees a
    // configured URL and skips on this and every later boot, and the
    // dev install is left pointed at production (sync disabled, no
    // credential) instead of the local stack. Attestation still
    // caches the origin for the license path; only the sync-URL
    // write is release-only.
    let conn = kasirmu_core::migrations::fresh_db();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://license.kasir.mu"), true)
            .unwrap();

    assert!(!written, "a debug build must not derive a sync URL");
    assert_eq!(stored_sync_url(&conn), None);
}

#[test]
fn attested_origin_derivation_surfaces_a_database_error() {
    // `configure` only warns (and leaves sync settings untouched) when
    // this helper returns `Err`. Swallowing a settings-table failure as
    // `Ok(false)` would make a broken database indistinguishable from
    // "nothing to derive", so the failure must surface to the caller.
    // A bare in-memory connection has no settings table at all.
    let conn = rusqlite::Connection::open_in_memory().unwrap();

    let result =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu"), false);

    assert!(
        result.is_err(),
        "a database failure during derivation must not read as no-op"
    );
}

#[test]
fn gated_off_derivation_never_touches_the_database() {
    // The debug-build and no-attestation gates are decided before any
    // settings access: neither may consult (or fail on) the database.
    // A bare in-memory connection has no settings table, so any access
    // would error instead of returning the gated-off `Ok(false)`.
    let conn = rusqlite::Connection::open_in_memory().unwrap();

    assert_eq!(
        derive_sync_url_from_attested_origin(&conn, Some("https://license.kasir.mu"), true)
            .unwrap(),
        false,
        "a debug build must short-circuit before the database"
    );
    assert_eq!(
        derive_sync_url_from_attested_origin(&conn, None, false).unwrap(),
        false,
        "no attested origin must short-circuit before the database"
    );
}

#[test]
fn attested_origin_derives_over_a_whitespace_only_stored_sync_url() {
    // Clearing the sync URL in Settings stores the field verbatim, so a
    // whitespace-only row is a reachable "unconfigured" state, not an
    // operator choice. It must read as unset here: if derivation treated
    // any present row as configured, that install would stay pointed at
    // blanks forever and the attested fallback could never derive -- the
    // ADR #55 migration silently never reaching sync.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set_sync_server_url(&conn, "   ").unwrap();

    let written =
        derive_sync_url_from_attested_origin(&conn, Some("https://fallback.kasir.mu"), false)
            .unwrap();

    assert!(
        written,
        "a whitespace-only URL is unset, so derivation must write"
    );
    assert_eq!(
        stored_sync_url(&conn),
        Some("https://fallback.kasir.mu".to_string())
    );
}

#[test]
fn configure_wires_the_cloud_phases_over_a_mock_runtime() {
    // The whole boot phase is spawn-and-return: the auto-provision, the
    // attestation cascade and both sync daemons are handed to the
    // startup runtime, so a mock runtime reaches every line without a
    // window. In debug builds the auto-provision task is compiled in and
    // is cancelled when the test runtime drops; nothing here waits on it.
    let state = AppState::for_test_with_conn(kasirmu_core::migrations::fresh_db());
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app).expect("configure wires the cloud phases");

    assert!(
        app.try_state::<AppState>().is_some(),
        "the state must still be managed after the cloud phases are wired"
    );
}

#[test]
fn configure_survives_an_unreadable_settings_table() {
    // The derive step warns and moves on when the settings table cannot be
    // read: a broken profile must not stop the boot, and the failure must be
    // visible in the log rather than swallowed.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    let state = AppState::for_test_with_conn(conn);
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app).expect("a broken settings table must not fail the boot");
    assert!(app.try_state::<AppState>().is_some());
}

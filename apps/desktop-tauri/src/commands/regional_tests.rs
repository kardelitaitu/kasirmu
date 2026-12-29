//! Desktop regional shim tests — the three regional-configuration doors.
//!
//! `regional.rs` delegates to `kasirmu_bridge::regional`, which carries
//! its own suite for the gate order, provenance walk and core
//! validation. Nothing on this shell called any of the three commands,
//! so the wiring each shim exists for was assumed rather than
//! exercised: `location_id` and `session_token` are both plain strings
//! on the read/profile doors (a swapped pair would still compile), the
//! write door interleaves the config payload between them, and the
//! `BridgeError` -> `AppError` mapping must keep PermissionDenied,
//! InvalidSession and the typed Core sub-kinds distinct at the IPC
//! boundary. These cases drive the REAL commands through a mock Tauri
//! app against a provisioned store, following the LAN-peer shim suite.

use super::*;
use kasirmu_core::CoreErrorKind;
use kasirmu_core::migrations;
use kasirmu_core::regional::ConfigScope;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const EDITOR: &str = "tok-regional-editor";
const READER: &str = "tok-regional-reader";
const NEITHER: &str = "tok-regional-neither";
const TRASHED: &str = "tok-regional-trashed";
const STORE: &str = "store-a";
/// The provisioned baseline's location id. Deliberately unlike every
/// session token above, so a location/token argument swap in a shim
/// resolves no session and fails these cases instead of passing.
const LOCATION: &str = "default";

fn regional_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-regional-editor', 'Regional Editor', '[\"settings:read\",\"settings:edit\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-regional-reader', 'Regional Reader', '[\"settings:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-regional-neither', 'Regional Neither', '[\"sales:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-regional-editor', 'regional-editor', 'hash', 'Editor', 'role-regional-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-regional-reader', 'regional-reader', 'hash', 'Reader', 'role-regional-reader', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-regional-neither', 'regional-neither', 'hash', 'Neither', 'role-regional-neither', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-regional-trashed', 'regional-trashed', 'hash', 'Trashed', 'role-regional-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        // Trashed after login: deleted_at set, is_active still 1. The
        // session below stays in the map exactly as a live login's
        // would until eviction; the permission gate must still refuse.
        conn.execute(
            "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' \
             WHERE id = 'user-regional-trashed'",
            [],
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (EDITOR, "user-regional-editor", "role-regional-editor"),
            (READER, "user-regional-reader", "role-regional-reader"),
            (NEITHER, "user-regional-neither", "role-regional-neither"),
            (TRASHED, "user-regional-trashed", "role-regional-editor"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-regional".to_string(),
                    STORE.to_string(),
                    "inst-regional".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn jakarta_config() -> SetRegionalConfig {
    SetRegionalConfig {
        locale: "id-ID".into(),
        timezone: "Asia/Makassar".into(),
        currency: "idr".into(),
        country_code: "id".into(),
    }
}

#[tokio::test]
async fn the_editor_writes_and_the_read_and_profile_doors_agree() {
    let (app, _dir) = regional_app();

    let written = set_regional_config_scoped(
        LOCATION.into(),
        jakarta_config(),
        EDITOR.into(),
        app.state(),
    )
    .await
    .unwrap_or_else(|e| panic!("editor must write regional config: {e:?}"));
    assert_eq!(written.location_id, LOCATION);
    assert_eq!(written.locale.value, "id-ID");
    assert_eq!(written.locale.scope, ConfigScope::Location);
    // The stored IANA name rides back verbatim (ADR #48), never an offset.
    assert_eq!(written.timezone.value, "Asia/Makassar");
    assert_eq!(written.timezone.scope, ConfigScope::Location);
    // Lowercase wire axes are normalised by core, not stored as sent.
    assert_eq!(written.currency.value, "IDR");
    assert_eq!(written.country_code.as_deref(), Some("ID"));

    // The write persisted: a plain read returns the same effective
    // config, not merely the write's read-after-write echo.
    let read = get_regional_config_scoped(LOCATION.into(), READER.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("reader must read regional config: {e:?}"));
    assert_eq!(read, written);

    // The cold-boot profile door compiles the same stored row.
    let profile = get_active_market_profile_scoped(LOCATION.into(), READER.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("reader must load market profile: {e:?}"));
    assert_eq!(profile.location_id, LOCATION);
    assert_eq!(profile.currency, "IDR");
    assert_eq!(profile.timezone, "Asia/Makassar");
}

#[tokio::test]
async fn read_only_and_ungranted_sessions_are_refused_at_the_right_doors() {
    let (app, _dir) = regional_app();

    // settings:read opens both read doors but not the write door, and
    // the refused write leaves the seeded row untouched.
    assert!(
        get_regional_config_scoped(LOCATION.into(), READER.into(), app.state())
            .await
            .is_ok(),
        "settings:read must read regional config"
    );
    assert!(
        get_active_market_profile_scoped(LOCATION.into(), READER.into(), app.state())
            .await
            .is_ok(),
        "settings:read must load the market profile"
    );
    assert!(matches!(
        set_regional_config_scoped(
            LOCATION.into(),
            jakarta_config(),
            READER.into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));

    // A session holding neither settings key is refused everywhere,
    // typed PermissionDenied rather than InvalidSession or Internal.
    for result in [
        get_regional_config_scoped(LOCATION.into(), NEITHER.into(), app.state())
            .await
            .map(|_| ()),
        get_active_market_profile_scoped(LOCATION.into(), NEITHER.into(), app.state())
            .await
            .map(|_| ()),
        set_regional_config_scoped(
            LOCATION.into(),
            jakarta_config(),
            NEITHER.into(),
            app.state(),
        )
        .await
        .map(|_| ()),
    ] {
        assert!(matches!(result, Err(AppError::PermissionDenied(_))));
    }

    let read = get_regional_config_scoped(LOCATION.into(), EDITOR.into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        read.timezone.value, "UTC",
        "refused writes must not move the seeded row"
    );
    assert_eq!(read.currency.value, "USD");
}

#[tokio::test]
async fn a_trashed_but_active_editor_is_refused_and_changes_nothing() {
    let (app, _dir) = regional_app();

    // The holder's role grants settings:read + settings:edit and the
    // session is still in the map, but the account row is trashed:
    // every door must refuse as a permission denial, not act on the
    // stale session.
    for result in [
        get_regional_config_scoped(LOCATION.into(), TRASHED.into(), app.state())
            .await
            .map(|_| ()),
        get_active_market_profile_scoped(LOCATION.into(), TRASHED.into(), app.state())
            .await
            .map(|_| ()),
        set_regional_config_scoped(
            LOCATION.into(),
            jakarta_config(),
            TRASHED.into(),
            app.state(),
        )
        .await
        .map(|_| ()),
    ] {
        assert!(matches!(result, Err(AppError::PermissionDenied(_))));
    }

    let read = get_regional_config_scoped(LOCATION.into(), EDITOR.into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.timezone.value, "UTC");
    assert_eq!(read.currency.value, "USD");
}

#[tokio::test]
async fn dead_sessions_unknown_locations_and_invalid_axes_refuse_typed() {
    let (app, _dir) = regional_app();

    // Unknown tokens refuse as InvalidSession on every door — the UI
    // must read these as "log in again", not as a permission denial.
    for result in [
        get_regional_config_scoped(LOCATION.into(), "bogus-token".into(), app.state())
            .await
            .map(|_| ()),
        get_active_market_profile_scoped(LOCATION.into(), "bogus-token".into(), app.state())
            .await
            .map(|_| ()),
        set_regional_config_scoped(
            LOCATION.into(),
            jakarta_config(),
            "bogus-token".into(),
            app.state(),
        )
        .await
        .map(|_| ()),
    ] {
        assert!(matches!(result, Err(AppError::InvalidSession)));
    }

    // A typo'd location is a typed NotFound on both read doors, never
    // an invented default config for a location that does not exist.
    for result in [
        get_regional_config_scoped("no-such-location".into(), EDITOR.into(), app.state())
            .await
            .map(|_| ()),
        get_active_market_profile_scoped("no-such-location".into(), EDITOR.into(), app.state())
            .await
            .map(|_| ()),
    ] {
        match result {
            Err(AppError::Core { sub_kind, .. }) => {
                assert!(matches!(sub_kind, CoreErrorKind::NotFound), "{sub_kind:?}");
            }
            other => panic!("expected typed NotFound rejection, got: {other:?}"),
        }
    }

    // A timezone outside the ADR #48 contract is a typed Validation
    // refusal from core, and no axis of the payload is persisted.
    let refused = set_regional_config_scoped(
        LOCATION.into(),
        SetRegionalConfig {
            timezone: "Europe/Berlin".into(),
            ..jakarta_config()
        },
        EDITOR.into(),
        app.state(),
    )
    .await;
    match refused {
        Err(AppError::Core { sub_kind, .. }) => {
            assert!(
                matches!(sub_kind, CoreErrorKind::Validation),
                "{sub_kind:?}"
            );
        }
        other => panic!("expected typed Validation rejection, got: {other:?}"),
    }
    let read = get_regional_config_scoped(LOCATION.into(), EDITOR.into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.timezone.value, "UTC");
    assert_eq!(read.currency.value, "USD");
    assert_eq!(read.locale.value, "en-US");
}

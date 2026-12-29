//! Tests for the desktop exchange-rate commands (global + session-scoped).

use super::*;

use kasirmu_core::migrations;
use tauri::Manager as _;

fn args(from: &str, to: &str, rate: i64, date: Option<&str>) -> CreateExchangeRateArgs {
    CreateExchangeRateArgs {
        from_currency: from.into(),
        to_currency: to.into(),
        rate_millionths: rate,
        effective_date: date.map(str::to_owned),
        source: None,
    }
}

/// Seed the two ISO currencies the FKs require. The squashed SQLite init
/// creates the table but seeds no rows (the PG twin does), so every fixture
/// that writes a rate has to supply its own codes.
fn seed_currencies(conn: &rusqlite::Connection) {
    for (code, numeric, name, exponent, symbol) in [
        ("USD", 840, "US Dollar", 2, "$"),
        ("IDR", 360, "Indonesian Rupiah", 2, "Rp"),
    ] {
        conn.execute(
            "INSERT OR IGNORE INTO currencies (code, numeric_code, name, minor_exponent, symbol, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, '2026-07-31T00:00:00.000Z')",
            rusqlite::params![code, numeric, name, exponent, symbol],
        )
        .unwrap();
    }
}

fn seeded_state() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    seed_currencies(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    for (id, role) in [("user-owner", "role-owner"), ("user-lite", "role-lite")] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, role],
        )
        .unwrap();
    }
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    // The scoped doors resolve the session store, so the store db needs the
    // same currency rows.
    let store = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    seed_currencies(&store.lock().unwrap());
    app
}

fn session(app: &tauri::App<tauri::test::MockRuntime>, token: &str, user: &str, role: &str) {
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
                "inst-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
}

#[test]
fn validate_adapter_refuses_the_three_cur05_cases() {
    let cases = [
        (args("USD", "USD", 1_000_000, None), "must differ"),
        (args("US", "IDR", 1_000_000, None), "ISO"),
        (args("USD", "IDR", 1_000_000, Some("31-12-2026")), "date"),
    ];
    for (case, expected) in cases {
        let refused = validate_create_rate_args(&case);
        assert!(
            matches!(&refused, Err(AppError::Invalid(message)) if message.to_lowercase().contains(&expected.to_lowercase())),
            "{case:?}: {refused:?}"
        );
    }
    validate_create_rate_args(&args("USD", "IDR", 1_000_000, Some("2026-12-31"))).unwrap();
    let zero = validate_create_rate_args(&args("USD", "IDR", 0, None));
    assert!(matches!(zero, Err(AppError::Invalid(_))));
}

#[tokio::test]
async fn legacy_door_writes_the_global_catalog() {
    let app = seeded_state();
    let created = create_exchange_rate(
        args("USD", "IDR", 16_250_000, Some("2026-12-01")),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(created.from_currency, "USD");
    assert_eq!(created.to_currency, "IDR");
    assert_eq!(created.rate_millionths, 16_250_000);
}

#[tokio::test]
async fn scoped_doors_read_back_what_they_write() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");

    let created = create_exchange_rate_scoped(
        "owner-tok".into(),
        args("USD", "IDR", 16_250_000, Some("2026-12-01")),
        app.state(),
    )
    .await
    .unwrap();

    let listed = list_exchange_rates_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, created.id);

    let latest = list_latest_exchange_rates_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(latest.len(), 1, "one row per pair");

    let hit = get_latest_exchange_rate_scoped(
        "owner-tok".into(),
        "USD".into(),
        "IDR".into(),
        Some("2026-12-15".into()),
        app.state(),
    )
    .await
    .unwrap()
    .expect("the 12-01 rate is effective by 12-15");
    assert_eq!(hit.id, created.id);

    // Before the first effective date the repository deliberately falls
    // FORWARD to the earliest future rate (a rate added ahead of time is a
    // planned rate, not a missing one), so this still answers the same row.
    let before = get_latest_exchange_rate_scoped(
        "owner-tok".into(),
        "USD".into(),
        "IDR".into(),
        Some("2026-11-30".into()),
        app.state(),
    )
    .await
    .unwrap()
    .expect("the forward-looking fallback answers the planned rate");
    assert_eq!(before.id, created.id);

    let absent_pair = get_latest_exchange_rate_scoped(
        "owner-tok".into(),
        "IDR".into(),
        "USD".into(),
        Some("2026-12-15".into()),
        app.state(),
    )
    .await
    .unwrap();
    assert!(
        absent_pair.is_none(),
        "a pair with no rate at all answers None"
    );

    let malformed = get_latest_exchange_rate_scoped(
        "owner-tok".into(),
        "USD".into(),
        "IDR".into(),
        Some("15/12/2026".into()),
        app.state(),
    )
    .await;
    assert!(
        matches!(malformed, Err(AppError::Invalid(_))),
        "{malformed:?}"
    );

    delete_exchange_rate_scoped("owner-tok".into(), created.id, app.state())
        .await
        .unwrap();
    let after = list_exchange_rates_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(after.is_empty(), "the delete is scoped and lands");
}

#[tokio::test]
async fn scoped_doors_gate_on_settings_permissions() {
    let app = seeded_state();
    session(&app, "owner-tok", "user-owner", "role-owner");
    session(&app, "lite-tok", "user-lite", "role-lite");
    let created = create_exchange_rate_scoped(
        "owner-tok".into(),
        args("USD", "IDR", 16_250_000, Some("2026-12-01")),
        app.state(),
    )
    .await
    .unwrap();

    for refused in [
        list_exchange_rates_scoped("lite-tok".into(), app.state())
            .await
            .map(|_| ()),
        list_latest_exchange_rates_scoped("lite-tok".into(), app.state())
            .await
            .map(|_| ()),
        create_exchange_rate_scoped(
            "lite-tok".into(),
            args("USD", "IDR", 16_250_000, Some("2026-12-02")),
            app.state(),
        )
        .await
        .map(|_| ()),
        delete_exchange_rate_scoped("lite-tok".into(), created.id.clone(), app.state())
            .await
            .map(|_| ()),
        get_latest_exchange_rate_scoped(
            "lite-tok".into(),
            "USD".into(),
            "IDR".into(),
            None,
            app.state(),
        )
        .await
        .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(AppError::PermissionDenied(_))),
            "settings:read/edit is the gate: {refused:?}"
        );
    }

    let ghost = list_exchange_rates_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

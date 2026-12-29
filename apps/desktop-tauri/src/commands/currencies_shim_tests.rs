//! Command-level tests for the desktop currency doors.
//!
//! The bridge carries the bodies (and a suite); this file proves the
//! shell-side gate on `list_currencies_scoped`: the catalogue read is
//! no longer session-only. Payment UI reaches it with `sales:process`
//! (Staff), settings screens with `settings:read` (Manager/Admin/
//! Auditor); a session holding neither is refused before the store
//! catalogue is read.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const SALES: &str = "tok-currency-sales";
const SETTINGS: &str = "tok-currency-settings";
const NEITHER: &str = "tok-currency-neither";
const EDITOR: &str = "tok-currency-editor";
const STORE: &str = "store-a";

fn currency_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-currency-sales', 'Currency Sales', '[\"sales:process\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-currency-settings', 'Currency Settings', '[\"settings:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-currency-neither', 'Currency Neither', '[\"products:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-currency-editor', 'Currency Editor', '[\"settings:read\",\"settings:edit\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-currency-sales', 'currency-sales', 'hash', 'Sales', 'role-currency-sales', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-currency-settings', 'currency-settings', 'hash', 'Settings', 'role-currency-settings', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-currency-neither', 'currency-neither', 'hash', 'Neither', 'role-currency-neither', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-currency-editor', 'currency-editor', 'hash', 'Editor', 'role-currency-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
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
            (SALES, "user-currency-sales", "role-currency-sales"),
            (SETTINGS, "user-currency-settings", "role-currency-settings"),
            (NEITHER, "user-currency-neither", "role-currency-neither"),
            (EDITOR, "user-currency-editor", "role-currency-editor"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-currency".to_string(),
                    STORE.to_string(),
                    "inst-currency".to_string(),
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

#[tokio::test]
async fn list_currencies_scoped_requires_sales_process_or_settings_read() {
    let (app, _dir) = currency_state();

    // Both legitimate caller shapes keep working: payment UI
    // (sales:process, no settings grant) and settings screens
    // (settings:read, no sales grant).
    for token in [SALES, SETTINGS] {
        let rows = list_currencies_scoped(token.to_string(), app.state())
            .await
            .unwrap_or_else(|e| panic!("{token} must list currencies: {e:?}"));
        assert!(!rows.is_empty(), "{token} sees the seeded catalogue");
    }

    // A valid session holding neither key is refused: session alone
    // no longer suffices for the scoped catalogue read.
    assert!(matches!(
        list_currencies_scoped(NEITHER.to_string(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));

    // Unknown tokens still refuse as an invalid session, not a denial.
    assert!(matches!(
        list_currencies_scoped("bogus-token".to_string(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
}

#[tokio::test]
async fn currency_info_is_pure_and_refuses_a_malformed_code() {
    // No session, no database: the lookup is a static ISO table.
    let usd = currency_info("USD".to_string())
        .await
        .expect("USD is a currency");
    assert_eq!(usd.code, "USD");
    assert_eq!(usd.exponent, 2, "USD has two minor-unit digits");

    let idr = currency_info("IDR".to_string())
        .await
        .expect("IDR is a currency");
    // The table records IDR's exponent as 0, not the ISO 2: the rupiah has
    // no circulating sub-unit, and the money code treats a stored value
    // without decimals as the norm here rather than an exception.
    assert_eq!(idr.exponent, 0);

    // A well-formed but unknown code is accepted (the parse is a SHAPE
    // check); only a malformed code is refused.
    let unknown = currency_info("ZZZ".to_string())
        .await
        .expect("shape-only parse");
    assert_eq!(unknown.code, "ZZZ");

    let bad = currency_info("US".to_string()).await;
    let text = format!("{bad:?}");
    assert!(bad.is_err(), "{text}");
    assert!(text.contains("invalid currency code"), "{text}");
}

#[tokio::test]
async fn the_scoped_default_currency_doors_round_trip_and_validate() {
    let (app, _dir) = currency_state();
    let state = app.state::<AppState>();

    // A store with no explicit default reads None (the seed does not set one).
    let before = get_default_currency_scoped(EDITOR.to_string(), state.clone())
        .await
        .expect("the editor may read the store default");
    assert!(before.is_none(), "no default was ever set: {before:?}");

    set_default_currency_scoped(
        EDITOR.to_string(),
        SetDefaultCurrencyArgs { code: "IDR".into() },
        state.clone(),
    )
    .await
    .expect("the editor holds settings:edit");

    let after = get_default_currency_scoped(EDITOR.to_string(), state.clone())
        .await
        .expect("the write is visible to the same store");
    assert_eq!(after.as_deref(), Some("IDR"));

    // Validation runs BEFORE the permission gate: a malformed code is
    // refused as Invalid even for a caller who holds settings:edit. Note a
    // WELL-FORMED unknown code ("ZZZ") parses: the parse is a shape check
    // (three uppercase letters), not an ISO membership check.
    let bad = set_default_currency_scoped(
        EDITOR.to_string(),
        SetDefaultCurrencyArgs { code: "US".into() },
        state.clone(),
    )
    .await;
    assert!(matches!(bad, Err(AppError::Invalid(_))), "{bad:?}");

    // A settings:read-only caller may read but not write.
    let read_only = get_default_currency_scoped(SETTINGS.to_string(), state.clone()).await;
    assert_eq!(read_only.unwrap().as_deref(), Some("IDR"));

    let refused = set_default_currency_scoped(
        SETTINGS.to_string(),
        SetDefaultCurrencyArgs { code: "USD".into() },
        state.clone(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );

    // The unscoped twin reads the GLOBAL database, which holds no default
    // of its own, so it must NOT see the store's IDR - that split is the
    // reason the scoped pair exists.
    let global = get_default_currency(state.clone())
        .await
        .expect("the unscoped read answers");
    assert_ne!(
        global.as_deref(),
        Some("IDR"),
        "the global db is a different scope"
    );
}

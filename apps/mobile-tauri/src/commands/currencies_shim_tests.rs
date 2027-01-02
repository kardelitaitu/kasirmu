//! Command-level tests for the tablet currency doors.
//!
//! The bridge carries the bodies (and a suite); this file proves the
//! shell-side gate on `list_currencies_scoped`: the catalogue read is
//! no longer session-only. Payment UI reaches it with `sales:process`
//! (Staff), settings screens with `settings:read` (Manager/Admin/
//! Auditor); a session holding neither is refused before the store
//! catalogue is read. Tablet twin of the desktop suite that landed
//! with the desktop gate.

use super::*;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const SALES: &str = "tok-currency-sales";
const SETTINGS: &str = "tok-currency-settings";
const NEITHER: &str = "tok-currency-neither";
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
                ('role-currency-settings', 'Currency Settings', '[\"settings:read\",\"settings:edit\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-currency-neither', 'Currency Neither', '[\"products:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-currency-sales', 'currency-sales', 'hash', 'Sales', 'role-currency-sales', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-currency-settings', 'currency-settings', 'hash', 'Settings', 'role-currency-settings', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-currency-neither', 'currency-neither', 'hash', 'Neither', 'role-currency-neither', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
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
async fn set_default_currency_scoped_writes_the_store_default() {
    let (app, _dir) = currency_state();
    set_default_currency_scoped(
        SETTINGS.to_string(),
        SetDefaultCurrencyArgs { code: "EUR".into() },
        app.state(),
    )
    .await
    .expect("store default currency write");
    assert_eq!(
        get_default_currency_scoped(SETTINGS.to_string(), app.state())
            .await
            .unwrap(),
        Some("EUR".into())
    );
}

#[tokio::test]
async fn get_default_currency_scoped_reads_the_store_default() {
    let (app, _dir) = currency_state();
    let value = get_default_currency_scoped(SETTINGS.to_string(), app.state())
        .await
        .expect("store default currency read");
    assert_eq!(value, None);
}

#[tokio::test]
async fn list_currencies_scoped_requires_sales_process_or_settings_read() {
    let info = currency_info("USD".into()).await.expect("currency lookup");
    assert_eq!(info.code, "USD");
    assert_eq!(info.exponent, 2);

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

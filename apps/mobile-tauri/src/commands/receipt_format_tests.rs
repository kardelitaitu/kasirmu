//! Tests for the tablet receipt format commands (receipt-format axis).

use super::*;
use crate::state::AppState;
use kasirmu_core::db::Store;
use kasirmu_core::db::receipt_formats::ReceiptSource;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager;

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn flow_state(conn: rusqlite::Connection) -> AppState {
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    let path = temp_dir.keep();
    state.db_manager = StoreDatabaseManager::new(path, migrations::ALL);
    // ADR #56 §2.6: a store database is created by MIGRATIONS ONLY, so it is UNPROVISIONED —
    // no `default` location, no legal entity, no `default-*` instances. Every fixture that
    // comes through here drives a provisioned store, so the baseline is rebuilt where the
    // database is created, for the ids these fixtures name.
    for id in ["default", "store-a"] {
        if let Ok(store_conn) = state.db_manager.open_store(id) {
            let db = store_conn.lock().unwrap();
            kasirmu_core::migrations::seed_provisioned_baseline(&db);
        }
    }
    state
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn owner_session(state: &AppState, token: &str) {
    state.session_store.write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn read_falls_back_to_legacy_keys_with_legacy_provenance() {
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    let state = flow_state(conn);
    owner_session(&state, "owner-tok");
    // Legacy keys live in the STORE db (the one resolve_scope opens), not
    // the global db.
    {
        let store_conn = state.db_manager.open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        platform_core::settings::Settings::set(&guard, "receipt.footer", "legacy footer").unwrap();
    }
    let app = mock_app(state);

    let eff = get_receipt_format_scoped(
        Some("term-1".into()),
        Some("loc-1".into()),
        "owner-tok".into(),
        app.state(),
    )
    .await
    .unwrap();

    assert_eq!(eff.content_source, ReceiptSource::Legacy);
    assert_eq!(eff.content.as_ref().unwrap().footer_text, "legacy footer");
}

#[tokio::test]
async fn layout_write_scopes_to_the_store_location_and_readback_agrees() {
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    let state = flow_state(conn);
    owner_session(&state, "owner-tok");
    let app = mock_app(state);

    let eff = set_receipt_layout_scoped(
        ReceiptLayoutArgs {
            paper_width_mm: Some(58),
            margin_top_mm: Some(2),
            margin_bottom_mm: Some(1),
            margin_left_mm: Some(0),
            margin_right_mm: Some(0),
            show_logo: Some(false),
            print_copies: Some(2),
            show_table_number: Some(false),
            footer_note: Some("counter copy".into()),
        },
        "loc-1".into(),
        "owner-tok".into(),
        app.state(),
    )
    .await
    .unwrap();

    assert_eq!(eff.layout_source, ReceiptSource::Workspace);
    assert_eq!(eff.layout.paper_width_mm, Some(58));

    let again =
        get_receipt_format_scoped(None, Some("loc-1".into()), "owner-tok".into(), app.state())
            .await
            .unwrap();
    assert_eq!(again.layout.paper_width_mm, Some(58));
}

#[tokio::test]
async fn denies_staff_without_settings_edit() {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite User', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let state = flow_state(conn);
    state.session_store.write().unwrap().insert(
        "lite-tok".into(),
        SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = mock_app(state);

    let result = set_receipt_layout_scoped(
        ReceiptLayoutArgs {
            paper_width_mm: Some(80),
            margin_top_mm: None,
            margin_bottom_mm: None,
            margin_left_mm: None,
            margin_right_mm: None,
            show_logo: None,
            print_copies: None,
            show_table_number: None,
            footer_note: None,
        },
        "loc-1".into(),
        "lite-tok".into(),
        app.state(),
    )
    .await;

    assert!(matches!(result, Err(AppError::PermissionDenied(_))));
}

#[tokio::test]
async fn content_write_targets_the_linked_entity_and_readback_agrees() {
    let conn = migrations::fresh_db();
    // ADR #56 §2.6: `fresh_db()` is deliberately UNPROVISIONED, so the seeded default
    // location, the `default-*` instances, the legal entity and the free tenant_subscription
    // row are written by provisioning now. This fixture drives a PROVISIONED store, so it
    // rebuilds the baseline the migration chain used to seed (same call the rest of the
    // suite uses for a provisioned store: crates/kasirmu-bridge/src/testing.rs).
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    let state = flow_state(conn);
    owner_session(&state, "owner-tok");
    // The migrations seed location 'default' with its own legal entity;
    // make it primary so the write path resolves that entity.
    {
        let store_conn = state.db_manager.open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute(
                "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
                [],
            )
            .unwrap();
    }
    let app = mock_app(state);

    let eff = set_receipt_content_scoped(
        ReceiptContentArgs {
            required_fields: vec!["store_name".into(), "tax_id".into(), "total".into()],
            footer_text: "statutory footer".into(),
            show_tax: true,
            show_currency: false,
            decimal_separator: "comma".into(),
            tax_id_label: None,
            tax_regime: None,
        },
        "owner-tok".into(),
        app.state(),
    )
    .await
    .unwrap();

    assert_eq!(eff.content_source, ReceiptSource::Entity);
    assert_eq!(
        eff.content.as_ref().unwrap().footer_text,
        "statutory footer"
    );
    assert_eq!(eff.content.as_ref().unwrap().required_fields.len(), 3);

    let again = get_receipt_format_scoped(None, None, "owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(again.content_source, ReceiptSource::Entity);
    assert_eq!(again.content.as_ref().unwrap().decimal_separator, "comma");
}

#[tokio::test]
async fn content_write_fails_closed_without_a_linked_entity() {
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    let state = flow_state(conn);
    // The precondition is a store with NO entity linked; the baseline the shared fixture
    // rebuilds links one, so it is unlinked here rather than letting this leg assert a
    // failure the setup no longer causes.
    {
        let store_conn = state.db_manager.open_store("default").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "UPDATE locations SET legal_entity_id = NULL WHERE id = 'default'",
            [],
        )
        .unwrap();
    }
    owner_session(&state, "owner-tok");
    let app = mock_app(state);

    let result = set_receipt_content_scoped(
        ReceiptContentArgs {
            required_fields: vec![],
            footer_text: "orphan".into(),
            show_tax: true,
            show_currency: false,
            decimal_separator: "dot".into(),
            tax_id_label: None,
            tax_regime: None,
        },
        "owner-tok".into(),
        app.state(),
    )
    .await;

    assert!(result.is_err());
}

/// ADR #47 parity with the bridge doors the desktop shell delegates
/// to: `settings:edit` on the session alone does not authorise
/// writing a sibling location's workspace layout layer, nor the
/// statutory content of a primary location outside the caller's
/// assignment. The covering location writes normally on both doors.
#[tokio::test]
async fn receipt_writes_deny_locations_outside_the_assignment() {
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-elsewhere', 'elsewhere', 'hash', 'Elsewhere', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-owner', 'role-owner', 'global', 'all', 'all', 'location', 'default'),
                ('user-elsewhere', 'role-owner', 'global', 'all', 'all', 'location', 'elsewhere-location');",
    )
    .unwrap();
    let state = flow_state(conn);
    owner_session(&state, "owner-tok");
    state.session_store.write().unwrap().insert(
        "elsewhere-tok".into(),
        SessionContext::new(
            "user-elsewhere".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    {
        let store_conn = state.db_manager.open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute(
                "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
                [],
            )
            .unwrap();
    }
    let app = mock_app(state);
    let layout = || ReceiptLayoutArgs {
        paper_width_mm: Some(80),
        margin_top_mm: None,
        margin_bottom_mm: None,
        margin_left_mm: None,
        margin_right_mm: None,
        show_logo: None,
        print_copies: None,
        show_table_number: None,
        footer_note: Some("sibling write".into()),
    };

    // The owner's assignment covers 'default' only: naming a sibling
    // workspace layer must deny, the covered layer must write.
    let sibling = set_receipt_layout_scoped(
        layout(),
        "sibling-location".into(),
        "owner-tok".into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(sibling, Err(AppError::PermissionDenied(_))),
        "a sibling workspace layer write must deny: {sibling:?}"
    );
    set_receipt_layout_scoped(layout(), "default".into(), "owner-tok".into(), app.state())
        .await
        .unwrap();

    // Statutory content resolves through the primary location
    // ('default'): a caller assigned elsewhere must deny even though
    // they hold settings:edit; the covered caller writes.
    let content = || ReceiptContentArgs {
        required_fields: vec!["store_name".into()],
        footer_text: "statutory footer".into(),
        show_tax: true,
        show_currency: false,
        decimal_separator: "comma".into(),
        tax_id_label: None,
        tax_regime: None,
    };
    let elsewhere =
        set_receipt_content_scoped(content(), "elsewhere-tok".into(), app.state()).await;
    assert!(
        matches!(elsewhere, Err(AppError::PermissionDenied(_))),
        "statutory content outside the assignment must deny: {elsewhere:?}"
    );
    set_receipt_content_scoped(content(), "owner-tok".into(), app.state())
        .await
        .unwrap();
}

use super::*;

#[test]
fn void_sale_args_deserialize() {
    // Wire keys are camelCase, matching the UI caller (ui/src/api/sales.ts
    // VoidSaleArgs: { saleId, userId, reason }) and the desktop shell —
    // the bridge DTO is the single wire definition. The old tablet-local
    // DTO accepted snake_case keys the UI never sends.
    let json = r#"{"saleId":"s1","userId":"u1","reason":"customer cancelled"}"#;
    let args: VoidSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s1");
    assert_eq!(args.user_id, "u1");
    assert_eq!(args.reason, "customer cancelled");
}

#[test]
fn void_sale_args_deserialize_camelcase() {
    // The bridge DTO accepts both casing conventions: tauri hands the
    // command whatever the UI sent, and the UI caller sends camelCase
    // (`loggedInvoke('void_sale_scoped', { sessionToken, args: { saleId,
    // reason } })` — ui/src/api/sales.ts voidSaleScoped), matching the
    // desktop wire. The old tablet-local DTO was snake_case-only and
    // failed this exact payload with "missing field `sale_id`".
    let json = r#"{"saleId":"s4","userId":"u4","reason":"duplicate entry"}"#;
    let args: VoidSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s4");
    assert_eq!(args.user_id, "u4");
    assert_eq!(args.reason, "duplicate entry");
}

#[test]
fn void_sale_args_debug() {
    let args = VoidSaleArgs {
        sale_id: "s2".into(),
        user_id: "u2".into(),
        reason: "wrong item".into(),
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("s2"));
    assert!(debug.contains("wrong item"));
}

#[test]
fn void_sale_args_deserialize_empty_reason() {
    let json = r#"{"saleId":"s3","userId":"u3","reason":""}"#;
    let args: VoidSaleArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "s3");
    assert_eq!(args.reason, "");
}

#[test]
fn void_sale_scoped_args_match_ui_wire() {
    // The regression this slice closes: the UI sends `{ saleId, reason }`
    // (camelCase) inside `args`. The re-exported bridge DTO must accept
    // that exact shape — snake_case-only input previously failed.
    let json = r#"{"saleId":"sale-99","reason":"customer changed mind"}"#;
    let args: VoidSaleScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.sale_id, "sale-99");
    assert_eq!(args.reason, "customer changed mind");
}

// ── Scoped door resolves the session store (Red-first) ─────────────
//
// POS checkout writes the session's store database
// (`store-<id>.sqlite` via `resolve_scope`); the global database is
// the identity roster. This door used to void against the GLOBAL
// database with a plain role check, so a sale made on this tablet
// was "not found" at void time (and, had a same-id sale existed in
// the global DB, the wrong store's sale would have been voided and
// its stock restored). The trashed-holder test pins that the
// delegated live-holder gate keeps refusing at this money/stock
// door. These tests seed the sale ONLY in the store database and
// the roster ONLY in the global one, which is the production split.

fn void_door_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    use kasirmu_core::db::Store;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;

    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at) VALUES
                ('user-void', 'voider', 'hash', 'Voider', 'role-owner', 1, NULL, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-void-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1, '2026-01-02T00:00:00.000Z', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store("store-a").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute_batch(
                "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
                    ('sale-void-1', 700, 'USD', 1, 'active', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user) in [
            ("tok-void-owner", "user-void"),
            ("tok-void-trashed", "user-void-trashed"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    "role-owner".to_string(),
                    "term-void".to_string(),
                    "store-a".to_string(),
                    "inst-void".to_string(),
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
    let _ = app.state::<AppState>();
    (app, dir)
}

fn void_args() -> VoidSaleScopedArgs {
    VoidSaleScopedArgs {
        sale_id: "sale-void-1".into(),
        reason: "customer changed mind".into(),
    }
}

fn store_sale_status(app: &tauri::App<tauri::test::MockRuntime>) -> String {
    use tauri::Manager as _;
    let state = app.state::<AppState>();
    let conn = state.db_manager.open_store("store-a").unwrap();
    let guard = conn.lock().unwrap();
    guard
        .query_row(
            "SELECT status FROM sales WHERE id = 'sale-void-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

#[tokio::test]
async fn scoped_void_answers_from_the_session_store_db() {
    use tauri::Manager as _;
    let (app, _dir) = void_door_state();
    let state = app.state::<AppState>();

    let voided = void_sale_scoped("tok-void-owner".into(), void_args(), state.clone())
        .await
        .expect("voiding a sale from the session store db must succeed");
    assert_eq!(voided.id, "sale-void-1");
    assert_eq!(voided.status, kasirmu_core::SaleStatus::Voided);
    assert_eq!(store_sale_status(&app), "voided");
}

#[tokio::test]
async fn scoped_void_refuses_a_trashed_holder() {
    use tauri::Manager as _;
    let (app, _dir) = void_door_state();
    let state = app.state::<AppState>();

    let refused = void_sale_scoped("tok-void-trashed".into(), void_args(), state.clone()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "a trashed-but-active holder must be refused at the void door: {refused:?}"
    );
    assert_eq!(
        store_sale_status(&app),
        "active",
        "the refused void must not persist"
    );
}

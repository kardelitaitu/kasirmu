//! Tests for the desktop void-sale shim.
//!
//! The door resolves the session store, enforces sales:void and delegates to
//! Store::void_sale, which flips the status, restores stock and writes the
//! audit row in ONE transaction. The fixture seeds a completed sale with no
//! line items, so the stock restore is a no-op and the status transition is
//! what the assertions read.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use tauri::Manager as _;

const STORE: &str = "store-a";

fn void_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-void-viewer', 'Viewer', 'No void grant', '[\"reports:view\"]',
                 '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z'),
                ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-void-viewer', 1, '2026-08-01T00:00:00.000Z', '2026-08-01T00:00:00.000Z');",
    )
    .unwrap();
    let state = AppState::for_test_with_conn(conn);
    let store = state.db_manager.open_store(STORE).unwrap();
    {
        let db = store.lock().unwrap();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
             VALUES ('sale-void-1', 'active', 25000, 'IDR', 0, '2026-12-29T00:00:00.000Z', '2026-12-29T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let mut sessions = state.session_store.write().unwrap();
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("viewer-token", "user-viewer", "role-void-viewer"),
    ] {
        sessions.insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                STORE.into(),
                "inst-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    }
    drop(sessions); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn args(reason: &str) -> VoidSaleScopedArgs {
    VoidSaleScopedArgs {
        sale_id: "sale-void-1".into(),
        reason: reason.into(),
    }
}

#[tokio::test]
async fn voiding_a_completed_sale_flips_it_and_the_second_call_refuses() {
    let app = void_app();
    let state = app.state::<AppState>();

    let voided = void_sale_scoped(
        "owner-token".into(),
        args("customer changed mind"),
        state.clone(),
    )
    .await
    .expect("the owner holds sales:void");
    assert_eq!(voided.id, "sale-void-1");
    let voided_status = format!("{:?}", voided.status).to_lowercase();
    assert!(
        voided_status.contains("void"),
        "the sale moved out of active: {voided_status}"
    );

    // The second attempt finds a sale that is no longer completed and must
    // refuse rather than re-run the stock restore.
    let again = void_sale_scoped("owner-token".into(), args("double tap"), state.clone()).await;
    let text = format!("{again:?}");
    assert!(again.is_err(), "{text}");
    assert!(
        text.contains("only active sales can be voided"),
        "the second call is refused for the status, not the permission: {text}"
    );

    let row: String = {
        let store = state.db_manager.open_store(STORE).unwrap();
        let db = store.lock().unwrap();
        db.query_row(
            "SELECT status FROM sales WHERE id = 'sale-void-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_ne!(row, "active", "the first void is the one that stuck: {row}");
}

#[tokio::test]
async fn voiding_refuses_a_viewer_a_ghost_and_an_unknown_sale() {
    let app = void_app();
    let state = app.state::<AppState>();

    let viewer = void_sale_scoped("viewer-token".into(), args("nope"), state.clone()).await;
    assert!(
        matches!(viewer, Err(AppError::PermissionDenied(_))),
        "{viewer:?}"
    );

    let ghost = void_sale_scoped("ghost-token".into(), args("nope"), state.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");

    let missing = void_sale_scoped(
        "owner-token".into(),
        VoidSaleScopedArgs {
            sale_id: "sale-none".into(),
            reason: "gone".into(),
        },
        state.clone(),
    )
    .await;
    let text = format!("{missing:?}");
    assert!(missing.is_err(), "{text}");
    assert!(
        !text.contains("InvalidSession"),
        "the owner is authenticated; only the sale is missing: {text}"
    );
}

#[tokio::test]
async fn voiding_a_locked_status_is_refused_before_any_write() {
    let app = void_app();
    let state = app.state::<AppState>();
    {
        let store = state.db_manager.open_store(STORE).unwrap();
        let db = store.lock().unwrap();
        db.execute(
            "UPDATE sales SET status = 'refunded' WHERE id = 'sale-void-1'",
            [],
        )
        .unwrap();
    }

    let refused = void_sale_scoped("owner-token".into(), args("late void"), state.clone()).await;
    let text = format!("{refused:?}");
    assert!(refused.is_err(), "{text}");
    assert!(text.contains("only active sales can be voided"), "{text}");

    let status: String = {
        let store = state.db_manager.open_store(STORE).unwrap();
        let db = store.lock().unwrap();
        db.query_row(
            "SELECT status FROM sales WHERE id = 'sale-void-1'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        status, "refunded",
        "a refused void leaves the sale untouched"
    );
}

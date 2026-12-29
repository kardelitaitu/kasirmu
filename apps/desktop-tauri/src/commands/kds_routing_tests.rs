//! Tests for the desktop KDS-routing command shim.
//!
//! The doors resolve the SESSION STORE and scope rules to the session's
//! restaurant (a Restaurant POS session falls back to its terminal_id), so
//! the fixture opens store-a and seeds a terminal there.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::kds::KdsRuleMatcher;
use kasirmu_core::migrations;
use tauri::Manager as _;

fn seeded_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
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
    let store = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = store.lock().unwrap();
    db.execute(
        "INSERT INTO terminals (id, name, device_id) VALUES ('terminal-1', 'Restaurant POS', 'dev-terminal-1')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-1', 'completed', 50000, 'IDR', 1, '2026-12-29T00:00:00.000Z', '2026-12-29T00:00:00.000Z')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO kds_orders (id, sale_id, status, items_summary, item_count, notes)
         VALUES ('order-1', 'sale-1', 'pending', '2x Nasi Goreng', 2, '')",
        [],
    )
    .unwrap();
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
                "restaurant-pos".into(),
                None,
                0,
            ),
        );
}

fn rule(priority: i64, value: &str, station: &str) -> KdsRoutingRuleInput {
    KdsRoutingRuleInput {
        priority,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: value.into(),
        target_station: station.into(),
        is_active: true,
    }
}

#[tokio::test]
async fn routing_rules_round_trip_for_the_session_restaurant() {
    let app = seeded_app();
    session(&app, "owner-token", "user-owner", "role-owner");
    let state = app.state::<AppState>();

    let empty = get_kds_routing_rules_scoped("owner-token".into(), state.clone())
        .await
        .expect("an unconfigured restaurant lists empty");
    assert!(empty.is_empty());

    let saved = save_kds_routing_rules_scoped(
        "owner-token".into(),
        vec![rule(1, "SKU-1", "Grill")],
        state.clone(),
    )
    .await
    .expect("the rule set is accepted");
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].priority, 1);
    assert_eq!(saved[0].target_station, "Grill");
    assert!(
        !saved[0].id.is_empty(),
        "the server assigns the id, the payload never carries one"
    );
    assert_eq!(
        saved[0].restaurant_pos_id, "terminal-1",
        "the restaurant scope comes from the session, not the payload"
    );

    let listed = get_kds_routing_rules_scoped("owner-token".into(), state.clone())
        .await
        .expect("the saved rules read back");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, saved[0].id);

    // The submitted list is the new truth: an empty list CLEARS the scope.
    let cleared = save_kds_routing_rules_scoped("owner-token".into(), vec![], state.clone())
        .await
        .expect("an empty list is a legal clear");
    assert!(cleared.is_empty());
    assert!(
        get_kds_routing_rules_scoped("owner-token".into(), state.clone())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn resolve_targets_answers_an_order_with_no_devices_as_empty() {
    let app = seeded_app();
    session(&app, "owner-token", "user-owner", "role-owner");
    let targets = resolve_kds_targets_scoped(
        "owner-token".into(),
        "order-1".into(),
        app.state::<AppState>(),
    )
    .await
    .expect("a ticket with no registered devices resolves to nothing");
    assert!(
        targets.is_empty(),
        "no KDS device is registered in this fixture"
    );
}

#[tokio::test]
async fn routing_doors_refuse_a_missing_order_a_reader_and_a_ghost() {
    let app = seeded_app();
    session(&app, "owner-token", "user-owner", "role-owner");
    session(&app, "lite-token", "user-lite", "role-lite");
    let state = app.state::<AppState>();

    let missing = resolve_kds_targets_scoped("owner-token".into(), "nope".into(), state.clone())
        .await
        .expect_err("an unknown ticket is refused");
    let text = format!("{missing:?}");
    assert!(text.contains("KDS order not found"), "{text}");

    let reader = get_kds_routing_rules_scoped("lite-token".into(), state.clone()).await;
    assert!(
        matches!(reader, Err(AppError::PermissionDenied(_))),
        "{reader:?}"
    );

    let ghost = save_kds_routing_rules_scoped("ghost-token".into(), vec![], state.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

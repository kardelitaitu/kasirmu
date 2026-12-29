//! Tests for the mobile KDS routing-rule command shims.
//!
//! Both doors resolve the SESSION STORE and scope rules to the session's
//! restaurant POS (`restaurant_pos_id`, falling back to `terminal_id`), so
//! the fixture opens store-a and store-b through the manager and seeds
//! terminals there. Identities and roles live in the global DB the
//! permission gate reads. The gates themselves live in the bridge
//! (`KDS_VIEW` read, `KDS_UPDATE` write); these tests pin that the tablet
//! doors reach them and that a refused save persists nothing.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::kds::KdsRuleMatcher;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

fn seeded_state() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-update', 'Update', 'KDS update only', '[\"kds:update\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-updater', 'updater', 'hash', 'Updater', 'role-update', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    for (store_id, terminals) in [
        ("store-a", &["terminal-1", "terminal-2"][..]),
        ("store-b", &["terminal-1"][..]),
    ] {
        let store = app
            .state::<AppState>()
            .db_manager
            .open_store(store_id)
            .unwrap();
        let db = store.lock().unwrap();
        for terminal in terminals {
            db.execute(
                "INSERT INTO terminals (id, name, device_id) VALUES (?1, ?1, ?2)",
                rusqlite::params![terminal, format!("dev-{terminal}")],
            )
            .unwrap();
        }
    }
    for (token, user, role, terminal, store_id) in [
        (
            "owner-tok",
            "user-owner",
            "role-owner",
            "terminal-1",
            "store-a",
        ),
        (
            "owner-t2-tok",
            "user-owner",
            "role-owner",
            "terminal-2",
            "store-a",
        ),
        (
            "owner-b-tok",
            "user-owner",
            "role-owner",
            "terminal-1",
            "store-b",
        ),
        (
            "viewer-tok",
            "user-viewer",
            "role-view",
            "terminal-1",
            "store-a",
        ),
        (
            "updater-tok",
            "user-updater",
            "role-update",
            "terminal-1",
            "store-a",
        ),
        (
            "lite-tok",
            "user-lite",
            "role-lite",
            "terminal-1",
            "store-a",
        ),
        (
            "trashed-tok",
            "user-trashed",
            "role-owner",
            "terminal-1",
            "store-a",
        ),
        ("off-tok", "user-off", "role-owner", "terminal-1", "store-a"),
    ] {
        session(&app, token, user, role, terminal, store_id);
    }
    app
}

fn session(
    app: &tauri::App<tauri::test::MockRuntime>,
    token: &str,
    user: &str,
    role: &str,
    terminal: &str,
    store_id: &str,
) {
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                terminal.into(),
                store_id.into(),
                "inst-1".into(),
                "restaurant-pos".into(),
                None,
                0,
            ),
        );
}

fn rule(
    priority: i64,
    matcher: KdsRuleMatcher,
    matcher_value: &str,
    target_station: &str,
) -> KdsRoutingRuleInput {
    KdsRoutingRuleInput {
        priority,
        matcher,
        matcher_value: matcher_value.into(),
        target_station: target_station.into(),
        is_active: true,
    }
}

#[tokio::test]
async fn save_then_get_round_trips_in_priority_order_with_server_fields() {
    let app = seeded_state();

    let empty = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(empty.is_empty(), "no rules saved yet: {empty:?}");

    // Submitted out of order: the listing ranks lower priority first.
    let mut inactive = rule(5, KdsRuleMatcher::Category, "cat-drinks", "bar");
    inactive.is_active = false;
    let saved = save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![
            rule(10, KdsRuleMatcher::Sku, "COCKTAIL", "bar"),
            rule(1, KdsRuleMatcher::Sku, "BURGER", "grill"),
            inactive,
        ],
        app.state(),
    )
    .await
    .unwrap();

    let priorities: Vec<i64> = saved.iter().map(|r| r.priority).collect();
    assert_eq!(priorities, [1, 5, 10], "lower number = higher priority");
    assert_eq!(saved[0].matcher, KdsRuleMatcher::Sku);
    assert_eq!(saved[0].matcher_value, "BURGER");
    assert_eq!(saved[0].target_station, "grill");
    assert!(saved[0].is_active);
    assert_eq!(saved[1].matcher, KdsRuleMatcher::Category);
    assert!(!saved[1].is_active, "the inactive flag round-trips");
    for persisted in &saved {
        assert_eq!(persisted.restaurant_pos_id, "terminal-1");
        assert!(!persisted.id.is_empty(), "id is server-assigned");
        assert!(
            !persisted.created_at.is_empty(),
            "created_at is server-assigned"
        );
        assert_eq!(
            persisted.created_at, persisted.updated_at,
            "a fresh rule is created and updated in the same save"
        );
    }
    let mut ids: Vec<&str> = saved.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), saved.len(), "each rule gets its own id");

    let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed, saved, "get returns exactly what save persisted");

    // The submitted list is the new truth: a second save replaces the
    // whole set rather than merging into it.
    let replaced = save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "SALAD", "cold")],
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(replaced.len(), 1);
    assert_eq!(replaced[0].matcher_value, "SALAD");
    let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed, replaced, "the replaced-away rules are gone");
}

#[tokio::test]
async fn saving_an_empty_list_clears_the_scope() {
    let app = seeded_state();
    save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![
            rule(1, KdsRuleMatcher::Sku, "BURGER", "grill"),
            rule(2, KdsRuleMatcher::Sku, "COCKTAIL", "bar"),
        ],
        app.state(),
    )
    .await
    .unwrap();

    let cleared = save_kds_routing_rules_scoped("owner-tok".into(), vec![], app.state())
        .await
        .unwrap();
    assert!(
        cleared.is_empty(),
        "save returns the persisted set: {cleared:?}"
    );

    let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert!(listed.is_empty(), "an empty save clears, not no-ops");
}

#[tokio::test]
async fn rules_are_scoped_to_the_session_pos_and_store() {
    let app = seeded_state();
    save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "grill")],
        app.state(),
    )
    .await
    .unwrap();

    let other_pos = get_kds_routing_rules_scoped("owner-t2-tok".into(), app.state())
        .await
        .unwrap();
    assert!(
        other_pos.is_empty(),
        "terminal-2 does not inherit terminal-1 rules: {other_pos:?}"
    );
    let other_store = get_kds_routing_rules_scoped("owner-b-tok".into(), app.state())
        .await
        .unwrap();
    assert!(
        other_store.is_empty(),
        "store-b sees none of store-a, even under the same POS id: {other_store:?}"
    );

    // Clearing one scope leaves the neighbouring scope's set intact.
    save_kds_routing_rules_scoped(
        "owner-t2-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "COCKTAIL", "bar")],
        app.state(),
    )
    .await
    .unwrap();
    save_kds_routing_rules_scoped("owner-t2-tok".into(), vec![], app.state())
        .await
        .unwrap();
    let mine = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(mine.len(), 1, "terminal-1 keeps its rule");
    assert_eq!(mine[0].matcher_value, "BURGER");

    // A session carrying an explicit restaurant_pos_id reads that POS even
    // when its terminal_id names another terminal.
    save_kds_routing_rules_scoped(
        "owner-t2-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "COCKTAIL", "bar")],
        app.state(),
    )
    .await
    .unwrap();
    app.state::<AppState>()
        .session_store
        .write()
        .unwrap()
        .insert(
            "resto-tok".into(),
            SessionContext::new_with_restaurant_pos(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                "store-a".into(),
                "inst-1".into(),
                "restaurant-pos".into(),
                None,
                0,
                Some("terminal-2".into()),
            ),
        );
    let resto = get_kds_routing_rules_scoped("resto-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(resto.len(), 1, "restaurant_pos_id wins over terminal_id");
    assert_eq!(resto[0].matcher_value, "COCKTAIL");
}

#[tokio::test]
async fn the_two_doors_gate_on_distinct_kds_permissions() {
    let app = seeded_state();
    let seeded = save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "grill")],
        app.state(),
    )
    .await
    .unwrap();

    for ghost in [
        get_kds_routing_rules_scoped("ghost".into(), app.state())
            .await
            .map(|_| ()),
        save_kds_routing_rules_scoped("ghost".into(), vec![], app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(ghost, Err(AppError::InvalidSession)),
            "unknown token: {ghost:?}"
        );
    }

    for refused in [
        get_kds_routing_rules_scoped("lite-tok".into(), app.state())
            .await
            .map(|_| ()),
        save_kds_routing_rules_scoped("lite-tok".into(), vec![], app.state())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(AppError::PermissionDenied(_))),
            "neither kds grant: {refused:?}"
        );
    }

    // kds:view alone reads but cannot replace the set; kds:update alone
    // replaces but cannot read. Swapping the two gates breaks exactly one
    // arm each.
    let viewed = get_kds_routing_rules_scoped("viewer-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(viewed, seeded);
    let viewer_write = save_kds_routing_rules_scoped(
        "viewer-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "COCKTAIL", "bar")],
        app.state(),
    )
    .await;
    assert!(
        matches!(viewer_write, Err(AppError::PermissionDenied(_))),
        "kds:view is not kds:update: {viewer_write:?}"
    );

    let updater_read = get_kds_routing_rules_scoped("updater-tok".into(), app.state()).await;
    assert!(
        matches!(updater_read, Err(AppError::PermissionDenied(_))),
        "kds:update is not kds:view: {updater_read:?}"
    );

    let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed, seeded, "every refused save persisted nothing");
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_read_or_replace_rules() {
    // The trashed-but-active class: the session predates the trash and
    // is_active is still 1. The bridge permission gate re-reads the live
    // roster (deleted_at AND is_active), so both holders deny with the
    // uniform inactive message rather than rewriting kitchen routing.
    let app = seeded_state();
    let seeded = save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "grill")],
        app.state(),
    )
    .await
    .unwrap();

    for token in ["trashed-tok", "off-tok"] {
        let listed = get_kds_routing_rules_scoped(token.into(), app.state()).await;
        assert!(
            matches!(&listed, Err(AppError::PermissionDenied(msg)) if msg == "user is inactive"),
            "{token} must not read rules: {listed:?}"
        );
        let saved = save_kds_routing_rules_scoped(token.into(), vec![], app.state()).await;
        assert!(
            matches!(&saved, Err(AppError::PermissionDenied(msg)) if msg == "user is inactive"),
            "{token} must not clear rules: {saved:?}"
        );
    }

    let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(listed, seeded, "refused clears persist nothing");
}

#[tokio::test]
async fn invalid_rules_are_refused_and_the_previous_set_survives() {
    let app = seeded_state();
    let seeded = save_kds_routing_rules_scoped(
        "owner-tok".into(),
        vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "grill")],
        app.state(),
    )
    .await
    .unwrap();

    for (label, bad) in [
        (
            "blank matcher_value",
            vec![rule(1, KdsRuleMatcher::Sku, "", "grill")],
        ),
        (
            "whitespace matcher_value",
            vec![rule(1, KdsRuleMatcher::Sku, "   ", "grill")],
        ),
        (
            "blank target_station",
            vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "")],
        ),
        (
            "whitespace target_station",
            vec![rule(1, KdsRuleMatcher::Sku, "BURGER", "  ")],
        ),
        (
            // Validation runs over the whole list before the replace, so
            // a valid first rule cannot ride in ahead of a bad second one.
            "second rule invalid",
            vec![
                rule(1, KdsRuleMatcher::Sku, "COCKTAIL", "bar"),
                rule(2, KdsRuleMatcher::Sku, "", "grill"),
            ],
        ),
    ] {
        let refused = save_kds_routing_rules_scoped("owner-tok".into(), bad, app.state()).await;
        assert!(
            matches!(refused, Err(AppError::Core { .. })),
            "{label} must be a typed core refusal: {refused:?}"
        );
        let listed = get_kds_routing_rules_scoped("owner-tok".into(), app.state())
            .await
            .unwrap();
        assert_eq!(
            listed, seeded,
            "{label}: the previous set survives untouched"
        );
    }
}

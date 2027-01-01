use super::*;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

// ── Harness (mirrors analytics_tests.rs) ─────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
}

/// Global conn + store db ("store-a") holding one restaurant product and
/// one pending one-line sale, ready for the KDS fanout.
fn kds_state() -> (AppState, tempfile::TempDir) {
    kds_state_with("")
}

/// As kds_state, plus extra identity rows (roles/users) seeded into
/// the global DB the permission gate reads, before AppState wraps it.
fn kds_state_with(extra_identity_sql: &str) -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    if !extra_identity_sql.is_empty() {
        conn.execute_batch(extra_identity_sql).unwrap();
    }
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    seed_restaurant_sale(&state);

    (state, temp_dir)
}

/// Seed store-a with one restaurant product ("BURGER") and one pending
/// one-line sale (`sale-kds-t1`) — the fanout input for create-from-sale
/// and the FK target for hand-created KDS orders.
fn seed_restaurant_sale(state: &AppState) {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    s.create_product(
        "BURGER",
        "Burger",
        kasirmu_core::Money {
            minor_units: 500,
            currency: "USD".parse().unwrap(),
        },
        None,
        None,
        10,
        Some("restaurant"),
    )
    .unwrap();

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let unit = kasirmu_core::Money {
        minor_units: 500,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-kds-t1".into(),
        status: kasirmu_core::SaleStatus::Pending,
        total: unit,
        line_count: 1,
        currency: usd,
        payment_method: None,
        tendered_minor: None,
        user_id: Some("user-owner".into()),
        created_at: now.clone(),
        updated_at: now,
        lines: vec![kasirmu_core::SaleLine {
            id: "sl-kds-t1".into(),
            sale_id: "sale-kds-t1".into(),
            sku: "BURGER".into(),
            qty: 1,
            unit_price: unit,
            line_total: unit,
            line_position: 1,
            tax_amount: kasirmu_core::Money {
                minor_units: 0,
                currency: usd,
            },
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        discount_percent: 0,
        discount_label: None,
        subtotal: unit,
        tax_total: kasirmu_core::Money {
            minor_units: 0,
            currency: "USD".parse().unwrap(),
        },
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    s.create_sale(&sale).unwrap();
}

fn mint_session(state: &mut AppState, token: &str, user_id: &str, role_id: &str) {
    state.session_store.write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "store-a".into(),
            "kds-main".into(),
            "kds".into(),
            None,
            0,
        ),
    );
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn create_order_in_store(state: &AppState, _id: &str) -> KdsOrder {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    s.create_kds_order(kasirmu_core::CreateKdsOrderInput {
        sale_id: "sale-kds-t1".into(),
        store_id: Some("store-a".into()),
        items_summary: "Burger".into(),
        item_count: 1,
        kitchen_zone: Some("grill".into()),
        notes: String::default(),
        table_number: None,
        priority: false,
    })
    .unwrap()
}

// ── Tests ────────────────────────────────────────────────────────────

// The tablet KDS command file was the ONLY commands/*.rs without a test
// module; these pin the session→store→instance wiring the kitchen
// display actually runs on (ADR #7 parity with the desktop shell).

#[tokio::test]
async fn invalid_token_is_rejected_on_list() {
    let (state, _dir) = kds_state();
    let app = mock_app(state);

    let result = list_kds_orders_scoped("bad-token".into(), None, app.state()).await;
    assert!(matches!(result, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn owner_lists_kds_orders_through_the_tablet_command() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    let orders = list_kds_orders_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(orders.len(), 1);
    assert_eq!(orders[0].id, created.id);
    assert_eq!(orders[0].store_id.as_deref(), Some("store-a"));
}

#[tokio::test]
async fn update_kds_status_advances_and_stamps_started_at() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    let updated = update_kds_status_scoped(
        "tok".into(),
        created.id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(updated.status, "preparing");
    assert!(updated.started_at.is_some(), "started_at stamped");
}

#[tokio::test]
async fn create_kds_order_from_sale_tags_the_session_store() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let app = mock_app(state);

    let orders = create_kds_order_from_sale_scoped("tok".into(), "sale-kds-t1".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        orders.len(),
        1,
        "one restaurant line fans out one untargeted ticket"
    );
    assert_eq!(orders[0].store_id.as_deref(), Some("store-a"));

    // The new ticket is immediately visible on this display's queue.
    let queue = get_kds_queue_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].id, orders[0].id);
}

#[tokio::test]
async fn get_kds_order_returns_none_for_another_instances_ticket() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let other_id = {
        // A ticket explicitly targeted at a DIFFERENT display.
        let store_db = state.db_manager.open_store("store-a").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.create_kds_order_routed(
            kasirmu_core::CreateKdsOrderInput {
                sale_id: "sale-kds-t1".into(),
                store_id: Some("store-a".into()),
                items_summary: "Burger".into(),
                item_count: 1,
                kitchen_zone: Some("grill".into()),
                notes: String::default(),
                table_number: None,
                priority: false,
            },
            Some("kds-other"),
        )
        .unwrap()
        .id
    };
    let app = mock_app(state);

    let result = get_kds_order_scoped("tok".into(), other_id.clone(), app.state())
        .await
        .unwrap();
    assert!(
        result.is_none(),
        "another display's ticket must be invisible (no-existence-oracle)"
    );
}

#[tokio::test]
async fn role_without_permissions_cannot_update_kds_status() {
    // Permission checks resolve the user's role in the GLOBAL identity
    // database (require_permission_for_session locks state.db), so the
    // permission-less role must be seeded there — before AppState wraps it.
    let conn = migrations::fresh_db();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-none', 'None', 'No permissions', '[]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-none', 'none', 'hash', 'None', 'role-none', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);

    // The ticket exists and is even visible to this session's instance —
    // the denial must come from the permission gate, not absence of data.
    seed_restaurant_sale(&state);
    mint_session(&mut state, "tok", "user-none", "role-none");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    let result = update_kds_status_scoped(
        "tok".into(),
        created.id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(matches!(result, Err(AppError::PermissionDenied(_))));
}

// ── create_kds_order_from_sale_scoped gates ──────────────────────────
//
// This is the one door in kds.rs NOT delegated to the bridge (ADR #49),
// so its session resolution and KDS_UPDATE gate are tablet-shell code.
// Until now only the happy path above pinned it: a view-only, trashed,
// or deactivated holder, or a bogus token, creating kitchen tickets
// would have passed every test in this file.

fn ticket_count(state: &AppState) -> i64 {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    db.query_row("SELECT COUNT(*) FROM kds_orders", [], |row| row.get(0))
        .unwrap()
}

#[tokio::test]
async fn create_from_sale_rejects_a_bogus_token_and_persists_nothing() {
    let (state, _dir) = kds_state();
    let app = mock_app(state);

    let result =
        create_kds_order_from_sale_scoped("bad-token".into(), "sale-kds-t1".into(), app.state())
            .await;
    assert!(
        matches!(result, Err(AppError::InvalidSession)),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0, "a refused create writes no ticket");
}

#[tokio::test]
async fn create_from_sale_requires_update_not_view() {
    // Distinct permissions: kds:view reads the queue but must not fan a
    // sale out into kitchen tickets — that is kds:update work.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "tok", "user-viewer", "role-view");
    let app = mock_app(state);

    let listed = list_kds_orders_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert!(listed.is_empty(), "the viewer really can read the queue");

    let result =
        create_kds_order_from_sale_scoped("tok".into(), "sale-kds-t1".into(), app.state()).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0, "a refused create writes no ticket");
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_create_from_sale() {
    // The trashed-but-active class: the session predates the trash and
    // is_active is still 1, so an is_active-only gate would let a removed
    // holder keep firing kitchen tickets. Both holders carry the owner
    // role, so the denial must come from holder liveness, not grants.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let result =
            create_kds_order_from_sale_scoped(token.into(), "sale-kds-t1".into(), app.state())
                .await;
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{token}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0, "a refused create writes no ticket");
}

#[tokio::test]
async fn create_from_sale_unknown_sale_is_not_found_and_persists_nothing() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let app = mock_app(state);

    let result =
        create_kds_order_from_sale_scoped("tok".into(), "sale-nope".into(), app.state()).await;
    assert!(
        matches!(
            result,
            Err(AppError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0);
}

#[tokio::test]
async fn create_from_sale_retry_returns_the_same_ticket() {
    // Double-tapped pay / retried checkout through the tablet door must
    // not duplicate the kitchen ticket.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let app = mock_app(state);

    let first = create_kds_order_from_sale_scoped("tok".into(), "sale-kds-t1".into(), app.state())
        .await
        .unwrap();
    let second = create_kds_order_from_sale_scoped("tok".into(), "sale-kds-t1".into(), app.state())
        .await
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, first[0].id, "retry returns the same ticket");
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 1, "retry creates no duplicate");
}

// ── create-from-sale blank/empty contract ───────────────────────────
//
// Twin adjudication (desktop 453cb4f61): the desktop item-replacement
// door had to refresh AppState::kds_queue_cache, the reconnect snapshot
// its LAN server serves. The tablet has no such cache and serves no
// snapshot: it is the LAN client (it consumes the discovery
// active_queue and uplinks events), AppState carries no queue-cache
// field, and the bridge replacement door already emits
// kds:orders-changed for local boards. So there is no mobile twin to
// fix; instead the non-delegated door's remaining unpinned contract is
// its blank-input refusals, its documented empty-vec retail case, and
// the announce helper only this door still uses.

#[tokio::test]
async fn create_from_sale_blank_token_and_blank_sale_are_refused() {
    // Every other door in this file pins blank tokens; this door pinned
    // only a bogus one. A blank sale id must likewise refuse as
    // not-found rather than fan out whatever sale a blank key matched.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let app = mock_app(state);

    for token in ["", "   "] {
        let result =
            create_kds_order_from_sale_scoped(token.into(), "sale-kds-t1".into(), app.state())
                .await;
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{token:?}: {result:?}"
        );
    }
    for sale_id in ["", "   "] {
        let result =
            create_kds_order_from_sale_scoped("tok".into(), sale_id.into(), app.state()).await;
        assert!(
            matches!(
                result,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "{sale_id:?}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0, "blank inputs write no ticket");
}

#[tokio::test]
async fn create_from_sale_retail_only_sale_returns_empty_and_writes_nothing() {
    // The door doc promises an empty vec when no restaurant items
    // exist: a retail checkout on the tablet must neither error nor
    // fire a kitchen ticket, and a retry must stay empty.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    {
        let store_db = state.db_manager.open_store("store-a").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.create_product(
            "RETAIL-1",
            "Retail Item",
            kasirmu_core::Money {
                minor_units: 500,
                currency: "USD".parse().unwrap(),
            },
            None,
            None,
            10,
            Some("retail"),
        )
        .unwrap();
        db.execute(
            "UPDATE sale_lines SET sku = 'RETAIL-1' WHERE sale_id = 'sale-kds-t1'",
            [],
        )
        .unwrap();
    }
    let app = mock_app(state);

    for _ in 0..2 {
        let orders =
            create_kds_order_from_sale_scoped("tok".into(), "sale-kds-t1".into(), app.state())
                .await
                .unwrap();
        assert!(orders.is_empty(), "retail-only sale fans out no ticket");
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 0, "retail-only sale writes no ticket");
    let queue = get_kds_queue_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert!(queue.is_empty(), "nothing reaches the kitchen queue");
}

#[test]
fn emit_orders_changed_announces_exactly_the_board_event() {
    // The create door is the last user of this helper; the board
    // refetch contract is the exact event name with a null payload,
    // and a missing sink (headless/tests) is a silent skip.
    #[derive(Default)]
    struct RecordingSink(std::sync::Mutex<Vec<(&'static str, serde_json::Value)>>);
    impl kasirmu_bridge::ctx::EventSink for RecordingSink {
        fn emit(&self, event: &'static str, payload: serde_json::Value) {
            self.0.lock().unwrap().push((event, payload));
        }
    }

    let sink = RecordingSink::default();
    emit_orders_changed(Some(&sink));
    emit_orders_changed(None);

    let recorded = sink.0.lock().unwrap();
    assert_eq!(recorded.len(), 1, "one announce per call with a sink");
    assert_eq!(recorded[0].0, "kds:orders-changed");
    assert_eq!(recorded[0].1, serde_json::Value::Null);
}

// ── line-item doors (get lines / update line status) ────────────────
//
// Both doors delegate to the bridge (kds:view to read lines, kds:update
// to bump one), and the tablet update wrapper additionally fires the LAN
// uplink after the bridge call. Until now no tablet test drove either
// door, so a swapped gate or a wrapper that broke after the bridge
// returned would have passed this file.

/// Fan the seeded sale out through core directly: one untargeted ticket
/// with its line items, without going through a command door.
fn seed_ticket_with_line(state: &AppState) -> (String, String) {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    let orders = s
        .complete_sale_to_kds("sale-kds-t1", Some("store-a"))
        .unwrap();
    assert_eq!(orders.len(), 1);
    let lines = s.get_kds_order_lines(&orders[0].id).unwrap();
    assert_eq!(lines.len(), 1, "one restaurant line on the ticket");
    assert_eq!(lines[0].item_status, "pending");
    (orders[0].id.clone(), lines[0].id.clone())
}

fn line_status(state: &AppState, line_id: &str) -> String {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    db.query_row(
        "SELECT item_status FROM kds_line_items WHERE id = ?1",
        [line_id],
        |row| row.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn line_item_doors_reject_a_bogus_token_and_persist_nothing() {
    let (state, _dir) = kds_state();
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    let read = get_kds_order_lines_scoped("bad-token".into(), order_id, app.state()).await;
    assert!(matches!(read, Err(AppError::InvalidSession)), "{read:?}");

    let bump = update_kds_line_item_status_scoped(
        "bad-token".into(),
        line_id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(matches!(bump, Err(AppError::InvalidSession)), "{bump:?}");

    let st = app.state::<AppState>();
    assert_eq!(line_status(&st, &line_id), "pending");
}

#[tokio::test]
async fn view_only_holder_reads_lines_but_cannot_bump_one() {
    // The two doors carry distinct permissions: kds:view reads the
    // ticket's lines, bumping a line is kds:update work. A gate swap
    // (update door checking view) fails the denial below.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "tok", "user-viewer", "role-view");
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    let lines = get_kds_order_lines_scoped("tok".into(), order_id, app.state())
        .await
        .unwrap();
    assert_eq!(lines.len(), 1, "the viewer really can read the lines");
    assert_eq!(lines[0].id, line_id);

    let bump = update_kds_line_item_status_scoped(
        "tok".into(),
        line_id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(bump, Err(AppError::PermissionDenied(_))),
        "{bump:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(
        line_status(&st, &line_id),
        "pending",
        "a refused bump persists nothing"
    );
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_use_the_line_item_doors() {
    // Both holders carry the owner role, so any denial must come from
    // holder liveness at the authorize root, not from missing grants.
    // The trashed holder is still is_active = 1: an is_active-only gate
    // would let a removed holder keep bumping kitchen lines.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let read = get_kds_order_lines_scoped(token.into(), order_id.clone(), app.state()).await;
        assert!(
            matches!(read, Err(AppError::PermissionDenied(_))),
            "{token} read: {read:?}"
        );
        let bump = update_kds_line_item_status_scoped(
            token.into(),
            line_id.clone(),
            "preparing".into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(bump, Err(AppError::PermissionDenied(_))),
            "{token} bump: {bump:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(line_status(&st, &line_id), "pending");
}

#[tokio::test]
async fn unknown_and_other_instance_line_items_are_not_found() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    // A ticket targeted at a DIFFERENT display, with a real line on it:
    // both doors must answer NotFound (no existence oracle, ADR #7),
    // exactly as for an id that does not exist at all, and the other
    // display's line must not move.
    let (other_order_id, other_line_id) = {
        let store_db = state.db_manager.open_store("store-a").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        let order = s
            .create_kds_order_routed(
                kasirmu_core::CreateKdsOrderInput {
                    sale_id: "sale-kds-t1".into(),
                    store_id: Some("store-a".into()),
                    items_summary: "Burger".into(),
                    item_count: 1,
                    kitchen_zone: Some("grill".into()),
                    notes: String::default(),
                    table_number: None,
                    priority: false,
                },
                Some("kds-other"),
            )
            .unwrap();
        let lines = s
            .create_kds_line_items(
                &order.id,
                &[kasirmu_core::CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 1,
                    course: Some("main".into()),
                    modifiers: vec![],
                }],
            )
            .unwrap();
        assert_eq!(lines.len(), 1);
        (order.id.clone(), lines[0].id.clone())
    };
    let app = mock_app(state);

    for order_id in ["order-nope".to_string(), other_order_id] {
        let read = get_kds_order_lines_scoped("tok".into(), order_id.clone(), app.state()).await;
        assert!(
            matches!(
                read,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "{order_id}: {read:?}"
        );
    }
    for line_id in ["line-nope".to_string(), other_line_id.clone()] {
        let bump = update_kds_line_item_status_scoped(
            "tok".into(),
            line_id.clone(),
            "preparing".into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(
                bump,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "{line_id}: {bump:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(
        line_status(&st, &other_line_id),
        "pending",
        "another display's line must not move"
    );
}

#[tokio::test]
async fn owner_reads_lines_and_advances_one_through_the_tablet_doors() {
    // Happy path end to end, including the tablet wrapper's post-bridge
    // LAN uplink (no LAN handle in tests: send is a no-op, not an error).
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    let lines = get_kds_order_lines_scoped("tok".into(), order_id.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].id, line_id);
    assert_eq!(lines[0].item_status, "pending");

    let bumped = update_kds_line_item_status_scoped(
        "tok".into(),
        line_id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(bumped.id, line_id);
    assert_eq!(bumped.kds_order_id, order_id);
    assert_eq!(bumped.item_status, "preparing");
    assert!(bumped.started_at.is_some(), "started_at stamped");

    let reread = get_kds_order_lines_scoped("tok".into(), order_id, app.state())
        .await
        .unwrap();
    assert_eq!(reread[0].item_status, "preparing", "the bump persisted");
}

// ── update_kds_order_items_scoped gates ─────────────────────────────
//
// The door delegates to the bridge (kds:update gate, instance
// visibility, then core replacement), so these pin the tablet wiring:
// a swapped view/update gate, a holder-liveness bypass, or an
// existence oracle for another display's ticket would otherwise pass
// this file while rewriting what the kitchen prepares.

fn update_items_input(
    id: &str,
    items_summary: &str,
    item_count: i64,
    line_items: Option<Vec<kasirmu_core::CreateKdsLineItemInput>>,
) -> kasirmu_core::UpdateKdsOrderItemsInput {
    kasirmu_core::UpdateKdsOrderItemsInput {
        id: id.into(),
        items_summary: items_summary.into(),
        item_count,
        line_items,
    }
}

fn ticket_summary_count(state: &AppState, order_id: &str) -> (String, i64) {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    db.query_row(
        "SELECT items_summary, item_count FROM kds_orders WHERE id = ?1",
        [order_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .unwrap()
}

#[tokio::test]
async fn update_order_items_rejects_bogus_and_blank_tokens() {
    let (state, _dir) = kds_state();
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let before = ticket_summary_count(&state, &order_id);
    let app = mock_app(state);

    for token in ["bad-token", "", "   "] {
        let result = update_kds_order_items_scoped(
            token.into(),
            update_items_input(&order_id, "Burger, Fries", 2, None),
            app.state(),
        )
        .await;
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{token:?}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_summary_count(&st, &order_id),
        before,
        "a refused update persists nothing"
    );
}

#[tokio::test]
async fn update_order_items_requires_update_not_view() {
    // kds:view reads the queue but must not rewrite a ticket's items;
    // that is kds:update work. A gate swap fails the denial below.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "tok", "user-viewer", "role-view");
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let before = ticket_summary_count(&state, &order_id);
    let app = mock_app(state);

    let listed = list_kds_orders_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "the viewer really can read the queue");

    let result = update_kds_order_items_scoped(
        "tok".into(),
        update_items_input(&order_id, "Burger, Fries", 2, None),
        app.state(),
    )
    .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_summary_count(&st, &order_id),
        before,
        "a refused update persists nothing"
    );
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_update_order_items() {
    // Both holders carry the owner role, so the denial must come from
    // holder liveness, not grants. The trashed holder is still
    // is_active = 1: an is_active-only gate would let a removed holder
    // keep rewriting kitchen tickets.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let before = ticket_summary_count(&state, &order_id);
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let result = update_kds_order_items_scoped(
            token.into(),
            update_items_input(&order_id, "Burger, Fries", 2, None),
            app.state(),
        )
        .await;
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{token}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_summary_count(&st, &order_id), before);
}

#[tokio::test]
async fn update_order_items_unknown_and_other_instance_are_not_found() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    // A real ticket targeted at a DIFFERENT display: updating it must
    // answer the same NotFound kind as an id that does not exist at
    // all (no existence oracle, ADR #7), and its items must not move.
    let other_order_id = {
        let store_db = state.db_manager.open_store("store-a").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.create_kds_order_routed(
            kasirmu_core::CreateKdsOrderInput {
                sale_id: "sale-kds-t1".into(),
                store_id: Some("store-a".into()),
                items_summary: "Burger".into(),
                item_count: 1,
                kitchen_zone: Some("grill".into()),
                notes: String::default(),
                table_number: None,
                priority: false,
            },
            Some("kds-other"),
        )
        .unwrap()
        .id
    };
    let before = ticket_summary_count(&state, &other_order_id);
    let app = mock_app(state);

    for order_id in ["order-nope", other_order_id.as_str()] {
        let result = update_kds_order_items_scoped(
            "tok".into(),
            update_items_input(order_id, "Burger, Fries", 2, None),
            app.state(),
        )
        .await;
        assert!(
            matches!(
                result,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "{order_id}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_summary_count(&st, &other_order_id),
        before,
        "another display's ticket must not be rewritten"
    );
}

#[tokio::test]
async fn owner_updates_order_items_and_the_replacement_persists() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    // Structured replacement: summary/count are re-derived from the
    // lines, so the summary/count inputs below are deliberately not
    // the values that must land.
    let updated = update_kds_order_items_scoped(
        "tok".into(),
        update_items_input(
            &order_id,
            "ignored",
            99,
            Some(vec![
                kasirmu_core::CreateKdsLineItemInput {
                    sku: "BURGER".into(),
                    display_name: "Burger".into(),
                    qty: 2,
                    course: Some("main".into()),
                    modifiers: vec![],
                },
                kasirmu_core::CreateKdsLineItemInput {
                    sku: "FRIES".into(),
                    display_name: "Fries".into(),
                    qty: 1,
                    course: Some("side".into()),
                    modifiers: vec![],
                },
            ]),
        ),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(updated.id, order_id);
    assert_eq!(updated.items_summary, "Burger x2, Fries");
    assert_eq!(updated.item_count, 3);

    let st = app.state::<AppState>();
    assert_eq!(
        ticket_summary_count(&st, &order_id),
        ("Burger x2, Fries".to_string(), 3),
        "the derived summary/count persisted, not just returned"
    );
    let lines = get_kds_order_lines_scoped("tok".into(), order_id, app.state())
        .await
        .unwrap();
    assert_eq!(lines.len(), 2, "the original line was replaced");
    assert!(lines.iter().all(|line| line.item_status == "pending"));
}

#[tokio::test]
async fn update_order_items_rejects_invalid_input_and_persists_nothing() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let before = ticket_summary_count(&state, &order_id);
    let app = mock_app(state);

    // Empty structured replacement, blank legacy summary, and a
    // non-positive legacy count are each refused as Validation —
    // none may blank or zero the ticket the kitchen is working from.
    for input in [
        update_items_input(&order_id, "Burger", 1, Some(vec![])),
        update_items_input(&order_id, "   ", 1, None),
        update_items_input(&order_id, "Burger", 0, None),
        update_items_input(&order_id, "Burger", -2, None),
    ] {
        let result = update_kds_order_items_scoped("tok".into(), input, app.state()).await;
        assert!(
            matches!(
                result,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    ..
                })
            ),
            "{result:?}"
        );
        let st = app.state::<AppState>();
        assert_eq!(ticket_summary_count(&st, &order_id), before);
        assert_eq!(
            line_status(&st, &line_id),
            "pending",
            "the existing line survives a refused replacement"
        );
    }
}

// ── print_kds_chit_scoped gates ─────────────────────────────────────
//
// The door delegates to the bridge (kds:update gate, instance
// visibility, then the printer registry), and until now no tablet
// test drove it: a swapped view/update gate, a holder-liveness
// bypass, or an existence oracle for another display's ticket would
// have passed this file while firing kitchen chits. The test state's
// driver registry is empty and no runtime plan is seeded, so an
// authorized print of a visible ticket is the honest no-printer
// `Ok(false)` skip — no hardware, network, or printer is touched.
// Printing to a real/mock printer is bridge-pinned; it is unverified
// through this tablet door by design.

fn ticket_status(state: &AppState, order_id: &str) -> String {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    db.query_row(
        "SELECT status FROM kds_orders WHERE id = ?1",
        [order_id],
        |row| row.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn print_chit_rejects_bogus_and_blank_tokens() {
    let (state, _dir) = kds_state();
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    for token in ["bad-token", "", "   "] {
        let result = print_kds_chit_scoped(token.into(), order_id.clone(), app.state()).await;
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "{token:?}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_count(&st), 1);
    assert_eq!(ticket_status(&st, &order_id), "pending");
}

#[tokio::test]
async fn print_chit_requires_update_not_view() {
    // kds:view reads the queue but must not fire a kitchen chit;
    // that is kds:update work. A gate swap fails the denial below.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "tok", "user-viewer", "role-view");
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    let listed = list_kds_orders_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "the viewer really can read the queue");

    let result = print_kds_chit_scoped("tok".into(), order_id.clone(), app.state()).await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(ticket_status(&st, &order_id), "pending");
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_print_a_chit() {
    // Both holders carry the owner role, so the denial must come from
    // holder liveness, not grants. The trashed holder is still
    // is_active = 1: an is_active-only gate would let a removed holder
    // keep firing kitchen chits.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let (order_id, _line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let result = print_kds_chit_scoped(token.into(), order_id.clone(), app.state()).await;
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{token}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_status(&st, &order_id), "pending");
}

#[tokio::test]
async fn print_chit_unknown_blank_and_other_instance_are_false() {
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    // A real ticket targeted at a DIFFERENT display: printing it must
    // answer the same honest `Ok(false)` as an id that does not exist
    // at all (no existence oracle, ADR #7) — never an error that
    // distinguishes the two, and never a chit for another display.
    let other_order_id = {
        let store_db = state.db_manager.open_store("store-a").unwrap();
        let db = store_db.lock().unwrap();
        let s = Store::new(&db);
        s.create_kds_order_routed(
            kasirmu_core::CreateKdsOrderInput {
                sale_id: "sale-kds-t1".into(),
                store_id: Some("store-a".into()),
                items_summary: "Burger".into(),
                item_count: 1,
                kitchen_zone: Some("grill".into()),
                notes: String::default(),
                table_number: None,
                priority: false,
            },
            Some("kds-other"),
        )
        .unwrap()
        .id
    };
    let app = mock_app(state);

    for order_id in ["order-nope", "", "   ", other_order_id.as_str()] {
        let result = print_kds_chit_scoped("tok".into(), order_id.into(), app.state()).await;
        assert!(!result.unwrap(), "{order_id:?} must print nothing");
    }
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_status(&st, &other_order_id),
        "pending",
        "another display's ticket must not move"
    );
}

#[tokio::test]
async fn owner_print_chit_without_a_printer_is_an_honest_false() {
    // Authorized holder, visible ticket, empty driver registry, no
    // runtime plan: the door reaches the print step and reports the
    // no-printer skip as `Ok(false)` instead of erroring or claiming
    // a print that never happened. The ticket is not consumed.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let (order_id, line_id) = seed_ticket_with_line(&state);
    let app = mock_app(state);

    let printed = print_kds_chit_scoped("tok".into(), order_id.clone(), app.state())
        .await
        .unwrap();
    assert!(!printed, "no printer registered: nothing printed");

    let st = app.state::<AppState>();
    assert_eq!(ticket_status(&st, &order_id), "pending");
    assert_eq!(line_status(&st, &line_id), "pending");
    let queue = get_kds_queue_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(queue.len(), 1, "the ticket stays on the queue");
    assert_eq!(queue[0].id, order_id);
}

// ── queue / get-order / update-status doors ─────────────────────────
//
// The read doors (get_kds_queue_scoped, get_kds_order_scoped) delegate
// to the bridge behind kds:view, and update_kds_status_scoped behind
// kds:update, with the tablet wrapper firing the LAN uplink after a
// successful status change. Until now the queue was only ever read by
// an authorized owner, get-order only for another instance's ticket,
// and update-status only by an owner and a permission-less role — so a
// swapped view/update gate, or a trashed holder keeping a live session,
// would have passed this file.

fn create_other_instance_order(state: &AppState) -> String {
    let store_db = state.db_manager.open_store("store-a").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    s.create_kds_order_routed(
        kasirmu_core::CreateKdsOrderInput {
            sale_id: "sale-kds-t1".into(),
            store_id: Some("store-a".into()),
            items_summary: "Burger".into(),
            item_count: 1,
            kitchen_zone: Some("fryer".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        },
        Some("kds-other"),
    )
    .unwrap()
    .id
}

#[tokio::test]
async fn queue_and_get_order_reject_bogus_and_blank_tokens() {
    let (state, _dir) = kds_state();
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    for token in ["bad-token", "", "   "] {
        let queue = get_kds_queue_scoped(token.into(), None, app.state()).await;
        assert!(
            matches!(queue, Err(AppError::InvalidSession)),
            "queue {token:?}: {queue:?}"
        );
        let order = get_kds_order_scoped(token.into(), created.id.clone(), app.state()).await;
        assert!(
            matches!(order, Err(AppError::InvalidSession)),
            "get {token:?}: {order:?}"
        );
    }
}

#[tokio::test]
async fn queue_and_get_order_require_view_not_update() {
    // Distinct permissions: kds:update alone must not read the queue or
    // a ticket — reading is kds:view work. A gate swap to KDS_UPDATE
    // fails both denials below (and the viewer's reads).
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('role-update', 'Update', 'KDS update only', '[\"kds:update\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-updater', 'updater', 'hash', 'Updater', 'role-update', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "view-tok", "user-viewer", "role-view");
    mint_session(&mut state, "update-tok", "user-updater", "role-update");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    let queue = get_kds_queue_scoped("view-tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(queue.len(), 1, "the viewer really can read the queue");
    assert_eq!(queue[0].id, created.id);
    let order = get_kds_order_scoped("view-tok".into(), created.id.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(order.map(|o| o.id), Some(created.id.clone()));

    let queue = get_kds_queue_scoped("update-tok".into(), None, app.state()).await;
    assert!(
        matches!(queue, Err(AppError::PermissionDenied(_))),
        "update-only queue: {queue:?}"
    );
    let order = get_kds_order_scoped("update-tok".into(), created.id.clone(), app.state()).await;
    assert!(
        matches!(order, Err(AppError::PermissionDenied(_))),
        "update-only get: {order:?}"
    );
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_read_the_queue_or_an_order() {
    // Both holders carry the owner role, so the denial must come from
    // holder liveness, not grants. The trashed holder is still
    // is_active = 1: an is_active-only gate would let a removed holder
    // keep watching the kitchen queue.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let queue = get_kds_queue_scoped(token.into(), None, app.state()).await;
        assert!(
            matches!(queue, Err(AppError::PermissionDenied(_))),
            "queue {token}: {queue:?}"
        );
        let order = get_kds_order_scoped(token.into(), created.id.clone(), app.state()).await;
        assert!(
            matches!(order, Err(AppError::PermissionDenied(_))),
            "get {token}: {order:?}"
        );
    }
}

#[tokio::test]
async fn get_order_unknown_blank_and_other_instance_are_none() {
    // No existence oracle (ADR #7): an id that does not exist, a blank
    // id, and a real ticket targeted at a DIFFERENT display must all
    // answer the same Ok(None) — while this display's own ticket reads
    // back, and the queue carries only the visible ticket.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let created = create_order_in_store(&state, "o1");
    let other_id = create_other_instance_order(&state);
    let app = mock_app(state);

    let own = get_kds_order_scoped("tok".into(), created.id.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(own.map(|o| o.id), Some(created.id.clone()));

    for order_id in ["order-nope", "", "   ", other_id.as_str()] {
        let result = get_kds_order_scoped("tok".into(), order_id.into(), app.state())
            .await
            .unwrap();
        assert!(result.is_none(), "{order_id:?} must read as absent");
    }

    let queue = get_kds_queue_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(
        queue.len(),
        1,
        "another display's ticket stays off the queue"
    );
    assert_eq!(queue[0].id, created.id);
}

#[tokio::test]
async fn update_kds_status_requires_update_not_view() {
    // kds:view reads the queue but must not advance a ticket; that is
    // kds:update work. A gate swap fails the denial below.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view', 'View', 'KDS view only', '[\"kds:view\"]',
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-viewer', 'viewer', 'hash', 'Viewer', 'role-view', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "tok", "user-viewer", "role-view");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    let queue = get_kds_queue_scoped("tok".into(), None, app.state())
        .await
        .unwrap();
    assert_eq!(queue.len(), 1, "the viewer really can read the queue");

    let result = update_kds_status_scoped(
        "tok".into(),
        created.id.clone(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "{result:?}"
    );
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_status(&st, &created.id),
        "pending",
        "a refused status change writes nothing"
    );
}

#[tokio::test]
async fn a_trashed_or_deactivated_holder_cannot_update_kds_status() {
    // Both holders carry the owner role, so the denial must come from
    // holder liveness, not grants. The trashed holder is still
    // is_active = 1: an is_active-only gate would let a removed holder
    // keep bumping tickets.
    let (mut state, _dir) = kds_state_with(
        "INSERT INTO users
            (id, username, pin_hash, display_name, role_id, is_active, deleted_at, created_at, updated_at)
         VALUES
            ('user-trashed', 'trashed', 'hash', 'Trashed', 'role-owner', 1,
             '2026-07-31T01:00:00.000Z',
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-off', 'off', 'hash', 'Off', 'role-owner', 0, NULL,
             '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    );
    mint_session(&mut state, "trashed-tok", "user-trashed", "role-owner");
    mint_session(&mut state, "off-tok", "user-off", "role-owner");
    let created = create_order_in_store(&state, "o1");
    let app = mock_app(state);

    for token in ["trashed-tok", "off-tok"] {
        let result = update_kds_status_scoped(
            token.into(),
            created.id.clone(),
            "preparing".into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "{token}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(ticket_status(&st, &created.id), "pending");
}

#[tokio::test]
async fn update_kds_status_unknown_and_other_instance_are_not_found() {
    // No existence oracle on the write door either: an unknown id and
    // another display's real ticket refuse identically, and the other
    // display's ticket does not move.
    let (mut state, _dir) = kds_state();
    mint_session(&mut state, "tok", "user-owner", "role-owner");
    let other_id = create_other_instance_order(&state);
    let app = mock_app(state);

    for order_id in ["order-nope", other_id.as_str()] {
        let result = update_kds_status_scoped(
            "tok".into(),
            order_id.into(),
            "preparing".into(),
            app.state(),
        )
        .await;
        assert!(
            matches!(
                result,
                Err(AppError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                    ..
                })
            ),
            "{order_id:?}: {result:?}"
        );
    }
    let st = app.state::<AppState>();
    assert_eq!(
        ticket_status(&st, &other_id),
        "pending",
        "another display's ticket must not move"
    );
}

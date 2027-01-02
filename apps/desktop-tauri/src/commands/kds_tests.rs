//! The KDS doors, driven through a real mock app.
//!
//! kds.rs is the publish seam for the LAN KDS protocol and, above it, ten
//! #[tauri::command] shims over kasirmu_bridge::kds. The live sibling
//! (kds_lan_live_tests.rs) proves station-scoped delivery, offline replay and
//! the reconnect snapshot through the PRODUCTION publish helper, but its module
//! doc says the command wrappers "stay un-invoked" because they need a seeded
//! store DB, a session and routing rows. That is exactly what this file builds:
//! pair-256 measured kds.rs at 210 dark of 284 lines.
//!
//! Invariants pinned here:
//! * a ticket targeted at another KDS instance is invisible on every read AND
//!   cannot be transitioned (the refusal is NotFound, not a permission detail),
//! * a legacy untargeted ticket stays visible and still appears in the queue
//!   only while its status is active,
//! * the queue honours the zone filter, including the empty-zone spelling,
//! * every transition refreshes AppState::kds_queue_cache from the live queue,
//!   so the served ticket leaves the reconnect snapshot,
//! * a line bump re-reads the dirty order only (the cached sibling keeps its
//!   previous lines),
//! * the chit doors answer false with an empty hardware registry rather than
//!   erroring, and a sale with no eligible kitchen line fans out to no ticket.
//!
//! Recorded as DEAD rather than untested: the line-bump shim warns and skips the
//! publish when the parent order cannot be read (Ok(None) / Err), but the bump
//! itself already required that order to be VISIBLE to this instance, and a
//! deleted parent takes its lines with it through the FK cascade — so neither
//! arm is reachable from outside.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const KDS_TOKEN: &str = "tok-kds-shim";
const KDS_STORE: &str = "default";
const KDS_INSTANCE: &str = "default-store-pos";
/// The instance that owns the SECOND ticket. Its order must never appear on
/// any read this session makes.
const OTHER_INSTANCE: &str = "kitchen-2";

fn kds_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-kds', 'kds', 'hash-not-a-real-pin', 'KDS',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(KDS_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        // Three tickets, one sale (the queue is per store, the visibility
        // filter per instance):
        //  kds-a  targeted at THIS instance, zoned "grill", pending
        //  kds-b  targeted at kitchen-2, zoned "cold", pending  -> invisible here
        //  kds-c  legacy (no target, no zone), already served   -> in the list, off the queue
        db.execute_batch(&format!(
            r#"INSERT INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-kds-1', 5000, 'IDR', 3, 'completed');
               INSERT INTO kds_orders (id, sale_id, store_id, target_instance_id, status,
                                       items_summary, item_count, display_number, kitchen_zone,
                                       priority, ticket_prefix, received_at)
               VALUES
                 ('kds-a', 'sale-kds-1', 'default', '{own}', 'pending',
                  'Nasi Goreng x2', 2, 12, 'grill', 1, 'K', '2026-12-28T10:00:00.000Z'),
                 ('kds-b', 'sale-kds-1', 'default', '{other}', 'pending',
                  'Hidden Ticket', 1, 13, 'cold', 0, '', '2026-12-28T10:01:00.000Z'),
                 ('kds-c', 'sale-kds-1', 'default', NULL, 'served',
                  'Legacy x1', 1, 11, NULL, 0, '', '2026-12-28T09:00:00.000Z');
               INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, course,
                                           line_position, item_status)
               VALUES
                 ('kds-l1', 'kds-a', 'NASI-GORENG', 'Nasi Goreng', 2, 'main', 0, 'pending'),
                 ('kds-l2', 'kds-a', 'ES-TEH', 'Es Teh', 1, 'beverage', 1, 'pending'),
                 ('kds-lb1', 'kds-b', 'COLD-ONE', 'Cold One', 1, 'main', 0, 'pending');
               -- A second sale whose single line IS a kitchen item, which is what
               -- makes the fan-out create (and publish, and refresh) a real ticket.
               INSERT INTO sales (id, total_minor, currency, line_count, status)
                   VALUES ('sale-kds-2', 9000, 'IDR', 1, 'completed');
               INSERT INTO products (id, sku, name, price_minor, currency, product_type,
                                     kitchen_zone)
                   VALUES ('p-kds', 'KDS-REST-1', 'Ribeye Steak', 9000, 'IDR',
                           'restaurant', 'grill');
               INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor,
                                       currency, line_position, course)
                   VALUES ('sl-kds-2', 'sale-kds-2', 'KDS-REST-1', 1, 9000, 9000,
                           'IDR', 0, 'main');"#,
            own = KDS_INSTANCE,
            other = OTHER_INSTANCE,
        ))
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        KDS_TOKEN.into(),
        SessionContext::new(
            "user-kds".into(),
            "role-owner".into(),
            "terminal-1".into(),
            KDS_STORE.into(),
            KDS_INSTANCE.into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn kds_mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn kds_ok<T>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

fn ids(orders: &[KdsOrder]) -> Vec<String> {
    orders.iter().map(|order| order.id.clone()).collect()
}

/// The ticket ids the shared snapshot currently carries for this terminal.
fn snapshot_ids(state: &AppState) -> Vec<String> {
    state
        .kds_queue_cache
        .read()
        .expect("the snapshot lock is never poisoned in a test")
        .tickets
        .iter()
        .map(|ticket| ticket.order.id.clone())
        .collect()
}

#[tokio::test]
async fn the_read_doors_scope_the_queue_and_the_list_to_this_instance() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);

    let all = kds_ok(
        "list_kds_orders_scoped",
        list_kds_orders_scoped(KDS_TOKEN.into(), None, app.state()).await,
    );
    assert!(ids(&all).contains(&"kds-a".to_string()), "list: {all:?}");
    assert!(
        ids(&all).contains(&"kds-c".to_string()),
        "a legacy untargeted ticket stays visible: {all:?}"
    );
    assert!(
        !ids(&all).contains(&"kds-b".to_string()),
        "a ticket targeted at kitchen-2 must not appear here: {all:?}"
    );

    let pending = kds_ok(
        "list_kds_orders_scoped",
        list_kds_orders_scoped(KDS_TOKEN.into(), Some("pending".into()), app.state()).await,
    );
    assert_eq!(
        ids(&pending),
        vec!["kds-a".to_string()],
        "the status filter applies"
    );

    let queue = kds_ok(
        "get_kds_queue_scoped",
        get_kds_queue_scoped(KDS_TOKEN.into(), None, app.state()).await,
    );
    assert_eq!(
        ids(&queue),
        vec!["kds-a".to_string()],
        "the served legacy ticket is off the active queue: {queue:?}"
    );

    let grill = kds_ok(
        "get_kds_queue_scoped",
        get_kds_queue_scoped(KDS_TOKEN.into(), Some("grill".into()), app.state()).await,
    );
    assert_eq!(
        ids(&grill),
        vec!["kds-a".to_string()],
        "zone filter keeps grill only"
    );
    let cold = kds_ok(
        "get_kds_queue_scoped",
        get_kds_queue_scoped(KDS_TOKEN.into(), Some("cold".into()), app.state()).await,
    );
    assert!(
        cold.is_empty(),
        "the cold zone belongs to kitchen-2: {cold:?}"
    );

    let order = kds_ok(
        "get_kds_order_scoped",
        get_kds_order_scoped(KDS_TOKEN.into(), "kds-a".into(), app.state()).await,
    )
    .expect("the visible ticket reads by id");
    assert_eq!(order.sale_id, "sale-kds-1");
    assert_eq!(order.display_number, Some(12));
    assert_eq!(order.ticket_prefix, "K");

    let hidden = kds_ok(
        "get_kds_order_scoped",
        get_kds_order_scoped(KDS_TOKEN.into(), "kds-b".into(), app.state()).await,
    );
    assert!(hidden.is_none(), "another instance ticket answers None");
    let ghost = kds_ok(
        "get_kds_order_scoped",
        get_kds_order_scoped(KDS_TOKEN.into(), "kds-does-not-exist".into(), app.state()).await,
    );
    assert!(ghost.is_none());

    let items = kds_ok(
        "get_kds_order_lines_scoped",
        get_kds_order_lines_scoped(KDS_TOKEN.into(), "kds-a".into(), app.state()).await,
    );
    assert_eq!(items.len(), 2, "both lines of the ticket: {items:?}");
    let mut skus: Vec<&str> = items.iter().map(|item| item.sku.as_str()).collect();
    skus.sort_unstable();
    assert_eq!(skus, vec!["ES-TEH", "NASI-GORENG"]);
    assert!(
        items.iter().all(|item| item.item_status == "pending"),
        "a fresh ticket starts pending"
    );
}

#[tokio::test]
async fn every_transition_refreshes_the_shared_queue_snapshot() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);

    // pending -> preparing is a forward move; every transition refreshes the cache.
    let preparing = kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "preparing".into(),
            app.state(),
        )
        .await,
    );
    assert_eq!(preparing.status, "preparing");
    assert!(
        preparing.started_at.is_some(),
        "the forward move stamps started_at"
    );
    {
        let st = app.state::<AppState>();
        let snapshot = st.kds_queue_cache.read().unwrap();
        let ticket = snapshot
            .tickets
            .iter()
            .find(|ticket| ticket.order.id == "kds-a")
            .expect("the transition refreshed the snapshot with the live ticket");
        assert_eq!(ticket.order.status, "preparing");
        assert_eq!(
            ticket.line_items.len(),
            2,
            "the refresh re-read the lines for a changed order"
        );
        assert!(
            ticket.stations.is_empty(),
            "no routing rules means broadcast, never a hidden ticket"
        );
    }

    let ready = kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "ready".into(),
            app.state(),
        )
        .await,
    );
    assert_eq!(ready.status, "ready");
    assert!(ready.ready_at.is_some(), "ready stamps ready_at");

    // Served leaves the queue, so the refreshed snapshot must drop it.
    let served = kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "served".into(),
            app.state(),
        )
        .await,
    );
    assert_eq!(served.status, "served");
    assert!(
        snapshot_ids(&app.state::<AppState>()).is_empty(),
        "a served ticket is not on the reconnect snapshot"
    );

    // And the one BACKWARD move an operator can make goes through the dedicated
    // recall writer: served -> preparing is allowed where a plain update refuses.
    let recalled = kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "preparing".into(),
            app.state(),
        )
        .await,
    );
    assert_eq!(
        recalled.status, "preparing",
        "the Expo recall took the recall path"
    );
    assert_eq!(
        snapshot_ids(&app.state::<AppState>()),
        vec!["kds-a".to_string()],
        "the recalled ticket is back on the snapshot"
    );

    // A ticket another instance owns is refused as NotFound (no probing).
    let hidden = update_kds_status_scoped(
        KDS_TOKEN.into(),
        "kds-b".into(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(hidden.is_err(), "a hidden ticket cannot be transitioned");
    let ghost = update_kds_status_scoped(
        KDS_TOKEN.into(),
        "kds-does-not-exist".into(),
        "preparing".into(),
        app.state(),
    )
    .await;
    assert!(ghost.is_err());
}

#[tokio::test]
async fn a_line_bump_and_a_replaced_item_list_answer_on_the_ticket() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);

    let bumped = kds_ok(
        "update_kds_line_item_status_scoped",
        update_kds_line_item_status_scoped(
            KDS_TOKEN.into(),
            "kds-l1".into(),
            "preparing".into(),
            app.state(),
        )
        .await,
    );
    assert_eq!(bumped.item_status, "preparing");
    assert_eq!(bumped.kds_order_id, "kds-a");
    assert!(bumped.started_at.is_some(), "the bump stamps started_at");

    // The dirty-order refresh replaced kds-a lines with the live rows.
    {
        let st = app.state::<AppState>();
        let snapshot = st.kds_queue_cache.read().unwrap();
        let ticket = snapshot
            .tickets
            .iter()
            .find(|ticket| ticket.order.id == "kds-a")
            .expect("the bump refreshed its own ticket");
        assert_eq!(ticket.line_items.len(), 2);
        let bumped_row = ticket
            .line_items
            .iter()
            .find(|item| item.id == "kds-l1")
            .expect("the bumped line is in the refreshed ticket");
        assert_eq!(bumped_row.item_status, "preparing");
    }

    // Replacing the item list re-derives the summary and count from the rows.
    let replaced = kds_ok(
        "update_kds_order_items_scoped",
        update_kds_order_items_scoped(
            KDS_TOKEN.into(),
            kasirmu_core::UpdateKdsOrderItemsInput {
                id: "kds-a".into(),
                items_summary: String::default(),
                item_count: 0,
                line_items: Some(vec![
                    kasirmu_core::CreateKdsLineItemInput {
                        sku: "NASI-GORENG".into(),
                        display_name: "Nasi Goreng".into(),
                        qty: 2,
                        course: Some("main".into()),
                        modifiers: Vec::new(),
                    },
                    kasirmu_core::CreateKdsLineItemInput {
                        sku: "ES-TEH".into(),
                        display_name: "Es Teh".into(),
                        qty: 1,
                        course: Some("beverage".into()),
                        modifiers: Vec::new(),
                    },
                ]),
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(
        replaced.items_summary, "Nasi Goreng x2, Es Teh",
        "the summary is derived from the rows, not from the wire fields"
    );
    assert_eq!(
        replaced.item_count, 3,
        "the count is the total QUANTITY (2 + 1), not the row count"
    );

    // The replacement is a transition like the bump above: the shared
    // reconnect snapshot must carry the NEW summary/count and the NEW
    // line rows, not the pre-replacement ticket a reconnecting peer
    // would otherwise be served until some later transition.
    {
        let st = app.state::<AppState>();
        let snapshot = st.kds_queue_cache.read().unwrap();
        let ticket = snapshot
            .tickets
            .iter()
            .find(|ticket| ticket.order.id == "kds-a")
            .expect("the item replacement refreshed its own ticket");
        assert_eq!(ticket.order.items_summary, "Nasi Goreng x2, Es Teh");
        assert_eq!(ticket.order.item_count, 3);
        assert_eq!(ticket.line_items.len(), 2);
        assert!(
            ticket
                .line_items
                .iter()
                .all(|item| item.id != "kds-l1" && item.id != "kds-l2"),
            "the snapshot carries the replacement rows, not the bumped pre-replacement lines: {:?}",
            ticket.line_items
        );
    }

    // The legacy shape (summary only) still works, and its two refusals hold.
    let summary_only = kds_ok(
        "update_kds_order_items_scoped",
        update_kds_order_items_scoped(
            KDS_TOKEN.into(),
            kasirmu_core::UpdateKdsOrderItemsInput {
                id: "kds-a".into(),
                items_summary: "Nasi Goreng x2, Es Teh".into(),
                item_count: 2,
                line_items: None,
            },
            app.state(),
        )
        .await,
    );
    assert_eq!(summary_only.item_count, 2);

    let blank = update_kds_order_items_scoped(
        KDS_TOKEN.into(),
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: "kds-a".into(),
            items_summary: "   ".into(),
            item_count: 1,
            line_items: None,
        },
        app.state(),
    )
    .await;
    assert!(blank.is_err(), "a blank summary is refused, not stored");

    let empty_list = update_kds_order_items_scoped(
        KDS_TOKEN.into(),
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: "kds-a".into(),
            items_summary: "ignored".into(),
            item_count: 1,
            line_items: Some(Vec::new()),
        },
        app.state(),
    )
    .await;
    assert!(empty_list.is_err(), "an empty replacement list is refused");

    // Hidden and ghost tickets refuse the item-list write too.
    let hidden = update_kds_order_items_scoped(
        KDS_TOKEN.into(),
        kasirmu_core::UpdateKdsOrderItemsInput {
            id: "kds-b".into(),
            items_summary: "x".into(),
            item_count: 1,
            line_items: None,
        },
        app.state(),
    )
    .await;
    assert!(hidden.is_err());
}

#[tokio::test]
async fn the_chit_and_creation_doors_answer_without_a_kitchen_printer() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);

    // Empty hardware registry: no kitchen printer, no default printer.
    let printed = kds_ok(
        "print_kds_chit_scoped",
        print_kds_chit_scoped(KDS_TOKEN.into(), "kds-a".into(), app.state()).await,
    );
    assert!(!printed, "no printer registered means the chit is skipped");
    let ghost = kds_ok(
        "print_kds_chit_scoped",
        print_kds_chit_scoped(KDS_TOKEN.into(), "kds-does-not-exist".into(), app.state()).await,
    );
    assert!(!ghost, "an unknown order is skipped as well");

    // The helper the screen calls directly, and the batch fan-out over nothing.
    let order = kds_ok(
        "get_kds_order_scoped",
        get_kds_order_scoped(KDS_TOKEN.into(), "kds-a".into(), app.state()).await,
    )
    .expect("the visible ticket reads by id");
    let st = app.state::<AppState>();
    let direct = print_kds_chit_for_order(&order, &st.registry, None).await;
    assert!(!direct);
    // The Some(app) arm of sink_for is NOT reachable here: these helpers take
    // Option<&tauri::AppHandle> (the Wry runtime) while a mock app carries
    // MockRuntime, so the sink can only be built in a real application build.
    try_auto_print_kds_chits(&[], &st.registry, None).await;

    // A sale whose lines are not kitchen items fans out to NO ticket, and the
    // shim therefore publishes nothing and skips the cache refresh.
    let created = kds_ok(
        "create_kds_order_from_sale_scoped",
        create_kds_order_from_sale_scoped(KDS_TOKEN.into(), "sale-kds-1".into(), app.state()).await,
    );
    assert!(
        created.is_empty(),
        "a sale with no restaurant line makes no ticket: {created:?}"
    );
    assert!(
        snapshot_ids(&st).is_empty(),
        "an empty fan-out does not touch the snapshot"
    );

    // sale-kds-2 carries one restaurant line in the grill zone: the fan-out
    // creates the ticket, publishes OrderPlaced for it, then refreshes the
    // snapshot once for the batch.
    let fanned = kds_ok(
        "create_kds_order_from_sale_scoped",
        create_kds_order_from_sale_scoped(KDS_TOKEN.into(), "sale-kds-2".into(), app.state()).await,
    );
    assert_eq!(fanned.len(), 1, "one zone, one ticket: {fanned:?}");
    assert_eq!(fanned[0].kitchen_zone.as_deref(), Some("grill"));
    assert_eq!(fanned[0].status, "pending");
    assert_eq!(fanned[0].sale_id, "sale-kds-2");
    let snapshot = snapshot_ids(&st);
    assert!(
        snapshot.contains(&fanned[0].id),
        "the fan-out refreshed the snapshot: {snapshot:?}"
    );
}

/// A per-ticket read failure must refuse the whole refresh, exactly as a
/// queue-read failure does: publishing the ticket line-less (line read
/// failed) or broadcast-routed (station resolve failed) would degrade
/// the snapshot every reconnecting peer is served, so the previous
/// snapshot stays in place. Sibling of the setup_lan snapshot rebuild,
/// which already refuses partial rebuilds.
#[tokio::test]
async fn a_partial_ticket_read_refuses_the_queue_cache_refresh() {
    for broken_table in ["kds_line_items", "kds_devices"] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        // Sentinel previous snapshot: known stamp, lines and routing.
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            assert_eq!(guard.tickets[0].line_items.len(), 2);
            guard.generated_at = "sentinel".into();
            guard.tickets[0].stations = vec!["grill-1".into()];
        }
        // Break only the per-ticket read; the queue query still succeeds.
        {
            let conn = state.db_manager.open_store(KDS_STORE).unwrap();
            let db = conn.lock().unwrap();
            db.execute_batch(&format!(
                "ALTER TABLE {broken_table} RENAME TO {broken_table}_gone;"
            ))
            .unwrap();
        }
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, Some("kds-a")).await;
        }
        let guard = cache.read().unwrap();
        assert_eq!(
            guard.generated_at, "sentinel",
            "broken {broken_table}: a partial refresh must not replace the snapshot"
        );
        assert_eq!(
            guard.tickets[0].line_items.len(),
            2,
            "broken {broken_table}"
        );
        assert_eq!(
            guard.tickets[0].stations,
            vec!["grill-1".to_string()],
            "broken {broken_table}: routing must not degrade to broadcast"
        );
    }
}

/// The cached snapshot is shared with the setup_lan rebuild, which
/// appends tickets across every open store, so the same ticket id can
/// appear twice (one per store) and a cached ticket can carry the same
/// line id twice. Reusing either verbatim is ambiguous: the map
/// collect silently kept the LAST duplicate ticket (another store's
/// lines and routing), and duplicate line ids make a peer's bump or
/// recall name two rows at once. An ambiguous cache entry is a miss:
/// the refresh re-reads that ticket's lines and stations from this
/// store and publishes exactly one ticket with the live rows.
#[tokio::test]
async fn a_duplicate_bearing_cached_ticket_is_re_read_not_reused() {
    for poison in ["duplicate-ticket", "duplicate-line"] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            assert_eq!(guard.tickets[0].line_items.len(), 2);
            if poison == "duplicate-ticket" {
                let mut duplicate = guard.tickets[0].clone();
                duplicate.line_items.truncate(1);
                duplicate.stations = vec!["wrong-store".into()];
                guard.tickets.push(duplicate);
            } else {
                let duplicate_line = guard.tickets[0].line_items[0].clone();
                guard.tickets[0].line_items[1] = duplicate_line;
            }
        }
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        let guard = cache.read().unwrap();
        assert_eq!(
            guard.tickets.len(),
            1,
            "{poison}: exactly one ticket is published: {guard:?}"
        );
        let mut line_ids: Vec<&str> = guard.tickets[0]
            .line_items
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        line_ids.sort_unstable();
        assert_eq!(
            line_ids,
            vec!["kds-l1", "kds-l2"],
            "{poison}: the live lines replace the ambiguous cache entry"
        );
        assert!(
            guard.tickets[0].stations.is_empty(),
            "{poison}: routing is re-read, never the duplicate's: {:?}",
            guard.tickets[0].stations
        );
    }
}

/// The setup_lan snapshot rebuild refuses a rebuild carrying a
/// malformed ticket/line/station identity and keeps the previous
/// snapshot, but this local-transition refresh is the other writer of
/// the same cache: it assembled tickets straight from the store DB
/// (queue rows, per-order lines, resolved station device ids) and
/// published them unchecked. A blank ticket id names nothing a peer
/// bump/recall can exact-match (and a recall for "" would land on it),
/// a blank line id is unaddressable the same way, and a blank station
/// entry makes the ticket look routed while matching no scoped peer.
/// None of these is a trustworthy refresh: refuse it whole, exactly
/// like a partial read, and keep the previous snapshot.
#[tokio::test]
async fn a_malformed_identity_refuses_the_queue_cache_refresh() {
    for poison in ["blank-ticket", "blank-line", "blank-station"] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        // Sentinel previous snapshot: known stamp, lines and routing.
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            assert_eq!(guard.tickets[0].line_items.len(), 2);
            guard.generated_at = "sentinel".into();
            guard.tickets[0].stations = vec!["grill-1".into()];
        }
        // Poison one identity source in the store DB; every read the
        // refresh makes still succeeds.
        {
            let conn = state.db_manager.open_store(KDS_STORE).unwrap();
            let db = conn.lock().unwrap();
            let sql = match poison {
                "blank-ticket" => format!(
                    r#"INSERT INTO sales (id, total_minor, currency, line_count, status)
                           VALUES ('sale-kds-poison', 1000, 'IDR', 1, 'completed');
                       INSERT INTO kds_orders (id, sale_id, store_id, target_instance_id, status,
                                               items_summary, item_count, display_number, kitchen_zone,
                                               priority, ticket_prefix, received_at)
                       VALUES ('  ', 'sale-kds-poison', 'default', '{own}', 'pending',
                               'Poison x1', 1, 99, 'grill', 0, '', '2026-12-28T10:02:00.000Z');
                       INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, course,
                                                   line_position, item_status)
                       VALUES ('kds-lp', '  ', 'POISON', 'Poison', 1, 'main', 0, 'pending');"#,
                    own = KDS_INSTANCE,
                ),
                "blank-line" => {
                    r#"INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, course,
                                                   line_position, item_status)
                       VALUES ('', 'kds-a', 'POISON', 'Poison', 1, 'main', 2, 'pending');"#
                        .to_string()
                }
                _ => r#"INSERT OR IGNORE INTO terminals (id, name, device_id, is_active)
                           VALUES ('terminal-1', 'POS', 'dev-terminal-1', 1);
                       INSERT INTO kds_devices (id, name, restaurant_pos_id, station_ids, is_active)
                       VALUES (' ', 'Blank Station', 'terminal-1', '[]', 1);"#
                    .to_string(),
            };
            db.execute_batch(&sql).unwrap();
        }
        {
            let ctx = state.bridge_ctx();
            // Dirty kds-a so its lines/stations are re-read, not reused.
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, Some("kds-a")).await;
        }
        let guard = cache.read().unwrap();
        assert_eq!(
            guard.generated_at, "sentinel",
            "{poison}: a malformed-identity refresh must not replace the snapshot"
        );
        assert_eq!(guard.tickets.len(), 1, "{poison}: {guard:?}");
        assert_eq!(guard.tickets[0].order.id, "kds-a", "{poison}");
        assert_eq!(guard.tickets[0].line_items.len(), 2, "{poison}");
        assert_eq!(
            guard.tickets[0].stations,
            vec!["grill-1".to_string()],
            "{poison}: routing must not degrade to the malformed station"
        );
    }
}

/// Twin of the mobile placed-ticket refusal: a cached ticket carrying
/// a line resident on ANOTHER ticket must not be reused. The shared
/// snapshot is appended across stores by setup_lan, so the same line
/// id can arrive under two tickets (parentage rewritten per store),
/// and a foreign line (its kds_order_id naming the other ticket) can
/// ride in on one. Either shape publishes one line id on two tickets,
/// so a peer bump/recall names two rows and can steal the line from
/// its real ticket. Both are ambiguous cache entries: re-read live.
#[tokio::test]
async fn a_cached_ticket_carrying_another_tickets_line_is_re_read_not_reused() {
    for poison in ["foreign-line", "resident-elsewhere", "foreign-absent"] {
        let (state, _temp_dir) = kds_state();
        {
            let conn = state.db_manager.open_store(KDS_STORE).unwrap();
            let db = conn.lock().unwrap();
            db.execute_batch(&format!(
                r#"INSERT INTO kds_orders (id, sale_id, store_id, target_instance_id, status,
                                           items_summary, item_count, display_number, kitchen_zone,
                                           priority, ticket_prefix, received_at)
                   VALUES ('kds-d', 'sale-kds-1', 'default', '{own}', 'pending',
                           'Soup x1', 1, 14, 'soup', 0, '', '2026-12-28T10:03:00.000Z');
                   INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, course,
                                               line_position, item_status)
                   VALUES ('kds-ld1', 'kds-d', 'SOUP', 'Soup', 1, 'main', 0, 'pending');"#,
                own = KDS_INSTANCE,
            ))
            .unwrap();
        }
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 2, "seeded refresh: {guard:?}");
            let foreign = guard
                .tickets
                .iter()
                .find(|ticket| ticket.order.id == "kds-d")
                .expect("second ticket seeded")
                .line_items[0]
                .clone();
            let ticket_a = guard
                .tickets
                .iter_mut()
                .find(|ticket| ticket.order.id == "kds-a")
                .expect("first ticket seeded");
            ticket_a.line_items[1] = foreign;
            if poison == "resident-elsewhere" {
                // Same line id resident on both tickets, parentage
                // matching each carrier (the multi-store shape).
                ticket_a.line_items[1].kds_order_id = "kds-a".into();
            }
            if poison == "foreign-absent" {
                // The line's real ticket is not in the snapshot at
                // all (hidden/served): only the foreign parentage
                // betrays it, no second carrier exists to collide.
                ticket_a.line_items[1].id = "kds-lb1".into();
                ticket_a.line_items[1].kds_order_id = "kds-b".into();
            }
        }
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        let guard = cache.read().unwrap();
        assert_eq!(guard.tickets.len(), 2, "{poison}: {guard:?}");
        for ticket in &guard.tickets {
            let line_ids: Vec<&str> = ticket
                .line_items
                .iter()
                .map(|item| item.id.as_str())
                .collect();
            let expected: Vec<&str> = if ticket.order.id == "kds-a" {
                vec!["kds-l1", "kds-l2"]
            } else {
                vec!["kds-ld1"]
            };
            assert_eq!(
                line_ids, expected,
                "{poison}: {} must carry only its live lines",
                ticket.order.id
            );
            assert!(
                ticket
                    .line_items
                    .iter()
                    .all(|item| item.kds_order_id == ticket.order.id),
                "{poison}: no foreign line on {}",
                ticket.order.id
            );
        }
    }
}

/// Twin of the setup_lan rebuild refusal, on this local-transition
/// writer of the same cache: a ticket whose line positions are
/// negative or duplicated is not a shape the producer mints (it
/// enumerates the ticket's lines, 0-based and unique) and the peer
/// board orders by course then position with no tiebreak, so a
/// reconnecting peer refuses such a discovered ticket whole.
/// Publishing it from a copied/restored store DB would drop the
/// ticket on the peer instead of keeping the previous snapshot:
/// refuse the refresh whole, like a malformed identity.
#[tokio::test]
async fn an_implausible_line_position_refuses_the_queue_cache_refresh() {
    for poison in ["negative-position", "duplicate-position"] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        // Sentinel previous snapshot: known stamp, lines and routing.
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            assert_eq!(guard.tickets[0].line_items.len(), 2);
            guard.generated_at = "sentinel".into();
            guard.tickets[0].stations = vec!["grill-1".into()];
        }
        // Poison one line position in the store DB (kds-l1 sits at 0,
        // kds-l2 at 1); every read the refresh makes still succeeds.
        {
            let conn = state.db_manager.open_store(KDS_STORE).unwrap();
            let db = conn.lock().unwrap();
            let sql = if poison == "negative-position" {
                "UPDATE kds_line_items SET line_position = -1 WHERE id = 'kds-l2'"
            } else {
                "UPDATE kds_line_items SET line_position = 0 WHERE id = 'kds-l2'"
            };
            db.execute_batch(sql).unwrap();
        }
        {
            let ctx = state.bridge_ctx();
            // Dirty kds-a so its lines are re-read, not reused.
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, Some("kds-a")).await;
        }
        let guard = cache.read().unwrap();
        assert_eq!(
            guard.generated_at, "sentinel",
            "{poison}: an implausible-position refresh must not replace the snapshot"
        );
        assert_eq!(guard.tickets.len(), 1, "{poison}: {guard:?}");
        assert_eq!(guard.tickets[0].line_items.len(), 2, "{poison}");
        assert_eq!(
            guard.tickets[0].stations,
            vec!["grill-1".to_string()],
            "{poison}: routing must not degrade"
        );
    }
}

/// A poisoned CACHE entry must heal, not wedge every later refresh:
/// the final plausibility check refuses the whole refresh and keeps
/// the previous snapshot, so reusing a cached ticket whose lines
/// carry implausible positions (or a blank line/station identity)
/// for an unchanged order refuses forever until that order turns
/// dirty. Like an ambiguous entry, an implausible cached ticket is
/// a miss: re-read its lines and stations live, where plausible
/// rows replace the poison. A genuinely implausible LIVE read still
/// refuses whole (pinned above).
#[tokio::test]
async fn an_implausible_cached_ticket_is_re_read_not_reused() {
    for poison in [
        "negative-position",
        "duplicate-position",
        "blank-line",
        "blank-station",
    ] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        // Poison only the cached snapshot; live DB rows stay plausible.
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            assert_eq!(guard.tickets[0].line_items.len(), 2);
            guard.generated_at = "sentinel".into();
            guard.tickets[0].stations = vec!["grill-1".into()];
            match poison {
                "negative-position" => guard.tickets[0].line_items[1].line_position = -1,
                "duplicate-position" => guard.tickets[0].line_items[1].line_position = 0,
                "blank-line" => guard.tickets[0].line_items[1].id = " ".into(),
                _ => guard.tickets[0].stations = vec![" ".into()],
            }
        }
        {
            let ctx = state.bridge_ctx();
            // No dirty order: the unchanged ticket would be reused.
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        let guard = cache.read().unwrap();
        assert_ne!(
            guard.generated_at, "sentinel",
            "{poison}: a poisoned cache entry must heal, not refuse forever"
        );
        assert_eq!(guard.tickets.len(), 1, "{poison}: {guard:?}");
        let line_ids: Vec<&str> = guard.tickets[0]
            .line_items
            .iter()
            .map(|item| item.id.as_str())
            .collect();
        assert_eq!(line_ids, vec!["kds-l1", "kds-l2"], "{poison}: live lines");
        let positions: Vec<i64> = guard.tickets[0]
            .line_items
            .iter()
            .map(|item| item.line_position)
            .collect();
        assert_eq!(positions, vec![0, 1], "{poison}: live positions");
        assert!(
            guard.tickets[0].stations.is_empty(),
            "{poison}: routing is re-read live: {:?}",
            guard.tickets[0].stations
        );
    }
}

// ── The cache refresh's two unreadable-state arms ─────────────────────────

/// A refresh whose queue read fails logs and returns, leaving the previous
/// snapshot in place: a reconnecting KDS peer must never be served a
/// half-built queue just because one read failed.
#[tokio::test]
async fn a_failed_queue_read_keeps_the_previous_snapshot() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);
    let state = app.state::<AppState>();
    state.inner().kds_queue_cache.write().unwrap().generated_at = "sentinel-snapshot".into();
    let ctx = state.inner().bridge_ctx();

    refresh_kds_queue_cache(&ctx, "ghost-token", &state.inner().kds_queue_cache, None).await;

    assert_eq!(
        state.inner().kds_queue_cache.read().unwrap().generated_at,
        "sentinel-snapshot",
        "a failed read must leave the snapshot untouched, not clear it"
    );
}

/// A poisoned snapshot lock must heal on the next refresh, not wedge the
/// cache for the session: the LAN provider maps a poisoned read to an
/// empty queue, so discarding every rebuild served reconnecting peers
/// no tickets at all. The snapshot is replaced whole, so recovering
/// the guard cannot publish half-written state.
#[tokio::test]
async fn a_poisoned_snapshot_lock_heals_on_the_next_refresh() {
    let (state, _temp_dir) = kds_state();
    let app = kds_mock_app(state);
    let state = app.state::<AppState>();
    let cache = state.inner().kds_queue_cache.clone();
    std::thread::spawn(move || {
        let _guard = cache.write().unwrap();
        panic!("poison the snapshot lock on purpose");
    })
    .join()
    .ok();
    assert!(state.inner().kds_queue_cache.read().is_err());

    let ctx = state.inner().bridge_ctx();
    refresh_kds_queue_cache(&ctx, KDS_TOKEN, &state.inner().kds_queue_cache, None).await;

    // The provider's exact read shape: a poisoned lock used to make
    // this an empty snapshot, indistinguishable from an empty queue.
    let served = state
        .inner()
        .kds_queue_cache
        .read()
        .ok()
        .as_deref()
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        served
            .tickets
            .iter()
            .map(|ticket| ticket.order.id.as_str())
            .collect::<Vec<_>>(),
        vec!["kds-a"],
        "the refresh must publish the live queue through the poisoned lock"
    );
    assert_eq!(served.tickets[0].line_items.len(), 2, "{served:?}");
    assert!(
        state.inner().kds_queue_cache.read().is_ok(),
        "the poison must be cleared once the whole snapshot is swapped in"
    );
}

/// The reconnect snapshot is shared with the `setup_lan` rebuild, which
/// collects every active ticket in every open store with no instance
/// filter, while this refresh reads only the session's store and
/// instance. Replacing the whole snapshot from that scoped read
/// evicted every other instance's (and every other store's) ticket:
/// a kitchen-2 peer reconnecting after a local transition was served
/// a queue with its ticket missing until the next uplink rebuild.
/// A cached ticket this session cannot see is foreign, not served,
/// so the refresh must carry it over; only this session's own
/// tickets leave by leaving the scoped queue.
#[tokio::test]
async fn a_scoped_refresh_preserves_foreign_snapshot_tickets() {
    for foreign in ["other-instance", "other-store"] {
        let (state, _temp_dir) = kds_state();
        let cache = state.kds_queue_cache.clone();
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        // Seed the snapshot the setup_lan rebuild would have written:
        // this session's ticket plus one it cannot see.
        {
            let mut guard = cache.write().unwrap();
            assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
            let mut ticket = guard.tickets[0].clone();
            ticket.order.id = "kds-foreign".into();
            ticket.line_items.truncate(1);
            ticket.line_items[0].id = "kds-lforeign".into();
            ticket.line_items[0].kds_order_id = "kds-foreign".into();
            if foreign == "other-instance" {
                ticket.order.target_instance_id = Some(OTHER_INSTANCE.into());
            } else {
                ticket.order.store_id = Some("other-store".into());
            }
            guard.tickets.push(ticket);
        }
        {
            let ctx = state.bridge_ctx();
            refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
        }
        let mut ids = snapshot_ids(&state);
        ids.sort_unstable();
        assert_eq!(
            ids,
            vec!["kds-a".to_string(), "kds-foreign".to_string()],
            "{foreign}: the scoped refresh must not evict a ticket it cannot see"
        );
    }
}

/// The foreign-ticket carry-over above reads the cached snapshot
/// through the same lock the write side already recovers from
/// poison. A poisoned read used to skip the whole cache scan, so
/// the refresh saw no foreign ticket to carry and replaced the
/// shared snapshot with this session's tickets alone -- evicting
/// another instance's ticket exactly as the unscoped replace did,
/// with the poison then cleared so nothing looked wrong. The
/// snapshot is replaced whole, so recovering the read guard cannot
/// publish half-written state.
#[tokio::test]
async fn a_poisoned_snapshot_lock_still_preserves_foreign_tickets_on_refresh() {
    let (state, _temp_dir) = kds_state();
    let cache = state.kds_queue_cache.clone();
    {
        let ctx = state.bridge_ctx();
        refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
    }
    {
        let mut guard = cache.write().unwrap();
        assert_eq!(guard.tickets.len(), 1, "seeded refresh: {guard:?}");
        let mut ticket = guard.tickets[0].clone();
        ticket.order.id = "kds-foreign".into();
        ticket.line_items.truncate(1);
        ticket.line_items[0].id = "kds-lforeign".into();
        ticket.line_items[0].kds_order_id = "kds-foreign".into();
        ticket.order.target_instance_id = Some(OTHER_INSTANCE.into());
        guard.tickets.push(ticket);
    }
    let poison_cache = cache.clone();
    std::thread::spawn(move || {
        let _guard = poison_cache.write().unwrap();
        panic!("poison the snapshot lock on purpose");
    })
    .join()
    .ok();
    assert!(cache.read().is_err(), "the lock must start poisoned");

    {
        let ctx = state.bridge_ctx();
        refresh_kds_queue_cache(&ctx, KDS_TOKEN, &cache, None).await;
    }

    let mut ids = snapshot_ids(&state);
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec!["kds-a".to_string(), "kds-foreign".to_string()],
        "a poisoned cache read must not evict a ticket this session cannot see"
    );
    assert!(
        cache.read().is_ok(),
        "the poison must be cleared once the whole snapshot is swapped in"
    );
}

/// The cached terminal identity can hold a legacy provisioning row
/// verbatim (padded, blank, or garbled), while peers bind the claimed
/// `bumped_by` identity exactly: a padded spelling names no bound
/// terminal and a blank/control spelling is not an identity at all.
/// The bump doors must normalise the cache before publishing, reading
/// blank/garbled as absent (an unattributed bump still publishes),
/// exactly as the table-lease doors already do.
#[tokio::test]
async fn bump_doors_normalise_cached_terminal_identity() {
    struct Capture(Arc<std::sync::Mutex<Vec<KdsSyncEvent>>>);
    impl foundation::contracts::EventHandler<KdsSyncEvent> for Capture {
        fn handle(&self, event: &KdsSyncEvent) -> foundation::contracts::ModuleResult {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }
    }

    let (state, _temp_dir) = kds_state();
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    state
        .kernel
        .lock()
        .await
        .event_bus()
        .subscribe("kds.sync", Box::new(Capture(captured.clone())));
    let app = kds_mock_app(state);
    let state = app.state::<AppState>();
    let bumped_by = |captured: &Arc<std::sync::Mutex<Vec<KdsSyncEvent>>>| {
        captured
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                KdsSyncEvent::OrderReady(e) => Some(e.bumped_by.clone()),
                KdsSyncEvent::LineItemBumped(e) => Some(e.bumped_by.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    *state.inner().terminal_id.lock().await = Some("  desktop-7  ".to_string());
    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "ready".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        bumped_by(&captured),
        vec![Some("desktop-7".to_string())],
        "order_ready must carry the trimmed identity peers can bind"
    );

    *state.inner().terminal_id.lock().await = Some("   ".to_string());
    kds_ok(
        "update_kds_line_item_status_scoped",
        update_kds_line_item_status_scoped(
            KDS_TOKEN.into(),
            "kds-l1".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    *state.inner().terminal_id.lock().await = Some("desk\u{7}top".to_string());
    kds_ok(
        "update_kds_line_item_status_scoped",
        update_kds_line_item_status_scoped(
            KDS_TOKEN.into(),
            "kds-l2".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        bumped_by(&captured),
        vec![Some("desktop-7".to_string()), None, None],
        "a blank or garbled cached identity is absent, never a named bumper"
    );
}

/// The ticket/sale identities a status frame carries are matched
/// verbatim by every peer, so a legacy row holding a padded sale
/// spelling must publish the trimmed identity peers hold instead of
/// a frame that exact-matches nothing while the local transition
/// answers Ok. A blank or garbled sale identity names no sale a
/// peer holds: publish nothing, still answering Ok locally.
#[tokio::test]
async fn status_door_normalises_carried_sale_identity_and_skips_blank() {
    struct Capture(Arc<std::sync::Mutex<Vec<KdsSyncEvent>>>);
    impl foundation::contracts::EventHandler<KdsSyncEvent> for Capture {
        fn handle(&self, event: &KdsSyncEvent) -> foundation::contracts::ModuleResult {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }
    }

    let (state, _temp_dir) = kds_state();
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    state
        .kernel
        .lock()
        .await
        .event_bus()
        .subscribe("kds.sync", Box::new(Capture(captured.clone())));
    let app = kds_mock_app(state);
    let state = app.state::<AppState>();
    let set_sale_id = |sale_id: &str| {
        let conn = state.inner().db_manager.open_store(KDS_STORE).unwrap();
        let db = conn.lock().unwrap();
        // A legacy row can hold a spelling no sales row carries; the
        // FK would refuse seeding it through the normal door.
        db.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        db.execute(
            "UPDATE kds_orders SET sale_id = ?1 WHERE id = 'kds-a'",
            [sale_id],
        )
        .unwrap();
        db.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    };
    let sale_ids = |captured: &Arc<std::sync::Mutex<Vec<KdsSyncEvent>>>| {
        captured
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                KdsSyncEvent::OrderReady(e) => Some(e.sale_id.clone()),
                KdsSyncEvent::Recalled(e) => Some(e.sale_id.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    set_sale_id("  sale-kds-1  ");
    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        sale_ids(&captured),
        vec!["sale-kds-1".to_string()],
        "the recall frame must carry the trimmed sale identity peers can match"
    );

    set_sale_id("   ");
    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "ready".into(),
            state.clone(),
        )
        .await,
    );
    set_sale_id("sale-kds-1\u{7}");
    {
        // ready -> preparing is refused at this door, so rewind the
        // row directly and take the ready transition again.
        let conn = state.inner().db_manager.open_store(KDS_STORE).unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE kds_orders SET status = 'preparing' WHERE id = 'kds-a'",
            [],
        )
        .unwrap();
    }
    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "ready".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        sale_ids(&captured),
        vec!["sale-kds-1".to_string()],
        "a blank or garbled carried sale identity must publish no status frame"
    );
}

fn carried_order(status: &str) -> KdsOrder {
    KdsOrder {
        id: "kds-1".into(),
        sale_id: "sale-1".into(),
        store_id: Some("store-1".into()),
        target_instance_id: None,
        status: status.into(),
        items_summary: "Nasi Goreng x2".into(),
        item_count: 2,
        display_number: Some(12),
        ticket_prefix: "K".into(),
        received_at: "2026-12-28T10:00:00.000Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: Some("grill".into()),
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

fn carried_line() -> kasirmu_core::KdsLineItem {
    kasirmu_core::KdsLineItem {
        id: "line-9".into(),
        kds_order_id: "kds-1".into(),
        sku: "NASI-GORENG".into(),
        display_name: "Nasi Goreng".into(),
        qty: 2,
        course: Some("main".into()),
        modifiers: vec![],
        line_position: 0,
        item_status: "pending".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        created_at: "2026-12-28T10:00:00.000Z".into(),
    }
}

/// Every identity a published frame carries — ticket, sale, store,
/// station, line, sku — is exact-matched by peers, so padded
/// legacy spellings publish trimmed in all three producer frames,
/// not verbatim spellings no peer can match.
#[test]
fn carried_identities_are_normalised_in_every_frame() {
    let mut order = carried_order("ready");
    order.id = "  kds-1  ".into();
    order.sale_id = "  sale-1  ".into();
    order.store_id = Some("  store-1  ".into());
    let stations = vec!["  grill-1  ".to_string()];

    match kds_status_event(
        &order,
        Some(stations.clone()),
        Some("desktop-7".into()),
        "2027-01-01T01:16:00Z".into(),
    ) {
        Some(KdsSyncEvent::OrderReady(e)) => {
            assert_eq!(e.kds_order_id, "kds-1");
            assert_eq!(e.sale_id, "sale-1");
            assert_eq!(e.stations, vec!["grill-1".to_string()]);
        }
        other => panic!("padded carried identities still publish ready: {other:?}"),
    }

    let mut line = carried_line();
    line.id = "  line-9  ".into();
    line.kds_order_id = "  kds-1  ".into();
    line.sku = "  NASI-GORENG  ".into();
    match kds_placed_event(
        &order,
        Some(stations.clone()),
        vec![line.clone()],
        "2027-01-01T01:16:00Z".into(),
    ) {
        Some(KdsSyncEvent::OrderPlaced(e)) => {
            assert_eq!(e.kds_order_id, "kds-1");
            assert_eq!(e.sale_id, "sale-1");
            assert_eq!(e.store_id.as_deref(), Some("store-1"));
            assert_eq!(e.stations, vec!["grill-1".to_string()]);
            assert_eq!(e.items[0].id, "line-9");
            assert_eq!(e.items[0].kds_order_id, "kds-1");
            assert_eq!(e.items[0].sku, "NASI-GORENG");
        }
        other => panic!("padded carried identities still publish placed: {other:?}"),
    }

    match kds_line_bumped_event(
        &line,
        "  sale-1  ",
        Some(stations),
        Some("desktop-7".into()),
        "2027-01-01T01:16:00Z".into(),
    ) {
        Some(KdsSyncEvent::LineItemBumped(e)) => {
            assert_eq!(e.kds_order_id, "kds-1");
            assert_eq!(e.sale_id, "sale-1");
            assert_eq!(e.line_item_id, "line-9");
            assert_eq!(e.stations, vec!["grill-1".to_string()]);
        }
        other => panic!("padded carried identities still publish bump: {other:?}"),
    }
}

/// A blank or garbled carried identity names nothing a peer
/// holds, so no frame publishes — including a present-but-blank
/// store (absent stays legitimate) and a blank station entry
/// (dropping it could turn a routed ticket into a broadcast).
#[test]
fn blank_or_garbled_carried_identity_publishes_no_frame() {
    let at = "2027-01-01T01:16:00Z".to_string();
    for bad in ["", "   ", "kds-1\u{7}"] {
        let mut order = carried_order("preparing");
        order.id = bad.into();
        assert!(
            kds_status_event(&order, Some(vec![]), None, at.clone()).is_none(),
            "ticket {bad:?} must publish no status frame"
        );
        let mut order = carried_order("pending");
        order.store_id = Some(bad.into());
        assert!(
            kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()).is_none(),
            "store {bad:?} must publish no placed frame"
        );
        assert!(
            kds_status_event(
                &carried_order("ready"),
                Some(vec![bad.to_string()]),
                None,
                at.clone()
            )
            .is_none(),
            "station {bad:?} must publish no status frame"
        );
        let mut line = carried_line();
        line.id = bad.into();
        assert!(
            kds_line_bumped_event(&line, "sale-1", Some(vec![]), None, at.clone()).is_none(),
            "line {bad:?} must publish no bump frame"
        );
        let mut line = carried_line();
        line.sku = bad.into();
        assert!(
            kds_placed_event(
                &carried_order("pending"),
                Some(vec![]),
                vec![line],
                at.clone()
            )
            .is_none(),
            "sku {bad:?} must publish no placed frame"
        );
    }

    // Absent store and no stations stay legitimate (legacy /
    // broadcast), and a line naming another ticket refuses whole.
    let mut order = carried_order("pending");
    order.store_id = None;
    assert!(kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()).is_some());
    let mut foreign = carried_line();
    foreign.kds_order_id = "kds-other".into();
    assert!(kds_placed_event(&order, Some(vec![]), vec![foreign], at).is_none());
}

/// Peer ingest refuses a placed ticket whole when its lines cannot
/// describe a real ticket (no lines, impossible quantities, a line
/// id or position carried twice, a non-positive display number, or
/// an unbelievable line stamp), so the publisher must not emit such
/// a frame and report success while the ticket never lands: a
/// failed line read used to publish the ticket line-less via
/// `unwrap_or_default`.
#[test]
fn implausible_placed_shape_publishes_no_frame() {
    let at = "2027-01-01T01:16:00Z".to_string();
    let order = carried_order("pending");
    assert!(
        kds_placed_event(&order, Some(vec![]), vec![], at.clone()).is_none(),
        "a lineless placed frame must not publish"
    );
    for qty in [0, -1] {
        let mut line = carried_line();
        line.qty = qty;
        assert!(
            kds_placed_event(&order, Some(vec![]), vec![line], at.clone()).is_none(),
            "qty {qty} must publish no placed frame"
        );
    }
    let mut overflow = carried_line();
    overflow.qty = i64::MAX;
    let mut second = carried_line();
    second.id = "line-10".into();
    second.line_position = 1;
    assert!(
        kds_placed_event(&order, Some(vec![]), vec![overflow, second], at.clone()).is_none(),
        "quantities summing past i64 must publish no placed frame"
    );
    let mut dup_id = carried_line();
    dup_id.line_position = 1;
    assert!(
        kds_placed_event(
            &order,
            Some(vec![]),
            vec![carried_line(), dup_id],
            at.clone()
        )
        .is_none(),
        "one line id carried twice must publish no placed frame"
    );
    let mut dup_pos = carried_line();
    dup_pos.id = "line-10".into();
    assert!(
        kds_placed_event(
            &order,
            Some(vec![]),
            vec![carried_line(), dup_pos],
            at.clone()
        )
        .is_none(),
        "one line position carried twice must publish no placed frame"
    );
    let mut negative_pos = carried_line();
    negative_pos.line_position = -1;
    assert!(
        kds_placed_event(&order, Some(vec![]), vec![negative_pos], at.clone()).is_none(),
        "a negative line position must publish no placed frame"
    );
    let mut bad_display = carried_order("pending");
    bad_display.display_number = Some(0);
    assert!(
        kds_placed_event(&bad_display, Some(vec![]), vec![carried_line()], at.clone()).is_none(),
        "a non-positive display number must publish no placed frame"
    );
    for created_at in ["", "not-a-stamp", "2999-01-01T00:00:00Z"] {
        let mut line = carried_line();
        line.created_at = created_at.into();
        assert!(
            kds_placed_event(&order, Some(vec![]), vec![line], at.clone()).is_none(),
            "line created_at {created_at:?} must publish no placed frame"
        );
    }
    let mut garbled_progress = carried_line();
    garbled_progress.started_at = Some("not-a-stamp".into());
    assert!(
        kds_placed_event(&order, Some(vec![]), vec![garbled_progress], at).is_none(),
        "a garbled line progress stamp must publish no placed frame"
    );
}

/// Peer ingest refuses a placed ticket whole for a whitespace-only,
/// padded, or ASCII-lowercase `ticket_prefix` (producer stamps it
/// trimmed/ASCII-uppercased, blank as the empty sentinel) or a blank
/// `table_number` (copied from the bound tables row, or `None` for
/// takeaway), so the publisher must not emit such a frame and report
/// success while the ticket never lands. Producer-mintable shapes
/// still publish verbatim: empty/internal-space/non-ASCII-lowercase
/// prefixes, and absent or padded table names (table doors store
/// names untrimmed).
#[test]
fn unbelievable_placed_prefix_or_table_publishes_no_frame() {
    let at = "2027-01-01T01:16:00Z".to_string();
    for prefix in ["   ", " KDS-A", "KDS-A ", "kds-a", "Kds-A"] {
        let mut order = carried_order("pending");
        order.ticket_prefix = prefix.into();
        assert!(
            kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()).is_none(),
            "ticket_prefix {prefix:?} must publish no placed frame"
        );
    }
    for table in ["", "   "] {
        let mut order = carried_order("pending");
        order.table_number = Some(table.into());
        assert!(
            kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()).is_none(),
            "table_number {table:?} must publish no placed frame"
        );
    }
    for prefix in ["", "KDS-A", "KDS A", "KDS-\u{e9}"] {
        let mut order = carried_order("pending");
        order.ticket_prefix = prefix.into();
        order.table_number = Some(" T5 ".into());
        match kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()) {
            Some(KdsSyncEvent::OrderPlaced(e)) => {
                assert_eq!(e.ticket_prefix, prefix);
                assert_eq!(e.table_number.as_deref(), Some(" T5 "));
            }
            other => panic!("producer-mintable prefix {prefix:?} still publishes: {other:?}"),
        }
    }
}

/// Empty `stations` is the broadcast spelling peers honour, so a
/// FAILED station read must never reach a frame as `vec![]`: that
/// widened a routed ticket to every station. Dropping the
/// routing-rules table fails only `resolve_kds_targets`; the local
/// transitions still commit and answer Ok, but no status, placed,
/// or line-bump frame may publish. (A successful read returning
/// no stations stays legitimate broadcast -- pinned by the frame
/// tests above.)
#[tokio::test]
async fn failed_station_read_publishes_no_broadcast_frame() {
    struct Capture(Arc<std::sync::Mutex<Vec<KdsSyncEvent>>>);
    impl foundation::contracts::EventHandler<KdsSyncEvent> for Capture {
        fn handle(&self, event: &KdsSyncEvent) -> foundation::contracts::ModuleResult {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }
    }

    let (state, _temp_dir) = kds_state();
    let captured = Arc::new(std::sync::Mutex::new(Vec::new()));
    state
        .kernel
        .lock()
        .await
        .event_bus()
        .subscribe("kds.sync", Box::new(Capture(captured.clone())));
    let app = kds_mock_app(state);
    let state = app.state::<AppState>();
    {
        let conn = state.inner().db_manager.open_store(KDS_STORE).unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE kds_routing_rules;").unwrap();
    }

    kds_ok(
        "update_kds_status_scoped",
        update_kds_status_scoped(
            KDS_TOKEN.into(),
            "kds-a".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    kds_ok(
        "update_kds_line_item_status_scoped",
        update_kds_line_item_status_scoped(
            KDS_TOKEN.into(),
            "kds-l1".into(),
            "preparing".into(),
            state.clone(),
        )
        .await,
    );
    let placed = kds_ok(
        "create_kds_order_from_sale_scoped",
        create_kds_order_from_sale_scoped(KDS_TOKEN.into(), "sale-kds-2".into(), state.clone())
            .await,
    );
    assert_eq!(
        placed.len(),
        1,
        "the local fan-out still creates its ticket"
    );

    assert!(
        captured.lock().unwrap().is_empty(),
        "a failed station read must publish nothing, not a broadcast frame: {:?}",
        captured.lock().unwrap()
    );
}

/// The builder contract behind the door test above: `None` (a
/// failed station read) refuses every frame, while `Some(vec![])`
/// (a successful read naming no station) still publishes the
/// legitimate broadcast.
#[test]
fn failed_station_read_refuses_frame_but_empty_read_broadcasts() {
    let at = "2027-01-01T01:16:00Z".to_string();
    let order = carried_order("ready");
    assert!(kds_status_event(&order, None, None, at.clone()).is_none());
    assert!(kds_status_event(&order, Some(vec![]), None, at.clone()).is_some());
    assert!(kds_placed_event(&order, None, vec![carried_line()], at.clone()).is_none());
    assert!(kds_placed_event(&order, Some(vec![]), vec![carried_line()], at.clone()).is_some());
    assert!(kds_line_bumped_event(&carried_line(), "sale-1", None, None, at.clone()).is_none());
    assert!(kds_line_bumped_event(&carried_line(), "sale-1", Some(vec![]), None, at).is_some());
}

/// The ready frame's informational fields get the same believability
/// judgement every other KDS door applies: a non-positive
/// `display_number` (daily counter from 1, or `None` legacy) and a
/// blank, garbled, pre-floor, or far-future `ready_at` are shapes the
/// placed/discovered doors refuse as implausible, so this producer
/// must not emit them verbatim for a consumer to trust. They publish
/// as absent -- the transition itself still reaches peers, who apply
/// it by ticket identity. A believable stamp publishes in the
/// canonical spelling peers store and compare as text, not an offset
/// spelling that sorts on the wrong side.
#[test]
fn ready_frame_unbelievable_display_and_stamp_publish_as_absent() {
    let at = "2027-01-01T01:16:00Z".to_string();
    for display_number in [Some(0), Some(-3)] {
        let mut order = carried_order("ready");
        order.display_number = display_number;
        match kds_status_event(&order, Some(vec![]), None, at.clone()) {
            Some(KdsSyncEvent::OrderReady(e)) => {
                assert_eq!(e.display_number, None, "display {display_number:?}");
                assert_eq!(e.kds_order_id, "kds-1");
            }
            other => panic!("ready transition still publishes: {other:?}"),
        }
    }
    for ready_at in [
        "",
        "   ",
        "not-a-stamp",
        "1999-12-31T23:59:59Z",
        "9999-01-01T00:00:00Z",
    ] {
        let mut order = carried_order("ready");
        order.ready_at = Some(ready_at.to_string());
        match kds_status_event(&order, Some(vec![]), None, at.clone()) {
            Some(KdsSyncEvent::OrderReady(e)) => {
                assert_eq!(e.ready_at, None, "ready_at {ready_at:?}");
            }
            other => panic!("ready transition still publishes: {other:?}"),
        }
    }
    // 01:16 UTC spelled at +07:00: same instant, canonical on the wire.
    let mut order = carried_order("ready");
    order.ready_at = Some("2027-01-01T08:16:00+07:00".to_string());
    match kds_status_event(&order, Some(vec![]), None, at) {
        Some(KdsSyncEvent::OrderReady(e)) => {
            assert_eq!(e.ready_at.as_deref(), Some("2027-01-01T01:16:00.000Z"));
            assert_eq!(e.display_number, Some(12));
        }
        other => panic!("ready transition publishes: {other:?}"),
    }
}

/// Only ready/preparing/pending have a status frame: ready is its
/// own event and the other two are recalls. Every other resulting
/// status publishes nothing -- served/cancelled are silent by
/// contract and an unknown, blank, padded, or garbled spelling is
/// wire drift. The builder used to fold every non-ready status
/// into a recall carrying that spelling as `recall_to`, a frame
/// every gated peer refuses whole (and an ungated peer would
/// cancel or serve a live ticket on), relying on the one caller
/// to pre-filter. The seam judges itself now, like the mobile
/// status uplink.
#[test]
fn non_frame_status_publishes_no_status_frame() {
    let at = "2027-01-01T01:16:00Z".to_string();
    for status in [
        "served",
        "cancelled",
        "bogus",
        "",
        "   ",
        " ready",
        "preparing ",
        "READY",
        "ready\u{7}",
    ] {
        assert!(
            kds_status_event(&carried_order(status), Some(vec![]), None, at.clone()).is_none(),
            "status {status:?} must publish no status frame"
        );
    }
    // Controls: the three frame statuses still publish, recalls
    // carrying their exact target.
    assert!(matches!(
        kds_status_event(&carried_order("ready"), Some(vec![]), None, at.clone()),
        Some(KdsSyncEvent::OrderReady(_))
    ));
    for status in ["preparing", "pending"] {
        match kds_status_event(&carried_order(status), Some(vec![]), None, at.clone()) {
            Some(KdsSyncEvent::Recalled(e)) => assert_eq!(e.recall_to, status),
            other => panic!("{status} still publishes a recall: {other:?}"),
        }
    }
}

/// Peer ingest refuses a placed ticket whole for a line not in
/// `pending` (the producer publishes at creation), a blank, padded,
/// or legacy-spelled (`drinks`) `course` (normalized at assignment:
/// trimmed, blank cleared to `None`, `drinks` rewritten to
/// `beverage`), or a blank, padded, or over-255-character
/// `display_name` (minted from the product row, stored trimmed,
/// non-empty, at most 255 characters), so the publisher must not
/// emit such a frame and report success while the ticket never
/// lands. Producer-mintable shapes still publish verbatim: an
/// absent or trimmed custom course, a 255-character name, and a
/// name carrying a control character (product doors do not refuse
/// those, so peer ingest does not judge them).
#[test]
fn unbelievable_placed_line_shape_publishes_no_frame() {
    let at = "2027-01-01T01:16:00Z".to_string();
    let order = carried_order("pending");
    let placed_line = |mutate: &dyn Fn(&mut kasirmu_core::KdsLineItem)| {
        let mut line = carried_line();
        line.item_status = "pending".into();
        mutate(&mut line);
        kds_placed_event(&order, Some(vec![]), vec![line], at.clone())
    };
    for status in ["preparing", "ready", "served", "bogus", "", " pending"] {
        assert!(
            placed_line(&|line| line.item_status = status.into()).is_none(),
            "line item_status {status:?} must publish no placed frame"
        );
    }
    for course in ["", "   ", " main", "main ", "drinks"] {
        assert!(
            placed_line(&|line| line.course = Some(course.into())).is_none(),
            "line course {course:?} must publish no placed frame"
        );
    }
    for name in ["", "   ", " Nasi Goreng", "Nasi Goreng "] {
        assert!(
            placed_line(&|line| line.display_name = name.into()).is_none(),
            "line display_name {name:?} must publish no placed frame"
        );
    }
    assert!(
        placed_line(&|line| line.display_name = "x".repeat(256)).is_none(),
        "a 256-character display_name must publish no placed frame"
    );
    for course in [None, Some("appetizer"), Some("chef-special")] {
        match placed_line(&|line| line.course = course.map(str::to_string)) {
            Some(KdsSyncEvent::OrderPlaced(e)) => {
                assert_eq!(e.items[0].course.as_deref(), course);
                assert_eq!(e.items[0].item_status, "pending");
            }
            other => panic!("producer-mintable course {course:?} still publishes: {other:?}"),
        }
    }
    for name in ["x".repeat(255), "Nasi\u{7}Goreng".to_string()] {
        match placed_line(&|line| line.display_name = name.clone()) {
            Some(KdsSyncEvent::OrderPlaced(e)) => assert_eq!(e.items[0].display_name, name),
            other => panic!("producer-mintable display_name still publishes: {other:?}"),
        }
    }
}

/// The bump target is judged like the mobile line-bump uplink:
/// core line writer mints only the KdsStatus vocabulary and every
/// peer receive door refuses anything else, so a row carrying an
/// unknown, blank, padded, or garbled item_status publishes
/// nothing rather than a frame every peer refuses while the local
/// bump answers Ok. Every vocabulary status still publishes
/// verbatim, including same-state spellings the writer answers
/// Ok for.
#[test]
fn line_bump_with_unknown_to_status_publishes_no_frame() {
    let at = "2027-01-02T06:16:00Z".to_string();
    for status in ["pending", "preparing", "ready", "served", "cancelled"] {
        let mut line = carried_line();
        line.item_status = status.into();
        match kds_line_bumped_event(&line, "sale-1", Some(vec![]), None, at.clone()) {
            Some(KdsSyncEvent::LineItemBumped(e)) => assert_eq!(e.to_status, status),
            other => panic!("to_status {status} must publish a bump frame: {other:?}"),
        }
    }
    for status in ["", "   ", " ready ", "READY", "done", "ready\u{7}"] {
        let mut line = carried_line();
        line.item_status = status.into();
        assert!(
            kds_line_bumped_event(&line, "sale-1", Some(vec![]), None, at.clone()).is_none(),
            "to_status {status:?} must publish no bump frame"
        );
    }
}

/// The builder judges `bumped_by` itself, like every other
/// identity it carries: peers bind the claimed bumper exactly
/// (the LAN identity-binding gate refuses a claim naming no
/// bound terminal whole), so a padded spelling must publish
/// trimmed and a blank or garbled one absent — an unattributed
/// bump still publishes — instead of a frame refused whole
/// while the local bump answers Ok. The producer normalising
/// the cached terminal id first does not excuse the seam.
#[test]
fn line_bump_bumped_by_is_judged_in_the_builder() {
    let at = "2027-01-02T13:46:00Z".to_string();
    for (bumped_by, expected) in [
        (Some("desktop-7".to_string()), Some("desktop-7")),
        (Some("  desktop-7  ".to_string()), Some("desktop-7")),
        (Some(String::new()), None),
        (Some("   ".to_string()), None),
        (Some("desk\u{7}top".to_string()), None),
        (None, None),
    ] {
        match kds_line_bumped_event(
            &carried_line(),
            "sale-1",
            Some(vec![]),
            bumped_by.clone(),
            at.clone(),
        ) {
            Some(KdsSyncEvent::LineItemBumped(e)) => assert_eq!(
                e.bumped_by.as_deref(),
                expected,
                "bumped_by {bumped_by:?} must publish as {expected:?}"
            ),
            other => panic!("bumped_by {bumped_by:?} still publishes a bump frame: {other:?}"),
        }
    }
}

/// The status builder judges `bumped_by` itself, like the
/// line-bump builder: peers bind the claimed bumper exactly
/// (the LAN identity-binding gate refuses a claim naming no
/// bound terminal whole), so a padded spelling must publish
/// trimmed and a blank or garbled one absent — an unattributed
/// ready still publishes — instead of a frame refused whole
/// while the local transition answers Ok. The producer
/// normalising the cached terminal id first does not excuse
/// the seam.
#[test]
fn status_bumped_by_is_judged_in_the_builder() {
    let at = "2027-01-02T14:16:00Z".to_string();
    for (bumped_by, expected) in [
        (Some("desktop-7".to_string()), Some("desktop-7")),
        (Some("  desktop-7  ".to_string()), Some("desktop-7")),
        (Some(String::new()), None),
        (Some("   ".to_string()), None),
        (Some("desk\u{7}top".to_string()), None),
        (None, None),
    ] {
        match kds_status_event(
            &carried_order("ready"),
            Some(vec![]),
            bumped_by.clone(),
            at.clone(),
        ) {
            Some(KdsSyncEvent::OrderReady(e)) => assert_eq!(
                e.bumped_by.as_deref(),
                expected,
                "bumped_by {bumped_by:?} must publish as {expected:?}"
            ),
            other => panic!("bumped_by {bumped_by:?} still publishes a ready frame: {other:?}"),
        }
    }
}

/// The status builder judges `occurred_at` itself: it is a
/// required stamp with no absent spelling, recall peers refuse
/// an unbelievable one whole (it is the stale-recall guard input)
/// and ready consumers order replays against the snapshot
/// `generated_at` as text, so a blank, padded, garbled,
/// pre-floor, or far-future stamp must publish nothing rather
/// than a frame refused or misordered there while the local
/// transition answers Ok. A believable stamp publishes in the
/// canonical spelling, not an offset spelling that sorts on the
/// wrong side. The producer minting `Utc::now` first does not
/// excuse the seam, exactly as with `bumped_by` above.
#[test]
fn status_occurred_at_is_judged_in_the_builder() {
    for status in ["ready", "preparing", "pending"] {
        match kds_status_event(
            &carried_order(status),
            Some(vec![]),
            None,
            "2027-01-02T13:46:00+07:00".to_string(),
        ) {
            Some(KdsSyncEvent::OrderReady(e)) => {
                assert_eq!(e.occurred_at, "2027-01-02T06:46:00.000Z")
            }
            Some(KdsSyncEvent::Recalled(e)) => {
                assert_eq!(e.occurred_at, "2027-01-02T06:46:00.000Z")
            }
            other => panic!("{status} with a believable stamp still publishes: {other:?}"),
        }
        for occurred_at in [
            "",
            "   ",
            "not-a-timestamp",
            " 2027-01-02T06:46:00Z ",
            "2027-01-02T06:46:00Z\u{7}",
            "1970-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
        ] {
            assert!(
                kds_status_event(
                    &carried_order(status),
                    Some(vec![]),
                    None,
                    occurred_at.to_string(),
                )
                .is_none(),
                "{status} occurred_at {occurred_at:?} must publish no frame"
            );
        }
    }
}

/// The placed builder judges `occurred_at` itself, like the
/// status builder: peer ingest refuses an unbelievable one whole
/// (it becomes the ticket `received_at`, ordered as text), so a
/// blank, padded, garbled, pre-floor, or far-future stamp must
/// publish nothing rather than a frame refused or misordered
/// there while local creation answers Ok. A believable stamp
/// publishes in the canonical spelling, not an offset spelling
/// that sorts on the wrong side. The producer minting
/// `Utc::now` first does not excuse the seam.
#[test]
fn placed_occurred_at_is_judged_in_the_builder() {
    match kds_placed_event(
        &carried_order("pending"),
        Some(vec![]),
        vec![carried_line()],
        "2027-01-02T13:46:00+07:00".to_string(),
    ) {
        Some(KdsSyncEvent::OrderPlaced(e)) => {
            assert_eq!(e.occurred_at, "2027-01-02T06:46:00.000Z")
        }
        other => panic!("placed with a believable stamp still publishes: {other:?}"),
    }
    for occurred_at in [
        "",
        "   ",
        "not-a-timestamp",
        " 2027-01-02T06:46:00Z ",
        "2027-01-02T06:46:00Z\u{7}",
        "1970-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    ] {
        assert!(
            kds_placed_event(
                &carried_order("pending"),
                Some(vec![]),
                vec![carried_line()],
                occurred_at.to_string(),
            )
            .is_none(),
            "placed occurred_at {occurred_at:?} must publish no frame"
        );
    }
}

/// The line-bump builder judges `occurred_at` itself, like the
/// status and placed builders: it is a required stamp with no
/// absent spelling, and reconnect consumers order replayed KDS
/// events against the snapshot `generated_at` as text, so a
/// blank, padded, garbled, pre-floor, or far-future stamp must
/// publish nothing rather than a frame discarded as
/// already-applied or replayed on the wrong side there while
/// the local bump answers Ok. A believable stamp publishes in
/// the canonical spelling, not an offset spelling that sorts
/// on the wrong side. The producer minting `Utc::now` first
/// does not excuse the seam.
#[test]
fn line_bump_occurred_at_is_judged_in_the_builder() {
    match kds_line_bumped_event(
        &carried_line(),
        "sale-1",
        Some(vec![]),
        None,
        "2027-01-02T13:46:00+07:00".to_string(),
    ) {
        Some(KdsSyncEvent::LineItemBumped(e)) => {
            assert_eq!(e.occurred_at, "2027-01-02T06:46:00.000Z")
        }
        other => panic!("line bump with a believable stamp still publishes: {other:?}"),
    }
    for occurred_at in [
        "",
        "   ",
        "not-a-timestamp",
        " 2027-01-02T06:46:00Z ",
        "2027-01-02T06:46:00Z\u{7}",
        "1970-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    ] {
        assert!(
            kds_line_bumped_event(
                &carried_line(),
                "sale-1",
                Some(vec![]),
                None,
                occurred_at.to_string(),
            )
            .is_none(),
            "line bump occurred_at {occurred_at:?} must publish no frame"
        );
    }
}
